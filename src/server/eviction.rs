use std::cmp::Reverse;

use bevy::{
    asset::{AssetEvent, Assets},
    ecs::{
        message::MessageReader,
        resource::Resource,
        system::{Commands, Local, Query, Res, ResMut},
    },
    log::{trace, warn},
    mesh::{Mesh, Mesh3d},
    time::{Real, Time},
};
use ordered_float::OrderedFloat;

use crate::{
    CascadesVisiblePointCloudEntities, CpuEvictionQueue, GpuEvictionQueue, GpuUploadQueue,
    NodeEvictionPriority, NodeId, NodeUploadPriority, PointCloud, PointCloudChunk,
    PointCloudChunkKey, PointCloudChunkTopology, PointCloudInstances, PointCloudLoadTasks,
    PointCloudServer, PointCloudServerSettings, ServerPointClouds, VisiblePointCloudOctreeEntities,
};

/// Tracks total bytes of GPU-resident chunk vertex buffers across all server-managed chunks.
#[derive(Resource, Default)]
pub struct PointCloudServerTotalSize {
    pub(crate) total_size: usize,
}

impl PointCloudServerTotalSize {
    /// Total bytes of GPU-resident chunk vertex buffers.
    pub fn total_size(&self) -> usize {
        self.total_size
    }
}

/// Tracks total bytes of CPU-resident chunk payloads (`PointCloudChunk::mesh`) across all
/// server-managed chunks, independently of their GPU residency.
#[derive(Resource, Default)]
pub struct PointCloudCpuServerTotalSize {
    pub(crate) total_size: usize,
}

impl PointCloudCpuServerTotalSize {
    /// Total bytes of CPU-resident chunk payloads.
    pub fn total_size(&self) -> usize {
        self.total_size
    }
}

/// Removes cached loaders and unregisters deleted point clouds from [`ServerPointClouds`].
pub fn cleanup_loaders(
    server: Res<PointCloudServer>,
    mut server_point_clouds: ResMut<ServerPointClouds>,
    mut load_tasks: ResMut<PointCloudLoadTasks>,
    mut events: MessageReader<AssetEvent<PointCloud>>,
) {
    let mut loaders = server.write_loaders();
    for event in events.read() {
        if let AssetEvent::Removed { id } = event {
            loaders.remove(id);
            server_point_clouds.ids.remove(id);
            load_tasks.forget_failures(*id);
        }
    }
}

/// Updates GPU and CPU upload/eviction queues for server-managed point clouds,
/// and recomputes total GPU and CPU memory used by resident managed chunks.
pub fn update_gpu_upload_and_evict_queues(
    views: Query<&VisiblePointCloudOctreeEntities>,
    lights: Query<&CascadesVisiblePointCloudEntities>,
    server_point_clouds: Res<ServerPointClouds>,
    mut gpu_upload_queue: ResMut<GpuUploadQueue>,
    mut gpu_eviction_queue: ResMut<GpuEvictionQueue>,
    mut cpu_eviction_queue: ResMut<CpuEvictionQueue>,
    mut point_cloud_server_total_size: ResMut<PointCloudServerTotalSize>,
    mut point_cloud_cpu_server_total_size: ResMut<PointCloudCpuServerTotalSize>,
    point_cloud_chunks: Res<Assets<PointCloudChunk>>,
    point_cloud_load_tasks: Res<PointCloudLoadTasks>,
    time: Res<Time<Real>>,
) {
    // Clear upload queue each frame; keep eviction timestamps across frames.
    gpu_upload_queue.clear();
    // Lags one frame behind the current camera (see `highest_chunk_load_weight`'s doc comment),
    // which is fine: the case this matters for — CPU budget staying exceeded over many
    // consecutive frames — is exactly when this queue is left untouched frame to frame.
    cpu_eviction_queue.highest_pending_load_weight =
        point_cloud_load_tasks.highest_chunk_load_weight();

    let now_elapsed = time.elapsed().as_millis();

    // Nodes seen by directional light cascades count as visible too: otherwise shadow-only chunks
    // would be loaded by the light visibility pass, never uploaded, and evicted from CPU memory as
    // stale right after, in a load/evict loop.
    let light_views = lights.iter().flat_map(|cascades| {
        cascades
            .entities
            .values()
            .flatten()
            .map(|(_, visible_point_cloud_octree_entities)| visible_point_cloud_octree_entities)
    });

    for visible_point_cloud_octree_entities in views.iter().chain(light_views) {
        for point_cloud_entity in visible_point_cloud_octree_entities.entities.values() {
            if !server_point_clouds
                .ids
                .contains(&point_cloud_entity.asset_id)
            {
                continue;
            }

            for node_entity in &point_cloud_entity.node_entities {
                if let Some(chunk_id) = node_entity.chunk_id
                    && let Some(chunk) = point_cloud_chunks.get(chunk_id)
                {
                    if chunk.mesh.is_some() && chunk.mesh_handle.is_none() {
                        gpu_upload_queue.push_or_upgrade(
                            (point_cloud_entity.asset_id, chunk_id).into(),
                            node_entity.weight,
                            now_elapsed,
                            chunk.depth(),
                        );
                    }
                    if chunk.mesh_handle.is_some() {
                        gpu_eviction_queue.record_visible_node(
                            (point_cloud_entity.asset_id, chunk_id).into(),
                            now_elapsed,
                            node_entity.weight,
                            chunk.depth(),
                        );
                    }
                    // Never track the octree root for CPU eviction: it has no parent to fall
                    // back to and is always attached directly to the point cloud entity.
                    if chunk.mesh.is_some() && chunk.depth() != 0 {
                        cpu_eviction_queue.record_visible_node(
                            (point_cloud_entity.asset_id, chunk_id).into(),
                            now_elapsed,
                            node_entity.weight,
                            chunk.depth(),
                        );
                    }
                }
            }
        }
    }

    // Recompute GPU memory usage from currently resident managed chunks and prune stale entries.
    let mut total_size = 0;
    gpu_eviction_queue.eviction_queue.retain(|key, _| {
        if !server_point_clouds.ids.contains(&key.id) {
            return false;
        }
        match point_cloud_chunks.get(key.chunk_id) {
            Some(chunk) if chunk.mesh_handle.is_some() => {
                total_size += chunk.vertex_buffer_size;
                true
            }
            _ => false,
        }
    });
    point_cloud_server_total_size.total_size = total_size;

    // Recompute CPU memory usage from currently resident managed chunks and prune stale entries.
    let mut cpu_total_size = 0;
    cpu_eviction_queue.eviction_queue.retain(|key, _| {
        if !server_point_clouds.ids.contains(&key.id) {
            return false;
        }
        match point_cloud_chunks.get(key.chunk_id) {
            Some(chunk) if chunk.mesh.is_some() => {
                cpu_total_size += chunk.vertex_buffer_size;
                true
            }
            _ => false,
        }
    });
    point_cloud_cpu_server_total_size.total_size = cpu_total_size;
}

/// Returns `true` if a resident `candidate` (whoever holds the memory) is clearly worse than
/// `reference` (whoever wants it): either stale by at least
/// [`PointCloudServerSettings::eviction_grace_period_ms`], or of lower screen-space weight by at
/// least [`PointCloudServerSettings::eviction_weight_margin`].
///
/// Both thresholds exist to avoid flicker: without them, two chunks with near-identical priority
/// (e.g. a settling camera, or a per-frame visibility budget boundary admitting a different
/// sibling from one frame to the next) can repeatedly swap which one is resident. Shared by both
/// GPU eviction (`reference` is a specific upload candidate) and CPU eviction (`reference` is
/// `(now_elapsed, highest pending load weight)`, using `f32::NEG_INFINITY` when nothing is
/// pending so only the staleness branch can fire).
fn is_clearly_worse(
    candidate_last_seen_elapsed: u128,
    candidate_weight: f32,
    reference_last_seen_elapsed: u128,
    reference_weight: f32,
    settings: &PointCloudServerSettings,
) -> bool {
    let staleness_ms = reference_last_seen_elapsed.saturating_sub(candidate_last_seen_elapsed);
    staleness_ms >= settings.eviction_grace_period_ms
        || candidate_weight * (1.0 + settings.eviction_weight_margin) < reference_weight
}

/// Returns `true` if the GPU-resident chunk described by `eviction_priority` should be evicted to
/// make room for the chunk about to be uploaded with `upload_priority` (see [`is_clearly_worse`]).
fn is_gpu_evictable(
    eviction_priority: &NodeEvictionPriority,
    upload_priority: &NodeUploadPriority,
    settings: &PointCloudServerSettings,
) -> bool {
    let evictable = is_clearly_worse(
        eviction_priority.last_seen_elapsed,
        eviction_priority.weight.0,
        upload_priority.last_seen_elapsed,
        upload_priority.weight.0,
        settings,
    );
    trace!(
        "GPU {}evictable: candidate (last_seen={}, weight={}) vs upload candidate \
         (last_seen={}, weight={})",
        if evictable { "" } else { "not " },
        eviction_priority.last_seen_elapsed,
        eviction_priority.weight,
        upload_priority.last_seen_elapsed,
        upload_priority.weight
    );
    evictable
}

/// Fills `ancestors` with the node ids of the ancestors of `chunk`, from its parent up to the root
/// (empty for a root or a flat chunk). The caller owns the buffer so it can be reused without
/// allocating.
fn ancestor_node_ids(
    chunk: &PointCloudChunk,
    point_cloud: Option<&PointCloud>,
    ancestors: &mut Vec<NodeId>,
) {
    ancestors.clear();
    let (PointCloudChunkTopology::OctreeNode(node), Some(octree)) = (
        &chunk.topology,
        point_cloud.and_then(|cloud| cloud.topology.as_octree()),
    ) else {
        return;
    };
    // A node at depth `d` has `d` ancestors.
    ancestors.reserve(node.depth as usize);
    let mut parent = node.parent_id;
    while let Some(id) = parent {
        ancestors.push(id);
        parent = octree.get_node(id).and_then(|node| node.parent_id);
    }
}

/// Whether evicting the GPU mesh of `victim` would hide displayed chunks, or the chunk about to be
/// uploaded: a chunk is only drawn when its parent is drawn, so GPU eviction is leaf-first (no
/// GPU-resident child) and never takes an ancestor of `upload` (it would be uploaded for nothing,
/// and the whole branch would disappear).
fn is_needed_for_display(
    victim: &PointCloudChunkKey,
    upload: &PointCloudChunkKey,
    upload_ancestors: &[NodeId],
    point_clouds: &Assets<PointCloud>,
    chunks: &Assets<PointCloudChunk>,
) -> bool {
    let Some(PointCloudChunkTopology::OctreeNode(node)) =
        chunks.get(victim.chunk_id).map(|chunk| &chunk.topology)
    else {
        return false;
    };
    if victim.id == upload.id && upload_ancestors.contains(&node.node_id) {
        return true;
    }
    let Some(octree_node) = point_clouds
        .get(victim.id)
        .and_then(|cloud| cloud.topology.as_octree())
        .and_then(|octree| octree.get_node(node.node_id).map(|n| (octree, n)))
    else {
        return false;
    };
    let (octree, octree_node) = octree_node;
    octree_node.children_mask.iter_one_bits().any(|i| {
        octree
            .get_node(octree_node.children[i as usize])
            .and_then(|child| child.chunk_handle.as_ref())
            .and_then(|handle| chunks.get(handle))
            .is_some_and(|child| child.mesh_handle.is_some())
    })
}

/// Uploads ready meshes for managed chunks within global and per-frame GPU budgets,
/// evicting lower-priority resident chunks when necessary.
pub(crate) fn load_evict_chunk_meshes(
    settings: Res<PointCloudServerSettings>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut point_cloud_chunks: ResMut<Assets<PointCloudChunk>>,
    mut point_cloud_server_total_size: ResMut<PointCloudServerTotalSize>,
    mut gpu_upload_queue: ResMut<GpuUploadQueue>,
    mut gpu_eviction_queue: ResMut<GpuEvictionQueue>,
    point_cloud_instances: Res<PointCloudInstances>,
    point_clouds: Res<Assets<PointCloud>>,
    mut commands: Commands,
    // Reused across candidates and frames: no allocation once it's big enough.
    mut upload_ancestors: Local<Vec<NodeId>>,
) {
    let mut uploaded_this_frame: usize = 0;

    while let Some((key, upload_priority)) = gpu_upload_queue.pop_highest_priority() {
        let Some(chunk) = point_cloud_chunks.get(key.chunk_id) else {
            continue;
        };

        if chunk.mesh_handle.is_some() {
            warn!("Chunk in gpu upload queue is already uploaded.");
            continue;
        }

        if chunk.mesh.is_none() {
            warn!("Chunk in gpu upload queue has no mesh.");
            continue;
        }

        let vertex_buffer_size = chunk.vertex_buffer_size;
        ancestor_node_ids(chunk, point_clouds.get(key.id), &mut upload_ancestors);

        // Enforce per-frame upload budget for all chunks after the highest-priority one.
        if uploaded_this_frame > 0
            && let Some(max_frame_size) = settings.max_frame_upload_size
            && uploaded_this_frame.saturating_add(vertex_buffer_size) > max_frame_size
        {
            trace!(
                "Reached per-frame upload budget ({} / {} bytes); deferring remaining chunks.",
                uploaded_this_frame,
                max_frame_size
            );
            break;
        }

        // Pick older or lower-weight chunks until they free enough global budget, and only
        // evict them if they do: evicting some and then aborting the upload would hide
        // displayed chunks for nothing, and they would come straight back (flicker).
        let mut victims = Vec::new();
        let mut freed: usize = 0;
        while point_cloud_server_total_size
            .total_size
            .saturating_sub(freed)
            .saturating_add(vertex_buffer_size)
            > settings.max_size
        {
            let Some((evict_key, eviction_priority)) =
                gpu_eviction_queue.pop_first_evictable(|victim, eviction_priority| {
                    is_gpu_evictable(eviction_priority, &upload_priority, &settings)
                        && !is_needed_for_display(
                            victim,
                            &key,
                            &upload_ancestors,
                            &point_clouds,
                            &point_cloud_chunks,
                        )
                })
            else {
                break;
            };
            if let Some(victim) = point_cloud_chunks.get(evict_key.chunk_id)
                && victim.mesh_handle.is_some()
            {
                freed = freed.saturating_add(victim.vertex_buffer_size);
            }
            victims.push((evict_key, eviction_priority));
        }

        if point_cloud_server_total_size
            .total_size
            .saturating_sub(freed)
            .saturating_add(vertex_buffer_size)
            > settings.max_size
        {
            for (evict_key, eviction_priority) in victims {
                gpu_eviction_queue
                    .eviction_queue
                    .push(evict_key, Reverse(eviction_priority));
            }
            trace!("Not enough memory to load more chunks.");
            gpu_upload_queue.blocked_by_budget = true;
            break;
        }

        for (evict_key, _) in victims {
            let Some(mut deallocating_chunk) = point_cloud_chunks.get_mut(evict_key.chunk_id)
            else {
                warn!("Deallocating chunk is missing");
                continue;
            };

            if deallocating_chunk.mesh_handle.take().is_some() {
                point_cloud_server_total_size.total_size = point_cloud_server_total_size
                    .total_size
                    .saturating_sub(deallocating_chunk.vertex_buffer_size);
                trace!("Deallocated chunk {:?}", evict_key.id);
            }
        }

        let Some(mut chunk) = point_cloud_chunks.get_mut(key.chunk_id) else {
            warn!("Chunk is missing");
            continue;
        };
        let Some(mesh) = chunk.mesh.as_ref() else {
            warn!("Mesh is missing");
            continue;
        };

        let mesh_handle = meshes.add(mesh.clone());
        chunk.mesh_handle = Some(mesh_handle.clone());

        // Track the chunk as soon as it is resident: it may leave the view before the next
        // queue update, and an untracked chunk is never evicted nor counted in the budget.
        gpu_eviction_queue.record_visible_node(
            key.clone(),
            upload_priority.last_seen_elapsed,
            upload_priority.weight.0,
            upload_priority.depth,
        );

        point_cloud_server_total_size.total_size = point_cloud_server_total_size
            .total_size
            .saturating_add(vertex_buffer_size);
        uploaded_this_frame = uploaded_this_frame.saturating_add(vertex_buffer_size);

        trace!("Allocated chunk {:?}", key.id);

        if chunk.depth() == 0
            && let Some(point_cloud_entities) = point_cloud_instances.get(&key.id)
        {
            for (_, chunks) in point_cloud_entities.iter() {
                if let Some(&chunk_entity) = chunks.get(&key.chunk_id) {
                    commands
                        .entity(chunk_entity)
                        .insert(Mesh3d(mesh_handle.clone()));
                }
            }
        }
    }
}

/// Returns `true` if the chunk identified by `key` can be freed from CPU memory right now: it
/// must be clearly worse (see [`is_clearly_worse`]) than `(now_elapsed, pending_load_weight)` —
/// otherwise a chunk that stays continuously visible (never going stale) could never be evicted,
/// even to make room for a far more important one sharing the same frustum. Must also have a
/// decoded mesh, no pending GPU upload, not be the octree root (which has no parent to fall back
/// to), and have no CPU-resident child chunk (eviction is always leaf-first, so despawning its
/// entity can never cascade through `ChildrenChunks`' `linked_spawn` into a still-loaded
/// descendant).
///
/// A GPU-resident chunk is eligible (dropping it frees both budgets), since GPU eviction only runs
/// for a pending upload and none can be pending while the CPU budget blocks every decode. But
/// only once stale: a fresh one is on screen, and evicting it for a pending load would get it
/// re-requested and reloaded straight away, flickering while the camera moves.
fn is_cpu_evictable(
    key: &PointCloudChunkKey,
    eviction_priority: &NodeEvictionPriority,
    now_elapsed: u128,
    pending_load_weight: Option<OrderedFloat<f32>>,
    settings: &PointCloudServerSettings,
    point_cloud_chunks: &Assets<PointCloudChunk>,
    point_clouds: &Assets<PointCloud>,
    gpu_upload_queue: &GpuUploadQueue,
) -> bool {
    let Some(chunk) = point_cloud_chunks.get(key.chunk_id) else {
        return false;
    };

    if chunk.mesh.is_none() || chunk.depth() == 0 {
        return false;
    }

    // A -infinity reference weight leaves only the staleness branch of `is_clearly_worse`.
    let reference_weight = match pending_load_weight {
        Some(weight) if chunk.mesh_handle.is_none() => weight.0,
        _ => f32::NEG_INFINITY,
    };
    let evictable = is_clearly_worse(
        eviction_priority.last_seen_elapsed,
        eviction_priority.weight.0,
        now_elapsed,
        reference_weight,
        settings,
    );

    if !evictable {
        trace!(
            "CPU not evictable: candidate (last_seen={}, weight={}, gpu_resident={}) vs now={} \
             and pending load weight={:?}",
            eviction_priority.last_seen_elapsed,
            eviction_priority.weight,
            chunk.mesh_handle.is_some(),
            now_elapsed,
            pending_load_weight
        );
        return false;
    }

    if gpu_upload_queue.contains(key) {
        return false;
    }

    let Some(chunk_node) = chunk.topology.as_octree() else {
        return false;
    };

    let Some(octree) = point_clouds
        .get(key.id)
        .and_then(|point_cloud| point_cloud.topology.as_octree())
    else {
        return false;
    };

    let Some(node) = octree.get_node(chunk_node.node_id) else {
        return false;
    };

    !node.children_mask.iter_one_bits().any(|child_index| {
        octree
            .get_node(node.children[child_index as usize])
            .is_some_and(|child| child.chunk_handle.is_some())
    })
}

/// Evicts CPU-resident chunk payloads (decoded `mesh`) once the CPU memory budget
/// ([`PointCloudServerSettings::max_cpu_size`]) is exceeded, freeing the oldest/lowest-priority
/// leaf chunks first. Resets the owning [`PointCloudNode::chunk_handle`] to `None` so the
/// existing visibility pass (`compute_visible_nodes_stack`) naturally re-queues a reload the
/// next time the node becomes visible.
pub(crate) fn evict_cpu_chunks(
    settings: Res<PointCloudServerSettings>,
    mut point_cloud_chunks: ResMut<Assets<PointCloudChunk>>,
    mut point_clouds: ResMut<Assets<PointCloud>>,
    mut point_cloud_cpu_server_total_size: ResMut<PointCloudCpuServerTotalSize>,
    mut point_cloud_server_total_size: ResMut<PointCloudServerTotalSize>,
    mut cpu_eviction_queue: ResMut<CpuEvictionQueue>,
    gpu_upload_queue: Res<GpuUploadQueue>,
    point_cloud_instances: Res<PointCloudInstances>,
    time: Res<Time<Real>>,
    mut commands: Commands,
) {
    let now_elapsed = time.elapsed().as_millis();
    let pending_load_weight = cpu_eviction_queue.highest_pending_load_weight;

    while point_cloud_cpu_server_total_size.total_size > settings.max_cpu_size {
        let Some((key, _)) = cpu_eviction_queue.pop_first_evictable(|key, priority| {
            is_cpu_evictable(
                key,
                priority,
                now_elapsed,
                pending_load_weight,
                &settings,
                &point_cloud_chunks,
                &point_clouds,
                &gpu_upload_queue,
            )
        }) else {
            trace!("CPU memory budget still exceeded, but no chunk is currently evictable.");
            break;
        };

        let Some(chunk) = point_cloud_chunks.get(key.chunk_id) else {
            continue;
        };

        let freed = chunk.vertex_buffer_size;
        let was_gpu_resident = chunk.mesh_handle.is_some();
        let Some(node_id) = chunk.topology.as_octree().map(|node| node.node_id) else {
            continue;
        };

        if let Some(mut point_cloud) = point_clouds.get_mut(key.id)
            && let Some(octree) = point_cloud.topology.as_octree_mut()
            && let Some(node) = octree.get_node_mut(node_id)
        {
            node.chunk_handle = None;
        }

        if let Some(point_cloud_entities) = point_cloud_instances.get(&key.id) {
            for (_, chunks) in point_cloud_entities.iter() {
                if let Some(&chunk_entity) = chunks.get(&key.chunk_id) {
                    // `is_cpu_evictable` guarantees this chunk has no CPU-resident child, so
                    // `ChildrenChunks`' `linked_spawn` cascade is always a no-op here.
                    commands.entity(chunk_entity).despawn();
                }
            }
        }

        // Dropping the chunk asset (and its entity above) releases the last strong handle to its
        // GPU mesh, so a GPU-resident chunk frees both budgets at once.
        point_cloud_chunks.remove(key.chunk_id);

        point_cloud_cpu_server_total_size.total_size = point_cloud_cpu_server_total_size
            .total_size
            .saturating_sub(freed);

        if was_gpu_resident {
            point_cloud_server_total_size.total_size = point_cloud_server_total_size
                .total_size
                .saturating_sub(freed);
        }

        trace!("CPU-evicted chunk {:?}", key.id);
    }
}
