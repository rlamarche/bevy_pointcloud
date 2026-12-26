//! Streaming progress, and redraw requests for apps that don't render continuously.

use std::{
    hash::{BuildHasher, Hash},
    time::Duration,
};

use bevy::{
    asset::{AssetEvent, Assets},
    ecs::{
        change_detection::DetectChangesMut,
        message::{MessageReader, MessageWriter},
        query::Added,
        resource::Resource,
        system::{Local, Query, Res, ResMut},
    },
    platform::{collections::HashSet, hash::FixedHasher, time::Instant},
    render::render_resource::PipelineCache,
    time::{Real, Time},
    window::RequestRedraw,
};

use crate::{
    CascadesVisiblePointCloudEntities, CpuEvictionQueue, GpuEvictionQueue, GpuUploadQueue,
    PointCloud, PointCloudChunk, PointCloudChunk3d, PointCloudChunkKey,
    PointCloudCpuServerTotalSize, PointCloudLoadTasks, PointCloudServer, PointCloudServerSettings,
    PointCloudServerTotalSize, ServerPointClouds, VisiblePointCloudOctreeEntities,
};

/// Frames requested after a chunk or a point cloud changes: the time for its entities, its bounds,
/// the next visibility pass and its render data to follow.
const SETTLE_FRAMES: u8 = 3;

/// What the point cloud server is doing, updated every frame in [`Last`](bevy::app::Last).
///
/// While a frame can make streaming progress, the server also requests redraws, so that streaming
/// completes in apps that only render on demand (`WinitSettings::desktop_app()`), and stops
/// requesting them once it can't.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct PointCloudStreamingState {
    /// Point clouds, hierarchies and chunks currently loading.
    pub loads_in_flight: usize,
    /// Hierarchy and chunk loads waiting for a free loading slot, or for CPU memory.
    pub pending_loads: usize,
    /// Visible chunks loaded in CPU memory, but not uploaded to the GPU yet.
    pub pending_uploads: usize,
    /// Some visible chunks don't fit in the GPU or CPU memory budget: they stay missing until the
    /// view or the budgets change.
    pub blocked_by_budget: bool,
    /// Whether the next frame can make progress without any load finishing.
    needs_frame: bool,
}

impl PointCloudStreamingState {
    /// Returns `true` when streaming is over for the current view: nothing is loading, and nothing
    /// more will happen until the view, the point clouds or the budgets change. Chunks can still
    /// be missing if they don't fit in memory (see [`Self::blocked_by_budget`]) or failed to load
    /// (they are retried later, if the app renders).
    pub fn is_idle(&self) -> bool {
        self.loads_in_flight == 0 && !self.needs_frame
    }
}

pub(crate) fn update_streaming_state(
    mut state: ResMut<PointCloudStreamingState>,
    server: Res<PointCloudServer>,
    settings: Res<PointCloudServerSettings>,
    (load_tasks, upload_queue): (Res<PointCloudLoadTasks>, Res<GpuUploadQueue>),
    (gpu_eviction_queue, cpu_eviction_queue): (Res<GpuEvictionQueue>, Res<CpuEvictionQueue>),
    (gpu_size, cpu_size): (
        Res<PointCloudServerTotalSize>,
        Res<PointCloudCpuServerTotalSize>,
    ),
    (server_point_clouds, chunks): (Res<ServerPointClouds>, Res<Assets<PointCloudChunk>>),
    (views, lights): (
        Query<&VisiblePointCloudOctreeEntities>,
        Query<&CascadesVisiblePointCloudEntities>,
    ),
    added_chunks: Query<(), Added<PointCloudChunk3d>>,
    (mut point_cloud_events, mut chunk_events): (
        MessageReader<AssetEvent<PointCloud>>,
        MessageReader<AssetEvent<PointCloudChunk>>,
    ),
    time: Res<Time<Real>>,
    mut redraw: MessageWriter<RequestRedraw>,
    mut waiting_chunks: Local<HashSet<PointCloudChunkKey>>,
    mut previous_demand: Local<u64>,
    mut settle_frames: Local<u8>,
) {
    // What the budgets are arbitrated on: the visible chunks and the best pending load, with their
    // weights. The sum makes it independent of the iteration order.
    let mut demand = FixedHasher.hash_one(load_tasks.highest_chunk_load_weight());
    waiting_chunks.clear();
    let light_views = lights
        .iter()
        .flat_map(|cascades| cascades.entities.values().flatten().map(|(_, view)| view));
    for cloud in views
        .iter()
        .chain(light_views)
        .flat_map(|view| view.entities.values())
        .filter(|cloud| server_point_clouds.ids.contains(&cloud.asset_id))
    {
        for node in &cloud.node_entities {
            let Some(chunk_id) = node.chunk_id else {
                continue;
            };
            demand = demand.wrapping_add(hash_node(chunk_id, node.weight));
            if chunks
                .get(chunk_id)
                .is_some_and(|chunk| chunk.mesh.is_some() && chunk.mesh_handle.is_none())
            {
                waiting_chunks.insert((cloud.asset_id, chunk_id).into());
            }
        }
    }
    let demand_changed = std::mem::replace(&mut *previous_demand, demand) != demand;

    let progressed = point_cloud_events.read().count() + chunk_events.read().count() > 0
        || !added_chunks.is_empty();
    if progressed {
        *settle_frames = SETTLE_FRAMES;
    }
    let settling = *settle_frames > 0;
    *settle_frames = settle_frames.saturating_sub(1);

    // A blocked budget is not worth a frame by itself, or a view that doesn't fit in memory would
    // redraw forever. It is only if the arbitration can change: new demand, or chunks that left the
    // view and are about to be evictable.
    let gpu_blocked = upload_queue.blocked_by_budget || gpu_size.total_size() > settings.max_size;
    let cpu_blocked = cpu_size.total_size() > settings.max_cpu_size;
    let now = time.elapsed().as_millis();
    let grace_period = settings.eviction_grace_period_ms;
    let can_unblock = (gpu_blocked || cpu_blocked) && demand_changed
        || gpu_blocked && gpu_eviction_queue.has_chunk_about_to_be_stale(now, grace_period)
        || cpu_blocked && cpu_eviction_queue.has_chunk_about_to_be_stale(now, grace_period);

    let pending_uploads = waiting_chunks.len();
    // Running loads don't need frames: they wake the app up when they end.
    let needs_frame = settling || can_unblock || pending_uploads > 0 && !gpu_blocked;

    state.set_if_neq(PointCloudStreamingState {
        loads_in_flight: server.initial_loads_in_flight()
            + load_tasks.hierarchy_loads_in_flight()
            + load_tasks.chunk_loads_in_flight(),
        pending_loads: load_tasks.pending_hierarchy_loads() + load_tasks.pending_chunk_loads(),
        pending_uploads,
        blocked_by_budget: gpu_blocked || cpu_blocked,
        needs_frame,
    });
    if needs_frame {
        redraw.write(RequestRedraw);
    }
}

/// Time without any pipeline getting ready after which [`wake_while_pipelines_compile`] gives up: a
/// pipeline whose shader is missing waits forever.
const PIPELINES_TIMEOUT: Duration = Duration::from_secs(10);

/// Runs in the render world. Pipelines compile in the background, for longer than the chunks take
/// to load: without more frames, the point cloud would be complete but not drawn.
pub(crate) fn wake_while_pipelines_compile(
    server: Res<PointCloudServer>,
    pipeline_cache: Res<PipelineCache>,
    mut progress: Local<Option<(usize, Instant)>>,
) {
    let waiting = pipeline_cache.waiting_pipelines().count();
    if waiting == 0 {
        *progress = None;
        return;
    }
    let now = Instant::now();
    let (_, since) = match *progress {
        Some((count, since)) if count == waiting => (count, since),
        _ => *progress.insert((waiting, now)),
    };
    if now.duration_since(since) < PIPELINES_TIMEOUT {
        server.data.wake();
    }
}

fn hash_node(chunk_id: impl Hash, weight: f32) -> u64 {
    FixedHasher.hash_one((chunk_id, weight.to_bits()))
}
