#![expect(missing_docs, reason = "Not all docs are written yet.")]
#![recursion_limit = "256"]

use bevy::{
    app::{App, Last, Plugin},
    asset::{AssetApp, AssetEvent, Assets},
    camera::primitives::Aabb,
    ecs::{
        entity::Entity,
        hierarchy::ChildOf,
        lifecycle::HookContext,
        message::MessageReader,
        query::{Added, Changed},
        system::{Commands, Query, Res},
        world::DeferredWorld,
    },
    log::{debug, warn},
    mesh::Mesh3d,
    platform::collections::HashMap,
    render::{batching::NoAutomaticBatching, RenderDebugFlags},
    shader::load_shader_library,
};

mod components;
mod load_tasks;
#[cfg(feature = "server")]
mod loader;
mod materials;
mod point_cloud;
pub mod prelude;
pub mod render;
mod resources;
#[cfg(feature = "server")]
mod server;
mod view_settings;
mod visibility;

pub use components::*;
pub use load_tasks::*;
#[cfg(feature = "server")]
pub use loader::*;
pub use materials::*;
pub use point_cloud::*;
pub use resources::*;
#[cfg(feature = "server")]
pub use server::*;
pub use view_settings::*;
pub use visibility::*;

#[cfg(feature = "las")]
use crate::las::LasLoaderPlugin;
use crate::render::RenderPointCloudPlugin;

#[derive(Default)]
pub struct PointCloudPlugin {
    /// Debugging flags that can optionally be set when constructing the renderer.
    pub debug_flags: RenderDebugFlags,
    /// Memory budgets and loading limits of the point cloud server.
    #[cfg(feature = "server")]
    pub settings: PointCloudServerSettings,
}

impl Plugin for PointCloudPlugin {
    fn build(&self, app: &mut App) {
        load_shader_library!(app, "render/forward_io.wesl");
        load_shader_library!(app, "render/functions.wesl");
        load_shader_library!(app, "render/pointcloud_types.wesl");
        load_shader_library!(app, "render/pointcloud_bindings.wesl");
        load_shader_library!(app, "render/pointcloud_functions.wesl");

        app.init_asset::<PointCloud>()
            .init_asset::<PointCloudChunk>()
            .register_asset_reflect::<PointCloud>()
            .register_asset_reflect::<PointCloudChunk>()
            .init_resource::<PointCloudInstances>();

        app.world_mut()
            .register_component_hooks::<PointCloud3d>()
            .on_insert(on_insert_point_cloud_3d)
            .on_discard(on_discard_point_cloud_3d);

        app.world_mut()
            .register_component_hooks::<PointCloudChunk3d>()
            .on_insert(on_insert_point_cloud_chunk_3d)
            .on_discard(on_discard_point_cloud_chunk_3d);

        #[cfg(feature = "server")]
        app.add_plugins(PointCloudServerPlugin {
            settings: self.settings.clone(),
        });
        app.add_plugins(PointCloudVisiblityPlugin);
        app.add_plugins(RenderPointCloudPlugin::new(self.debug_flags));

        // TODO: do not load all materials by default
        app.add_plugins(SimplePointCloudMaterialPlugin);
        app.add_plugins(StandardPointCloudMaterialPlugin);

        app.add_systems(
            Last,
            (
                spawn_point_cloud_chunks,
                spawn_splat_point_cloud_chunks_from_asset_loader,
                spawn_flat_point_cloud_chunks_on_insert,
            ),
        );

        #[cfg(feature = "las")]
        app.add_plugins(LasLoaderPlugin);

        // prevents automatic batching of point clouds (for transparent phases)
        app.register_required_components::<PointCloud3d, NoAutomaticBatching>();
    }
}

pub fn on_insert_point_cloud_3d(
    mut world: DeferredWorld<'_>,
    HookContext { entity, .. }: HookContext,
) {
    // then add point cloud asset tracking
    if let Some(PointCloud3d(handle)) = world.get::<PointCloud3d>(entity).cloned() {
        let mut instances = world.resource_mut::<PointCloudInstances>();
        let entities = instances.entry(handle.id()).or_default();
        entities.insert(entity, PointCloudChunks::default());
        // info!("on_insert_point_cloud_3d: {:#?}", instances);
    }
}

pub fn on_discard_point_cloud_3d(
    mut world: DeferredWorld<'_>,
    HookContext { entity, .. }: HookContext,
) {
    // remove previous point cloud asset tracking
    if let Some(PointCloud3d(handle)) = world.get::<PointCloud3d>(entity).cloned() {
        let mut instances = world.resource_mut::<PointCloudInstances>();
        let Some(entities) = instances.get_mut(&handle.id()) else {
            warn!(
                "No entries found in PointCloudInstances when despawning point cloud {:?}",
                entity
            );
            return;
        };
        entities.remove(&entity);

        // info!("on_discard_point_cloud_3d: {:#?}", instances);
    }
}

pub fn on_insert_point_cloud_chunk_3d(
    mut world: DeferredWorld<'_>,
    HookContext { entity, .. }: HookContext,
) {
    // add point cloud asset tracking
    if let (Some(PointCloudChunk3d(chunk_handle)), maybe_parent) = (
        world.get::<PointCloudChunk3d>(entity).cloned(),
        world.get::<ChildOf>(entity),
    ) {
        let point_cloud_entity = {
            if let Some(&ChildOf(parent_entity)) = maybe_parent
                && world.entity(parent_entity).contains::<PointCloud3d>()
            {
                parent_entity
            } else {
                entity
            }
        };
        if let Some(PointCloud3d(point_cloud_handle)) =
            world.get::<PointCloud3d>(point_cloud_entity).cloned()
        {
            let mut instances = world.resource_mut::<PointCloudInstances>();
            let entities = instances.entry(point_cloud_handle.id()).or_default();
            let chunk_entities = entities.entry(point_cloud_entity).or_default();
            chunk_entities.insert(chunk_handle.id(), entity);

            // info!("on_insert_point_cloud_chunk_3d: {:#?}", instances);
        } else {
            warn!("on_insert_point_cloud_chunk_3d: PointCloud3d entity not found.");
        }
    } else {
        warn!(
            "on_insert_point_cloud_chunk_3d: some entities not found for entity {:?}",
            entity
        );
    }
}

pub fn on_discard_point_cloud_chunk_3d(
    mut world: DeferredWorld<'_>,
    HookContext { entity, .. }: HookContext,
) {
    // remove previous point cloud asset tracking
    if let (Some(PointCloudChunk3d(chunk_handle)), maybe_parent) = (
        world.get::<PointCloudChunk3d>(entity).cloned(),
        world.get::<ChildOf>(entity),
    ) {
        let point_cloud_entity = {
            if let Some(&ChildOf(parent_entity)) = maybe_parent {
                if let Ok(parent) = world.get_entity(parent_entity) {
                    if parent.contains::<PointCloud3d>() {
                        parent_entity
                    } else {
                        entity
                    }
                } else {
                    // The parent was despawned first, return early. A point cloud root
                    // has nothing to clean up here, so only warn for a child chunk.
                    if !world.entity(entity).contains::<PointCloud3d>() {
                        warn!("Parent not found when despawning chunk {:?}", entity);
                    }
                    return;
                }
            } else {
                entity
            }
        };

        // do not cleanup the root here
        if point_cloud_entity == entity {
            return;
        }

        if let Some(PointCloud3d(point_cloud_handle)) =
            world.get::<PointCloud3d>(point_cloud_entity).cloned()
        {
            let mut instances = world.resource_mut::<PointCloudInstances>();
            let Some(entities) = instances.get_mut(&point_cloud_handle.id()) else {
                warn!(
                    "No entries found in PointCloudInstances when despawning chunk {:?}",
                    entity
                );
                return;
            };
            let Some(chunk_entities) = entities.get_mut(&point_cloud_entity) else {
                warn!(
                    "No chunk_entities found in PointCloudInstances when despawning chunk {:?}",
                    entity
                );
                return;
            };

            chunk_entities.remove(&chunk_handle.id());
        } else {
            warn!("on_insert_point_cloud_chunk_3d: PointCloud3d entity not found.");
        }
    } else {
        warn!(
            "on_discard_point_cloud_chunk_3d: some entities not found for entity {:?}",
            entity
        );
    }
}

/// This system spawn point cloud chunks, when a point cloud 3d is spawned.
/// Chunks are spawned as direct child of the point cloud 3d, but are hierarchicaly organised
/// between themselves using [`ChildChunkOf`] relation.
pub fn spawn_point_cloud_chunks(
    mut commands: Commands,
    point_clouds: Res<Assets<PointCloud>>,
    point_cloud_chunks: Res<Assets<PointCloudChunk>>,
    query: Query<(Entity, &PointCloud3d), Added<PointCloud3d>>,
) {
    // Map to associate SlotMap's NodeId with Bevy's Entity.
    // Preserve allocations
    let mut node_to_entity = HashMap::new();

    for (root_entity, point_cloud_comp) in &query {
        node_to_entity.clear();
        let Some(point_cloud) = point_clouds.get(point_cloud_comp) else {
            continue;
        };
        let Some(octree) = point_cloud.topology.as_octree() else {
            continue;
        };

        node_to_entity.reserve(octree.nodes.len());

        for node in octree.iter_loaded_chunks() {
            if let Some(chunk_handle) = &node.chunk_handle {
                // Link to the chunk to its parent chunk if any, and always to the point cloud
                let chunk_entity = if let Some(parent_id) = node.parent_id
                    && let Some(&parent_entity) = node_to_entity.get(&parent_id)
                {
                    commands
                        .spawn((
                            PointCloudChunk3d(chunk_handle.clone()),
                            ChildOf(root_entity),
                            ChildChunkOf(parent_entity),
                        ))
                        .id()
                } else {
                    // Or directly on the point cloud root
                    commands
                        .entity(root_entity)
                        .insert(PointCloudChunk3d(chunk_handle.clone()));

                    root_entity
                };
                node_to_entity.insert(node.id, chunk_entity);

                // Spawn [`Mesh3d`] entity only for the root chunk, so we have a
                // [`RenderMeshInstanceCpu`] or [`RenderMeshInstanceGpu`] available later.
                if node.depth == 0 {
                    // Set the aabb if any
                    if let Some(aabb) = node.aabb {
                        commands.entity(chunk_entity).insert(aabb);
                    }
                    // Now look for the mesh
                    if let Some(chunk) = point_cloud_chunks.get(chunk_handle.id())
                        && let Some(mesh_handle) = &chunk.mesh_handle
                    {
                        commands
                            .entity(chunk_entity)
                            .insert(Mesh3d(mesh_handle.clone()));
                    }
                }
            }
        }
    }
}

/// Attaches the chunk, mesh, and bounds to existing [`PointCloud3d`] entities once a flat
/// [`PointCloud`] asset finishes loading.
fn spawn_splat_point_cloud_chunks_from_asset_loader(
    mut events: MessageReader<AssetEvent<PointCloud>>,
    point_clouds: Res<Assets<PointCloud>>,
    point_cloud_chunks: Res<Assets<PointCloudChunk>>,
    point_cloud_instances: Res<PointCloudInstances>,
    mut commands: Commands,
) {
    for event in events.read() {
        match event {
            AssetEvent::Added { id } => {
                debug!("PointCloud added: {:?}", id);
            }
            AssetEvent::LoadedWithDependencies { id } => {
                debug!("PointCloud loaded with dependencies: {:?}", id);

                let Some(point_cloud) = point_clouds.get(*id) else {
                    continue;
                };

                let Some(instances) = point_cloud_instances.get(id) else {
                    continue;
                };

                let Some(bundle) = flat_chunk_bundle(point_cloud, &point_cloud_chunks) else {
                    continue;
                };

                let insert_batch = instances
                    .keys()
                    .map(|&entity| (entity, bundle.clone()))
                    .collect::<Vec<_>>();

                commands.insert_batch(insert_batch);
            }
            AssetEvent::Modified { id } => {
                debug!("PointCloud modified: {:?}", id);
            }
            AssetEvent::Removed { id } => {
                debug!("PointCloud removed: {:?}", id);
            }
            AssetEvent::Unused { id } => {
                debug!("PointCloud unused: {:?}", id);
            }
        }
    }
}

/// Components that make a flat point cloud drawable: its single chunk, the chunk's mesh and
/// bounds. `None` for other topologies, or while the chunk, mesh handle or bounds are missing.
fn flat_chunk_bundle(
    point_cloud: &PointCloud,
    point_cloud_chunks: &Assets<PointCloudChunk>,
) -> Option<(PointCloudChunk3d, Mesh3d, Aabb)> {
    let chunk_handle = point_cloud.topology.as_flat()?;
    let chunk = point_cloud_chunks.get(chunk_handle)?;
    // TODO handle the case where the mesh handle is not yet available ?
    let mesh_handle = chunk.mesh_handle.as_ref()?;
    let aabb = chunk.aabb?;
    Some((
        PointCloudChunk3d(chunk_handle.clone()),
        Mesh3d(mesh_handle.clone()),
        aabb,
    ))
}

/// Attaches the chunk of a flat point cloud when a [`PointCloud3d`] is inserted and its assets
/// are already there: an asset created with [`Assets::add`], or a second entity spawned on an
/// asset that loaded earlier. [`AssetEvent::LoadedWithDependencies`] covers only the entities
/// that exist when an asset finishes loading.
fn spawn_flat_point_cloud_chunks_on_insert(
    point_clouds: Res<Assets<PointCloud>>,
    point_cloud_chunks: Res<Assets<PointCloudChunk>>,
    query: Query<(Entity, &PointCloud3d), Changed<PointCloud3d>>,
    mut commands: Commands,
) {
    for (entity, point_cloud_comp) in &query {
        if let Some(point_cloud) = point_clouds.get(point_cloud_comp)
            && let Some(bundle) = flat_chunk_bundle(point_cloud, &point_cloud_chunks)
        {
            commands.entity(entity).insert(bundle);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::{
        asset::AssetPlugin,
        math::Vec3,
        mesh::{Mesh, PrimitiveTopology},
        prelude::*,
    };

    use super::*;

    fn flat_cloud(app: &mut App) -> Handle<PointCloud> {
        let world = app.world_mut();
        let mesh = Mesh::new(PrimitiveTopology::PointList, Default::default());
        let mesh_handle = world.resource_mut::<Assets<Mesh>>().add(mesh.clone());
        let aabb = Aabb::from_min_max(Vec3::ZERO, Vec3::ONE);
        let chunk = world
            .resource_mut::<Assets<PointCloudChunk>>()
            .add(PointCloudChunk {
                topology: PointCloudChunkTopology::Flat,
                point_count: 0,
                mesh: Some(mesh),
                mesh_handle: Some(mesh_handle),
                aabb: Some(aabb),
                vertex_buffer_size: 0,
            });
        world.resource_mut::<Assets<PointCloud>>().add(PointCloud {
            topology: PointCloudTopology::Flat(chunk),
            spacing: None,
            aabb: Some(aabb),
        })
    }

    fn is_drawable(app: &App, entity: Entity) -> bool {
        let entity = app.world().entity(entity);
        entity.contains::<PointCloudChunk3d>()
            && entity.contains::<Mesh3d>()
            && entity.contains::<Aabb>()
    }

    #[test]
    fn flat_cloud_from_assets_add_gets_its_chunk_also_when_spawned_later() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<PointCloud>()
            .init_asset::<PointCloudChunk>()
            .add_systems(Last, spawn_flat_point_cloud_chunks_on_insert);

        let handle = flat_cloud(&mut app);
        let first = app.world_mut().spawn(PointCloud3d(handle.clone())).id();
        app.update();
        assert!(is_drawable(&app, first));

        // A second entity on the same, already present asset, one frame later.
        let second = app.world_mut().spawn(PointCloud3d(handle)).id();
        app.update();
        assert!(is_drawable(&app, second));
    }

    /// Builds an octree point cloud with two chunks: a root (depth 0) and one child.
    fn octree_cloud(app: &mut App) -> Handle<PointCloud> {
        let world = app.world_mut();
        let mesh = Mesh::new(PrimitiveTopology::PointList, Default::default());
        let mesh_handle = world.resource_mut::<Assets<Mesh>>().add(mesh.clone());
        let aabb = Aabb::from_min_max(Vec3::ZERO, Vec3::ONE);

        let mut point_cloud = PointCloud::new_octree();
        let octree = point_cloud.topology.as_octree_mut().unwrap();

        let root_id = octree
            .insert_root(
                InsertNodeParams {
                    status: PointCloudNodeStatus::Loaded,
                    point_count: 0,
                    aabb: Some(aabb),
                },
                NodeData::default(),
            )
            .unwrap();

        let child_id = octree
            .insert_child(
                root_id,
                ChildIndex::X_0_Y_0_Z_0,
                InsertNodeParams {
                    status: PointCloudNodeStatus::Loaded,
                    point_count: 0,
                    aabb: Some(aabb),
                },
                NodeData::default(),
            )
            .unwrap();

        let root_node = octree.get_node_mut(root_id).unwrap();

        let root_chunk = world
            .resource_mut::<Assets<PointCloudChunk>>()
            .add(PointCloudChunk {
                topology: PointCloudChunkTopology::OctreeNode(PointCloudChunkOctreeNode {
                    node_id: root_node.id,
                    parent_id: root_node.parent_id,
                    depth: root_node.depth,
                    child_index: root_node.child_index,
                    name: root_node.name.clone(),
                    offset: None,
                }),
                point_count: 0,
                mesh: Some(mesh),
                mesh_handle: Some(mesh_handle),
                aabb: Some(aabb),
                vertex_buffer_size: 0,
            });

        root_node.chunk_handle = Some(root_chunk);

        let child_node = octree.get_node_mut(child_id).unwrap();

        let child_chunk = world
            .resource_mut::<Assets<PointCloudChunk>>()
            .add(PointCloudChunk {
                topology: PointCloudChunkTopology::OctreeNode(PointCloudChunkOctreeNode {
                    node_id: child_node.id,
                    parent_id: child_node.parent_id,
                    depth: child_node.depth,
                    child_index: child_node.child_index,
                    name: child_node.name.clone(),
                    offset: None,
                }),
                point_count: 0,
                mesh: None,
                mesh_handle: None,
                aabb: Some(aabb),
                vertex_buffer_size: 0,
            });

        child_node.chunk_handle = Some(child_chunk);

        world.resource_mut::<Assets<PointCloud>>().add(point_cloud)
    }

    #[test]
    fn octree_cloud_spawns_root_chunk_on_entity_and_child_chunk_as_child() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<PointCloud>()
            .init_asset::<PointCloudChunk>()
            .add_systems(Last, spawn_point_cloud_chunks);

        let handle = octree_cloud(&mut app);
        let root = app.world_mut().spawn(PointCloud3d(handle)).id();
        app.update();

        // The root entity gets PointCloudChunk3d + Mesh3d + Aabb (depth == 0).
        assert!(is_drawable(&app, root));

        // The child chunk is a child entity with ChildOf(root) and ChildChunkOf(root).
        let mut query = app
            .world_mut()
            .query_filtered::<(Entity, &ChildOf, &ChildChunkOf), With<PointCloudChunk3d>>();
        let children: Vec<_> = query.iter(app.world()).collect();
        assert_eq!(children.len(), 1);
        let (child, child_of, child_chunk_of) = children[0];
        assert_eq!(child_of.parent(), root);
        assert_eq!(child_chunk_of.parent(), root);
        // No Mesh3d on non-root chunks.
        assert!(!app.world().entity(child).contains::<Mesh3d>());
    }

    #[test]
    fn flat_cloud_loaded_with_dependencies_makes_existing_entities_drawable() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<PointCloud>()
            .init_asset::<PointCloudChunk>()
            .init_resource::<PointCloudInstances>()
            .add_systems(Last, spawn_splat_point_cloud_chunks_from_asset_loader);

        // The hook fills PointCloudInstances when PointCloud3d is inserted.
        app.world_mut()
            .register_component_hooks::<PointCloud3d>()
            .on_insert(on_insert_point_cloud_3d);

        // The entity exists BEFORE the asset finishes loading.
        let handle = Handle::<PointCloud>::default();
        let entity = app.world_mut().spawn(PointCloud3d(handle.clone())).id();
        app.update();
        assert!(!is_drawable(&app, entity));

        // The asset lands in Assets, then the LoadedWithDependencies event fires.
        let handle = flat_cloud(&mut app);
        // Swap the entity's handle for the real asset handle.
        app.world_mut()
            .entity_mut(entity)
            .insert(PointCloud3d(handle.clone()));
        app.world_mut()
            .write_message(AssetEvent::LoadedWithDependencies { id: handle.id() });
        app.update();

        assert!(is_drawable(&app, entity));
    }
}
