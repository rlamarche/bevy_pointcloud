mod byte_source;
mod eviction;
mod infos;
mod octree_loader;
mod resources;
mod task;

use std::{
    cmp::Reverse,
    sync::{Arc, PoisonError, RwLockReadGuard, RwLockWriteGuard},
};

use bevy::{
    app::{Plugin, PostUpdate},
    asset::{AssetEventSystems, AssetHandleProvider, AssetId, Assets, Handle},
    ecs::{
        error::BevyError,
        resource::Resource,
        schedule::{IntoScheduleConfigs, SystemSet},
        system::{Commands, Query, Res, ResMut},
        world::FromWorld,
    },
    log::{debug, error, warn},
    mesh::{Mesh, Mesh3d},
    platform::{collections::HashMap, sync::RwLock},
    prelude::{Deref, DerefMut},
    reflect::Reflect,
    tasks::IoTaskPool,
    time::{Real, Time},
};
use crossbeam_channel::{Receiver, Sender};
use priority_queue::PriorityQueue;
use thiserror::Error;

use crate::{
    NodeId, PointCloud, PointCloudChunk, PointCloudInstances, PointCloudNode, PointCloudNodeKey,
    PointCloudNodeStatus, PointCloudVisibilitySystems, VisiblePointCloudOctreeEntities,
};

pub use byte_source::*;
pub use eviction::*;
use infos::*;
pub use octree_loader::*;
pub use resources::*;
pub use task::*;

/// A system set where commands accumulated when handling point cloud events are applied to the
/// world. So, depending on this system set will make sure that inserted components are available
/// (like Aabb for example).
///
/// [`Messages`]: bevy_ecs::message::Messages
#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
pub struct PointCloudServerSystems;

#[derive(Default)]
pub struct PointCloudServerPlugin {
    pub settings: PointCloudServerSettings,
}

impl Plugin for PointCloudServerPlugin {
    fn build(&self, app: &mut bevy::app::App) {
        app.insert_resource(self.settings.clone())
            .init_resource::<PointCloudServer>()
            .init_resource::<ServerPointClouds>()
            .init_resource::<PointCloudServerTotalSize>()
            .init_resource::<PointCloudLoadTasks>()
            .init_resource::<GpuUploadQueue>()
            .init_resource::<GpuEvictionQueue>()
            .configure_sets(
                PostUpdate,
                // TODO: after [`VisibilitySystems::CheckVisibility`] or before [`AssetEventSystems`]
                // If before [`AssetEventSystems`], [`check_entities_needing_specialization`] will detect in the same frame the changed chunk's assets.
                PointCloudServerSystems.before(AssetEventSystems),
                // If after [`VisibilitySystems::CheckVisibility`], [`update_gpu_upload_and_evict_queues`] will work with more up to date data.
                // .after(VisibilitySystems::CheckVisibility),
            )
            .add_systems(
                PostUpdate,
                (
                    handle_internal_point_cloud_events
                        .before(PointCloudVisibilitySystems::CheckPointCloudNodesVisibility),
                    cleanup_loaders,
                    (update_gpu_upload_and_evict_queues, load_evict_chunk_meshes)
                        .chain()
                        .in_set(PointCloudServerSystems),
                    process_point_cloud_load_tasks
                        .after(PointCloudVisibilitySystems::CheckPointCloudNodesVisibility),
                ),
            );
    }
}

#[derive(Resource, Clone, Debug, Reflect)]
pub struct PointCloudServerSettings {
    /// Maximum total GPU memory budget allocated to managed point cloud chunks (in bytes).
    pub max_size: usize,
    /// Maximum amount of chunk mesh data uploaded to GPU memory in a single frame (in bytes).
    /// The highest-priority chunk in a frame is exempt from this per-frame cap.
    pub max_frame_upload_size: Option<usize>,
    pub max_concurrent_hierarchy_load_task: usize,
    pub max_concurrent_chunks_load_task: usize,
}

impl Default for PointCloudServerSettings {
    fn default() -> Self {
        Self {
            max_size: 512 * 1024 * 1024, // 512 MiB
            max_frame_upload_size: None,
            max_concurrent_hierarchy_load_task: 4,
            max_concurrent_chunks_load_task: 8,
        }
    }
}

#[derive(Error, Clone, Debug)]
pub enum PointCloudServerError {
    #[error("asset not found")]
    AssetNotFound,
    #[error("loader not found")]
    LoaderNotFound,
    #[error("hierarchy node not found")]
    HierarchyNodeNotFound,
    #[error("pointcloud is not an octree")]
    NotOctree,
}

#[derive(Resource, Clone)]
pub struct PointCloudServer {
    pub(crate) data: Arc<PointCloudServerData>,
}

impl FromWorld for PointCloudServer {
    fn from_world(world: &mut bevy::ecs::world::World) -> Self {
        let asset_server = world.resource::<Assets<PointCloud>>();
        let handle_provider = asset_server.get_handle_provider();

        let (event_sender, event_receiver) = crossbeam_channel::unbounded();

        Self {
            data: Arc::new(PointCloudServerData {
                infos: RwLock::new(PointCloudServerInfos::default()),
                loaders: Arc::new(RwLock::new(PointCloudServerLoaders(HashMap::new()))),
                handle_provider,
                event_sender,
                event_receiver,
            }),
        }
    }
}

impl PointCloudServer {
    /// Load a point cloud lazily (point cloud content will be loaded on the fly when needed)
    pub fn load<L: OctreeLoader>(&self, source: L::Source) -> Handle<PointCloud> {
        self.load_with_settings::<L>(source, |_| {})
    }

    pub fn load_with_settings<L: OctreeLoader>(
        &self,
        source: L::Source,
        settings: impl Fn(&mut L::Settings) + Send + Sync + 'static,
    ) -> Handle<PointCloud> {
        let mut default_settings = L::Settings::default();
        settings(&mut default_settings);

        let handle = self.data.handle_provider.reserve_handle().typed();
        let owned_handle = handle.clone();

        let data = self.data.clone();

        let task = IoTaskPool::get().spawn(async move {
            if let Err(err) = data
                .load_internal::<L>(source, default_settings, owned_handle)
                .await
            {
                error!("{}", err);
            }
        });

        #[cfg(not(any(target_arch = "wasm32", not(feature = "multi_threaded"))))]
        {
            let mut infos = self.write_infos();
            infos
                .pending_tasks
                .insert(TaskId::LoadInitialHierarchy(handle.id()), task);
        }

        #[cfg(any(target_arch = "wasm32", not(feature = "multi_threaded")))]
        task.detach();

        handle
    }

    fn load_sub_hierarchy(
        &mut self,
        asset_id: AssetId<PointCloud>,
        asset: &mut PointCloud,
        node_id: NodeId,
    ) -> Result<(), PointCloudServerError> {
        let hierarchy_node = asset
            .topology
            .as_octree_mut()
            .ok_or(PointCloudServerError::NotOctree)?
            .get_node_mut(node_id)
            .ok_or(PointCloudServerError::HierarchyNodeNotFound)?;

        hierarchy_node.status = PointCloudNodeStatus::Loading;

        let Some(loader) = ({
            let loaders = self.read_loaders();

            loaders.get(&asset_id).cloned()
        }) else {
            return Err(PointCloudServerError::LoaderNotFound);
        };

        let data = self.data.clone();
        let hierarchy_node = hierarchy_node.clone();

        let task = IoTaskPool::get().spawn(async move {
            if let Err(err) = data
                .load_sub_hierarchy_internal(asset_id, loader, &hierarchy_node)
                .await
            {
                error!(
                    "An error occured in async task when loading sub hierarchy: {:#}",
                    err
                );
            }
        });

        #[cfg(not(any(target_arch = "wasm32", not(feature = "multi_threaded"))))]
        {
            let mut infos = self.write_infos();
            infos.pending_tasks.insert(
                TaskId::LoadSubHierarchy(PointCloudNodeKey {
                    id: asset_id,
                    node_id,
                }),
                task,
            );
        }

        #[cfg(any(target_arch = "wasm32", not(feature = "multi_threaded")))]
        task.detach();

        Ok(())
    }

    fn load_chunk(
        &mut self,
        asset_id: AssetId<PointCloud>,
        asset: &PointCloud,
        node_id: NodeId,
    ) -> Result<(), PointCloudServerError> {
        let hierarchy_node = asset
            .topology
            .as_octree()
            .ok_or(PointCloudServerError::NotOctree)?
            .get_node(node_id)
            .ok_or(PointCloudServerError::HierarchyNodeNotFound)?;

        // TODO add loading status somewhere ?

        let Some(loader) = ({
            let loaders = self.read_loaders();

            loaders.get(&asset_id).cloned()
        }) else {
            return Err(PointCloudServerError::LoaderNotFound);
        };

        let data = self.data.clone();
        let hierarchy_node = hierarchy_node.clone();

        let task = IoTaskPool::get().spawn(async move {
            if let Err(err) = data
                .load_chunk_internal(asset_id, loader, &hierarchy_node)
                .await
            {
                error!(
                    "An error occured in async task when loading node data: {:#}",
                    err
                );
            }
        });

        #[cfg(not(any(target_arch = "wasm32", not(feature = "multi_threaded"))))]
        {
            let mut infos = self.write_infos();
            infos.pending_tasks.insert(
                TaskId::LoadChunk(PointCloudNodeKey {
                    id: asset_id,
                    node_id,
                }),
                task,
            );
        }

        #[cfg(any(target_arch = "wasm32", not(feature = "multi_threaded")))]
        task.detach();

        Ok(())
    }

    pub(crate) fn write_infos(&self) -> RwLockWriteGuard<'_, PointCloudServerInfos> {
        self.data
            .infos
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn read_loaders(&self) -> RwLockReadGuard<'_, PointCloudServerLoaders> {
        self.data
            .loaders
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn write_loaders(&self) -> RwLockWriteGuard<'_, PointCloudServerLoaders> {
        self.data
            .loaders
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Deref, DerefMut)]
pub struct PointCloudServerLoaders(
    pub(crate) HashMap<AssetId<PointCloud>, Arc<dyn ErasedOctreeLoader>>,
);

/// Internal data used by [`PointCloudServer`]. This is intended to be used from within an [`Arc`].
pub(crate) struct PointCloudServerData {
    pub(crate) infos: RwLock<PointCloudServerInfos>,
    pub(crate) loaders: Arc<RwLock<PointCloudServerLoaders>>,
    pub(crate) handle_provider: AssetHandleProvider,
    pub(crate) event_sender: Sender<InternalPointCloudEvent>,
    pub(crate) event_receiver: Receiver<InternalPointCloudEvent>,
}

impl PointCloudServerData {
    /// Sends an internal event to the main thread, logging a warning if the receiver was dropped.
    fn send_event(&self, event: InternalPointCloudEvent) {
        if self.event_sender.send(event).is_err() {
            warn!("Dropping internal point cloud event because receiver was closed");
        }
    }

    async fn load_internal<L: OctreeLoader>(
        &self,
        source: L::Source,
        settings: L::Settings,
        handle: Handle<PointCloud>,
    ) -> Result<(), BevyError> {
        let loader = L::from_source(source, settings).await.map_err(Into::into)?;

        let asset_id = handle.id();

        let mut point_cloud = PointCloud::new_octree();

        // Safe to unwrap because it has been instantiated above as octree.
        let octree_topology = point_cloud.topology.as_octree_mut().unwrap();

        let mut builder = OctreeHierarchyBuilder::new();

        let metadata = loader.load_metadata().await.map_err(Into::into)?;
        point_cloud.aabb = metadata.aabb;
        point_cloud.spacing = metadata.spacing;

        loader
            .load_initial_hierarchy(&mut builder)
            .await
            .map_err(Into::into)?;

        let octree_hierarchy: ErasedOctreeHierarchy = builder.into();

        let Some(root) = octree_hierarchy.get_root() else {
            return Err(BevyError::from(
                "Loaded point cloud hierarchy is empty or missing a root node",
            ));
        };

        if point_cloud.aabb.is_none()
            && let Some(aabb) = root.aabb
        {
            point_cloud.aabb = Some(aabb);
        }

        append_hierarchy(octree_topology, octree_hierarchy, None)?;

        self.send_event(InternalPointCloudEvent::Loaded {
            id: asset_id,
            loaded_asset: point_cloud,
            loader: Arc::new(loader),
        });

        Ok(())
    }

    async fn load_sub_hierarchy_internal(
        &self,
        id: AssetId<PointCloud>,
        loader: Arc<dyn ErasedOctreeLoader>,
        hierarchy_node: &PointCloudNode,
    ) -> Result<(), BevyError> {
        match loader.load_sub_hierarchy(hierarchy_node).await {
            Ok(hierarchy_nodes) => {
                self.send_event(InternalPointCloudEvent::SubHierarchyLoaded {
                    id,
                    node_id: hierarchy_node.id,
                    octree_hierarchy: hierarchy_nodes,
                });
            }
            Err(err) => {
                error!("Error loading sub hierarchy: {}", err);
                self.send_event(InternalPointCloudEvent::SubHierarchyLoadFailed {
                    id,
                    node_id: hierarchy_node.id,
                    error: err.to_string(),
                });
            }
        }

        Ok(())
    }

    async fn load_chunk_internal(
        &self,
        id: AssetId<PointCloud>,
        loader: Arc<dyn ErasedOctreeLoader>,
        hierarchy_node: &PointCloudNode,
    ) -> Result<(), BevyError> {
        match loader.load_chunk(hierarchy_node).await {
            Ok(result) => {
                self.send_event(InternalPointCloudEvent::ChunkLoaded {
                    id,
                    node_id: hierarchy_node.id,
                    result,
                });
            }
            Err(err) => {
                error!("Error loading node data: {}", err);
                self.send_event(InternalPointCloudEvent::ChunkLoadFailed {
                    id,
                    node_id: hierarchy_node.id,
                    error: err.to_string(),
                });
            }
        }

        Ok(())
    }
}

/// Internal events for asset load results
pub(crate) enum InternalPointCloudEvent {
    Loaded {
        id: AssetId<PointCloud>,
        loaded_asset: PointCloud,
        loader: Arc<dyn ErasedOctreeLoader>,
    },
    SubHierarchyLoaded {
        id: AssetId<PointCloud>,
        node_id: NodeId,
        octree_hierarchy: ErasedOctreeHierarchy,
    },
    SubHierarchyLoadFailed {
        id: AssetId<PointCloud>,
        node_id: NodeId,
        error: String,
    },
    ChunkLoaded {
        id: AssetId<PointCloud>,
        node_id: NodeId,
        result: ChunkLoadResult,
    },
    ChunkLoadFailed {
        id: AssetId<PointCloud>,
        node_id: NodeId,
        error: String,
    },
}

/// This resource contains a priority queue to determine which nodes to evict first.
/// Nodes that are seen less recently are first in this queue.
#[derive(Resource, Default)]
pub struct PointCloudEvictionQueue {
    pub eviction_queue: PriorityQueue<PointCloudNodeKey, Reverse<u128>>,
}

/// Updates GPU upload and eviction queues for server-managed point clouds,
/// and recomputes total GPU memory used by resident managed chunks.
pub fn update_gpu_upload_and_evict_queues(
    mut views: Query<&VisiblePointCloudOctreeEntities>,
    server_point_clouds: Res<ServerPointClouds>,
    mut gpu_upload_queue: ResMut<GpuUploadQueue>,
    mut gpu_eviction_queue: ResMut<GpuEvictionQueue>,
    mut point_cloud_server_total_size: ResMut<PointCloudServerTotalSize>,
    point_cloud_chunks: Res<Assets<PointCloudChunk>>,
    time: Res<Time<Real>>,
) {
    // Clear upload queue each frame; keep eviction timestamps across frames.
    gpu_upload_queue.clear();

    let now_elapsed = time.elapsed().as_millis();

    for visible_point_cloud_octree_entities in &mut views {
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
}

/// Uploads ready meshes for managed chunks within global and per-frame GPU budgets,
/// evicting lower-priority resident chunks when necessary.
fn load_evict_chunk_meshes(
    settings: Res<PointCloudServerSettings>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut point_cloud_chunks: ResMut<Assets<PointCloudChunk>>,
    mut point_cloud_server_total_size: ResMut<PointCloudServerTotalSize>,
    mut gpu_upload_queue: ResMut<GpuUploadQueue>,
    mut gpu_eviction_queue: ResMut<GpuEvictionQueue>,
    point_cloud_instances: Res<PointCloudInstances>,
    mut commands: Commands,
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

        // Enforce per-frame upload budget for all chunks after the highest-priority one.
        if uploaded_this_frame > 0
            && let Some(max_frame_size) = settings.max_frame_upload_size
            && uploaded_this_frame.saturating_add(vertex_buffer_size) > max_frame_size
        {
            debug!(
                "Reached per-frame upload budget ({} / {} bytes); deferring remaining chunks.",
                uploaded_this_frame, max_frame_size
            );
            break;
        }

        // Evict older or lower-weight chunks until enough global budget is available.
        while point_cloud_server_total_size
            .total_size
            .saturating_add(vertex_buffer_size)
            > settings.max_size
        {
            let Some((evict_key, _)) =
                gpu_eviction_queue.pop_eviction_candidate_if(|_, eviction_priority| {
                    if eviction_priority.last_seen_elapsed < upload_priority.last_seen_elapsed {
                        debug!(
                            "Evicting because last_seen_elapsed {} < {}",
                            eviction_priority.last_seen_elapsed, upload_priority.last_seen_elapsed
                        );
                        true
                    } else if eviction_priority.weight < upload_priority.weight {
                        debug!(
                            "Evicting because weight {} < {}",
                            eviction_priority.weight, upload_priority.weight
                        );
                        true
                    } else {
                        debug!(
                            "Stop evicting because weight {} >= {}",
                            eviction_priority.weight, upload_priority.weight
                        );
                        false
                    }
                })
            else {
                break;
            };

            let Some(mut deallocating_chunk) = point_cloud_chunks.get_mut(evict_key.chunk_id)
            else {
                warn!("Deallocating chunk is missing");
                continue;
            };

            if deallocating_chunk.mesh_handle.take().is_some() {
                point_cloud_server_total_size.total_size = point_cloud_server_total_size
                    .total_size
                    .saturating_sub(deallocating_chunk.vertex_buffer_size);
                debug!("Deallocated chunk {:?}", evict_key.id);
            }
        }

        if point_cloud_server_total_size
            .total_size
            .saturating_add(vertex_buffer_size)
            > settings.max_size
        {
            debug!("Not enough memory to load more chunks.");
            break;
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

        debug!("Allocated chunk {:?}", key.id);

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
