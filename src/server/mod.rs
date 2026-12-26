mod byte_source;
mod diagnostics;
mod eviction;
// Keeps task handles alive; single-threaded and wasm builds detach tasks instead.
#[cfg(not(any(target_arch = "wasm32", not(feature = "multi_threaded"))))]
mod infos;
mod octree_loader;
mod resources;
mod streaming_state;
mod task;

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, OnceLock, PoisonError, RwLockReadGuard, RwLockWriteGuard,
};

use bevy::{
    app::{Last, Plugin, PostUpdate},
    asset::{AssetEventSystems, AssetHandleProvider, AssetId, Assets, Handle},
    ecs::{error::BevyError, resource::Resource, schedule::IntoScheduleConfigs, world::FromWorld},
    log::{error, warn},
    platform::{collections::HashMap, sync::RwLock},
    prelude::{Deref, DerefMut},
    reflect::Reflect,
    render::{Render, RenderApp, RenderSystems},
    tasks::IoTaskPool,
    window::RequestRedraw,
};
use crossbeam_channel::{Receiver, Sender};
use thiserror::Error;

use crate::{
    NodeId, PointCloud, PointCloudLoadTasks, PointCloudNode, PointCloudNodeStatus,
    PointCloudServerSystems, PointCloudVisibilitySystems,
};

pub use byte_source::*;
pub use diagnostics::PointCloudServerDiagnosticsPlugin;
pub use eviction::*;
#[cfg(not(any(target_arch = "wasm32", not(feature = "multi_threaded"))))]
use infos::*;
pub use octree_loader::*;
pub use resources::*;
pub use streaming_state::PointCloudStreamingState;
pub use task::*;

#[derive(Default)]
pub struct PointCloudServerPlugin {
    pub settings: PointCloudServerSettings,
}

impl Plugin for PointCloudServerPlugin {
    fn build(&self, app: &mut bevy::app::App) {
        let mut settings = self.settings.clone();
        if settings.max_cpu_size < settings.max_size {
            warn!(
                "max_cpu_size ({} bytes) is smaller than max_size ({} bytes); a GPU-resident \
                 chunk's mesh is always also CPU-resident, so clamping max_cpu_size up to max_size.",
                settings.max_cpu_size, settings.max_size
            );
            settings.max_cpu_size = settings.max_size;
        }

        app.insert_resource(settings)
            .init_resource::<PointCloudServer>()
            .init_resource::<ServerPointClouds>()
            .init_resource::<PointCloudServerTotalSize>()
            .init_resource::<PointCloudCpuServerTotalSize>()
            .init_resource::<PointCloudLoadTasks>()
            .init_resource::<GpuUploadQueue>()
            .init_resource::<GpuEvictionQueue>()
            .init_resource::<CpuEvictionQueue>()
            .init_resource::<PointCloudStreamingState>()
            // Usually registered by `WindowPlugin`, which headless apps may not have.
            .add_message::<RequestRedraw>()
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
                    (
                        diagnostics::clamp_server_settings.run_if(
                            bevy::ecs::schedule::common_conditions::resource_changed::<
                                PointCloudServerSettings,
                            >,
                        ),
                        update_gpu_upload_and_evict_queues,
                        load_evict_chunk_meshes,
                        evict_cpu_chunks,
                    )
                        .chain()
                        .in_set(PointCloudServerSystems),
                    // after both the cameras and the directional light cascades have queued their
                    // load requests for this frame
                    process_point_cloud_load_tasks
                        .after(PointCloudVisibilitySystems::CheckLightVisibility),
                ),
            )
            .add_systems(Last, streaming_state::update_streaming_state);
    }

    // Not in `build`: `WinitPlugin` and `RenderPlugin` may be added after this plugin.
    fn finish(&self, app: &mut bevy::app::App) {
        #[cfg(feature = "winit")]
        {
            use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};

            let world = app.world();
            if let Some(proxy) = world.get_resource::<EventLoopProxyWrapper>() {
                let proxy = (**proxy).clone();
                world.resource::<PointCloudServer>().set_waker(move || {
                    // Fails only when the event loop is closed: the app is exiting.
                    let _ = proxy.send_event(WinitUserEvent::WakeUp);
                });
            }
        }

        let server = app.world().resource::<PointCloudServer>().clone();
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(server).add_systems(
                Render,
                streaming_state::wake_while_pipelines_compile.in_set(RenderSystems::Cleanup),
            );
        }
    }
}

#[derive(Resource, Clone, Debug, Reflect)]
pub struct PointCloudServerSettings {
    /// Maximum total GPU memory budget allocated to managed point cloud chunks (in bytes).
    pub max_size: usize,
    /// Maximum total CPU memory budget allocated to managed point cloud chunks' decoded mesh
    /// payloads (in bytes). Since GPU upload clones from the CPU-resident mesh, this must be
    /// greater than or equal to `max_size`; a smaller value is clamped up with a warning when
    /// the plugin is built.
    pub max_cpu_size: usize,
    /// Maximum amount of chunk mesh data uploaded to GPU memory in a single frame (in bytes).
    /// The highest-priority chunk in a frame is exempt from this per-frame cap.
    pub max_frame_upload_size: Option<usize>,
    pub max_concurrent_hierarchy_load_task: usize,
    pub max_concurrent_chunks_load_task: usize,
    /// Minimum relative margin (e.g. `0.25` = 25%) a GPU-resident chunk's screen-space weight must
    /// be *below* an upload candidate's weight before it is evicted to make room for it. Without
    /// this margin, two chunks with near-identical weight (e.g. settling camera damping, or a
    /// per-frame visibility budget boundary) can repeatedly swap which one is evicted, causing
    /// visible flickering between siblings.
    pub eviction_weight_margin: f32,
    /// Minimum time (in milliseconds) a chunk must have gone unseen before it becomes eligible
    /// for eviction purely because it is stale. A chunk that briefly drops out of the visible set
    /// for a single frame (e.g. at a per-frame point/node visibility budget boundary) is not
    /// immediately evicted and reloaded next frame; it must stay unseen for at least this long.
    pub eviction_grace_period_ms: u128,
}

impl Default for PointCloudServerSettings {
    fn default() -> Self {
        Self {
            max_size: 512 * 1024 * 1024,      // 512 MiB
            max_cpu_size: 1024 * 1024 * 1024, // 1 GiB
            max_frame_upload_size: None,
            max_concurrent_hierarchy_load_task: 4,
            max_concurrent_chunks_load_task: 8,
            eviction_weight_margin: 0.25,
            eviction_grace_period_ms: 250,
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
                #[cfg(not(any(target_arch = "wasm32", not(feature = "multi_threaded"))))]
                infos: RwLock::new(PointCloudServerInfos::default()),
                loaders: Arc::new(RwLock::new(PointCloudServerLoaders(HashMap::new()))),
                handle_provider,
                event_sender,
                event_receiver,
                waker: OnceLock::new(),
                initial_loads: AtomicUsize::new(0),
            }),
        }
    }
}

impl PointCloudServer {
    /// Sets the function called, from a loading task, each time a load ends: it must make the app
    /// run a frame, which will consume the result.
    ///
    /// With the `winit` feature, this is done automatically for apps using Bevy's `WinitPlugin`.
    /// Call it only with a custom runner that doesn't update the app continuously. Only the first
    /// call has an effect.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        let _ = self.data.waker.set(Box::new(waker));
    }

    /// Number of point clouds whose metadata and initial hierarchy are still loading.
    pub fn initial_loads_in_flight(&self) -> usize {
        self.data.initial_loads.load(Ordering::Acquire)
    }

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
        data.initial_loads.fetch_add(1, Ordering::AcqRel);

        let task = IoTaskPool::get().spawn(async move {
            if let Err(err) = data
                .load_internal::<L>(source, default_settings, owned_handle)
                .await
            {
                error!("{}", err);
            }
            data.initial_loads.fetch_sub(1, Ordering::AcqRel);
            // A failure sends no event, but still changes the streaming state.
            data.wake();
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
                TaskId::LoadSubHierarchy(crate::PointCloudNodeKey {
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
                TaskId::LoadChunk(crate::PointCloudNodeKey {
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

    #[cfg(not(any(target_arch = "wasm32", not(feature = "multi_threaded"))))]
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
    #[cfg(not(any(target_arch = "wasm32", not(feature = "multi_threaded"))))]
    pub(crate) infos: RwLock<PointCloudServerInfos>,
    pub(crate) loaders: Arc<RwLock<PointCloudServerLoaders>>,
    pub(crate) handle_provider: AssetHandleProvider,
    pub(crate) event_sender: Sender<InternalPointCloudEvent>,
    pub(crate) event_receiver: Receiver<InternalPointCloudEvent>,
    /// See [`PointCloudServer::set_waker`].
    waker: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// See [`PointCloudServer::initial_loads_in_flight`].
    initial_loads: AtomicUsize,
}

impl PointCloudServerData {
    /// Makes a reactive app run a frame.
    fn wake(&self) {
        if let Some(waker) = self.waker.get() {
            waker();
        }
    }

    /// Sends an internal event to the main thread and wakes it up, logging a warning if the
    /// receiver was dropped.
    fn send_event(&self, event: InternalPointCloudEvent) {
        if self.event_sender.send(event).is_err() {
            warn!("Dropping internal point cloud event because receiver was closed");
        }
        self.wake();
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
