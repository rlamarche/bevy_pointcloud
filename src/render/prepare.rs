#[cfg(feature = "trace")]
use bevy::log::info_span;
use bevy::{
    core_pipeline::core_3d::Transparent3d,
    ecs::{
        entity::Entity,
        query::With,
        system::{Commands, Local, Query, Res, ResMut},
    },
    log::{debug, warn},
    pbr::{LightEntity, MeshUniform, RenderMeshInstances},
    platform::collections::{hash_map::Entry, HashMap},
    render::{
        camera::ExtractedCamera,
        material_bind_groups::MaterialBindingId,
        mesh::allocator::MeshAllocator,
        render_phase::ViewSortedRenderPhases,
        render_resource::{
            Extent3d, GpuArrayBuffer, TexelCopyBufferLayout, TextureDescriptor, TextureDimension,
            TextureFormat::Rgba8Uint, TextureUsages, TextureViewDescriptor, UniformBuffer,
        },
        renderer::{RenderDevice, RenderQueue},
        sync_world::MainEntity,
        texture::CachedTexture,
        view::{
            ExtractedView, RenderShadowMapVisibleEntities, RenderVisibleEntities,
            RetainedViewEntity,
        },
    },
};
use bytemuck::{Pod, Zeroable};

use crate::{
    render::{
        deferred::{AlphaMask3dChunkDeferred, Opaque3dChunkDeferred},
        render_phase::ViewBinnedChunksRenderPhases,
        FallbackVisibleNodesTexture, Opaque3dChunk, PointCloudUniform, PreparedPointCloudUniform,
        PreparedPointCloudUniforms, RenderMaterialBindings, RenderOctreeInstancesIndex,
        RenderPointCloudChunkInstances, RenderPointCloudInstances,
        RenderPointCloudMaterialInstances, RenderShadowMapVisiblePointCloudEntities,
        RenderVisiblePointCloudChunkEntity, RenderVisiblePointCloudEntities, ShadowChunk,
        VisibleNodesTexture,
    },
    NodeId, PointCloud3d, PointCloudChunk3d, PointCloudTopologyKind,
};

pub const MAX_NODES: usize = 2048;

/// This system prepares the point cloud uniforms.
/// Note that for the moment, all chunks of a point cloud uses the same point cloud uniform, to
/// reduce bindings upon rendering.
pub fn prepare_point_cloud_uniforms(
    point_cloud_instances: Res<RenderPointCloudInstances>,
    mesh_instances: Res<RenderMeshInstances>,
    mesh_allocator: Res<MeshAllocator>,
    mesh_material_ids: Res<RenderPointCloudMaterialInstances>,
    render_material_bindings: Res<RenderMaterialBindings>,
    mut prepared_point_cloud_uniforms: ResMut<PreparedPointCloudUniforms>,
    items: Query<&MainEntity, With<PointCloud3d>>,
    render_device: Res<RenderDevice>,
    render_queue: Res<RenderQueue>,
    render_octree_instances_index: Res<RenderOctreeInstancesIndex>,
) {
    for main_entity in items {
        let Some(point_cloud_instance) = point_cloud_instances.get(main_entity) else {
            // if the instance is missing, it means that it is not visible
            // warn!("missing point cloud instance {:?}", main_entity);
            // TODO: find a faster way ? (eg: extracting only visible entities)
            continue;
        };

        let point_cloud_material = mesh_material_ids.point_cloud_material(*main_entity);
        let material_bindings_index = if let Some(point_cloud_material) = point_cloud_material {
            render_material_bindings
                .get(&point_cloud_material)
                .copied()
                .unwrap_or_default()
        } else {
            // Use a dummy material binding ID.
            MaterialBindingId::default()
        };

        let Some(mesh_asset_id) = mesh_instances.mesh_asset_id(*main_entity) else {
            warn!("Mesh asset id missing for point cloud {:?}", main_entity);
            continue;
        };
        let first_vertex_index = match mesh_allocator.mesh_vertex_slice(&mesh_asset_id) {
            Some(mesh_vertex_slice) => mesh_vertex_slice.range.start,
            None => 0,
        };

        let metadata_index = mesh_allocator
            .mesh_metadata_slice(&mesh_asset_id)
            .map(|mesh_metadata_slice| mesh_metadata_slice.range.start);

        let mesh_uniform = MeshUniform::new(
            &point_cloud_instance.transforms,
            first_vertex_index,
            material_bindings_index.slot,
            None,
            None,
            None,
            None,
            metadata_index,
        );

        let octree_index = if matches!(
            point_cloud_instance.topology,
            PointCloudTopologyKind::Octree
        ) {
            let Some(octree_index) = render_octree_instances_index
                .get(&point_cloud_instance.entity.id())
                .map(|octree_index| octree_index.index())
            else {
                continue;
            };
            octree_index
        } else {
            u32::MAX
        };

        let point_cloud_uniform = PointCloudUniform::new(
            &point_cloud_instance.aabb,
            &point_cloud_instance.model_aabb,
            octree_index,
            point_cloud_instance.spacing.unwrap_or_default(),
            &point_cloud_instance.transforms,
            material_bindings_index.slot,
            &point_cloud_instance.splat_settings,
        );

        // create the buffer & bind group, and write it
        match prepared_point_cloud_uniforms.entry(point_cloud_instance.entity) {
            Entry::Occupied(mut entry) => {
                let value = entry.get_mut();
                value.mesh_uniform_buffer.clear();
                value.mesh_uniform_buffer.push(mesh_uniform);
                value
                    .mesh_uniform_buffer
                    .write_buffer(&render_device, &render_queue);
                value.point_cloud_uniform_buffer.set(point_cloud_uniform);
                value
                    .point_cloud_uniform_buffer
                    .write_buffer(&render_device, &render_queue);
            }
            Entry::Vacant(entry) => {
                let mut mesh_uniform_buffer = GpuArrayBuffer::new(&render_device.limits());
                mesh_uniform_buffer.push(mesh_uniform);
                mesh_uniform_buffer.write_buffer(&render_device, &render_queue);
                let mut point_cloud_uniform_buffer = UniformBuffer::from(point_cloud_uniform);
                point_cloud_uniform_buffer.write_buffer(&render_device, &render_queue);

                entry.insert(PreparedPointCloudUniform {
                    mesh_uniform_buffer,
                    point_cloud_uniform_buffer,
                });
            }
        };
        // Uniforms of removed point clouds are freed in `update_render_octree_index`.
    }
}

/// The data layout for the texture containing visible nodes data
#[derive(Default, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct VisibleOctreeNodeUniform {
    // the children mask
    pub children_mask: u8,
    pub offset: u8,
    // index of the first child
    pub first_child_index: u16,
}

impl ::core::fmt::Debug for VisibleOctreeNodeUniform {
    #[inline]
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        write!(
            f,
            "mask = {:b} first_child_index = {:?}",
            self.children_mask, self.first_child_index
        )?;
        Ok(())
    }
}

pub fn prepare_point_cloud_visible_entities(
    mut render_visible_point_cloud_entities: Query<
        &mut RenderVisiblePointCloudEntities,
        With<ExtractedView>,
    >,
) {
    for mut render_visible_point_cloud_entities in &mut render_visible_point_cloud_entities {
        render_visible_point_cloud_entities.prepare_for_new_frame();
    }
}

pub fn prepare_shadow_map_point_cloud_visible_entities(
    mut render_shadow_map_visible_point_cloud_entities: Query<
        &mut RenderShadowMapVisiblePointCloudEntities,
    >,
) {
    for mut render_shadow_map_visible_point_cloud_entities in
        &mut render_shadow_map_visible_point_cloud_entities
    {
        render_shadow_map_visible_point_cloud_entities.prepare_for_new_frame();
    }
}

pub fn update_point_cloud_visible_entities(
    render_point_cloud_chunk_instances: Res<RenderPointCloudChunkInstances>,
    mut render_visible_point_cloud_entities: Query<
        (&RenderVisibleEntities, &mut RenderVisiblePointCloudEntities),
        With<ExtractedView>,
    >,
) {
    render_visible_point_cloud_entities.par_iter_mut().for_each(
        |(visible_entities, mut render_visible_point_cloud_entities)| {
            let Some(visible_entities_class) = visible_entities.get::<PointCloudChunk3d>() else {
                return;
            };
            for (render_entity, visible_entity) in &visible_entities_class.added_entities {
                let Some(render_point_cloud_chunk_instance) =
                    render_point_cloud_chunk_instances.get(render_entity)
                else {
                    warn!(
                        "RenderPointCloudChunkInstance not found for entity {:?}",
                        visible_entity
                    );
                    continue;
                };

                // Updates the visible point cloud entities.
                render_visible_point_cloud_entities.add_visible_chunk(
                    RenderVisiblePointCloudChunkEntity {
                        topology: render_point_cloud_chunk_instance.topology.clone(),
                        entity: *render_entity,
                        main_entity: *visible_entity,
                        root_entity: render_point_cloud_chunk_instance.root_entity,
                    },
                );
            }

            for (render_entity, visible_entity) in &visible_entities_class.removed_entities {
                let Some(render_point_cloud_chunk_instance) =
                    render_point_cloud_chunk_instances.get(render_entity)
                else {
                    warn!(
                        "RenderPointCloudChunkInstance not found for entity {:?}",
                        visible_entity
                    );
                    continue;
                };

                // Updates the visible point cloud entities.
                render_visible_point_cloud_entities.remove_visible_chunk(
                    RenderVisiblePointCloudChunkEntity {
                        topology: render_point_cloud_chunk_instance.topology.clone(),
                        entity: *render_entity,
                        main_entity: *visible_entity,
                        root_entity: render_point_cloud_chunk_instance.root_entity,
                    },
                );
            }

            render_visible_point_cloud_entities.update_visible_chunks();
        },
    );
}

pub fn update_shadow_map_point_cloud_visible_entities(
    render_point_cloud_chunk_instances: Res<RenderPointCloudChunkInstances>,
    shadow_map_visible_entities_query: Query<&RenderShadowMapVisibleEntities>,
    mut shadow_map_visible_entities: Query<&mut RenderShadowMapVisiblePointCloudEntities>,
    view_light_entities: Query<(&LightEntity, &ExtractedView)>,
) {
    for (light_entity, extracted_view_light) in view_light_entities {
        let LightEntity::Directional {
            light_entity: directional_light_entity,
            cascade_index: _,
        } = light_entity
        else {
            continue;
        };

        let Ok(mut shadow_map_visible_entities) =
            shadow_map_visible_entities.get_mut(*directional_light_entity)
        else {
            warn!(
                "RenderShadowMapVisiblePointCloudEntities not found for light entity {:?}",
                directional_light_entity
            );
            continue;
        };

        let visible_entities = get_shadow_map_visible_entities(
            &shadow_map_visible_entities_query,
            light_entity,
            extracted_view_light,
        );

        let render_visible_point_cloud_entities = shadow_map_visible_entities
            .subviews
            .entry(extracted_view_light.retained_view_entity)
            .or_default();

        let Some(visible_entities_class) = visible_entities.get::<PointCloudChunk3d>() else {
            return;
        };

        for (render_entity, visible_entity) in &visible_entities_class.added_entities {
            let Some(render_point_cloud_chunk_instance) =
                render_point_cloud_chunk_instances.get(render_entity)
            else {
                warn!(
                    "RenderPointCloudChunkInstance not found for entity {:?}",
                    visible_entity
                );
                continue;
            };

            // Updates the visible point cloud entities.
            render_visible_point_cloud_entities.add_visible_chunk(
                RenderVisiblePointCloudChunkEntity {
                    topology: render_point_cloud_chunk_instance.topology.clone(),
                    entity: *render_entity,
                    main_entity: *visible_entity,
                    root_entity: render_point_cloud_chunk_instance.root_entity,
                },
            );
        }

        for (render_entity, visible_entity) in &visible_entities_class.removed_entities {
            let Some(render_point_cloud_chunk_instance) =
                render_point_cloud_chunk_instances.get(render_entity)
            else {
                warn!(
                    "RenderPointCloudChunkInstance not found for entity {:?}",
                    visible_entity
                );
                continue;
            };

            // Updates the visible point cloud entities.
            render_visible_point_cloud_entities.remove_visible_chunk(
                RenderVisiblePointCloudChunkEntity {
                    topology: render_point_cloud_chunk_instance.topology.clone(),
                    entity: *render_entity,
                    main_entity: *visible_entity,
                    root_entity: render_point_cloud_chunk_instance.root_entity,
                },
            );
        }

        render_visible_point_cloud_entities.update_visible_chunks();
    }
}

/// Returns the [`RenderShadowMapVisibleEntities`] table corresponding to the
/// given [`LightEntity`].
pub fn get_shadow_map_visible_entities<'w, 's: 'w>(
    shadow_map_visible_entities_query: &'w Query<'w, 's, &'_ RenderShadowMapVisibleEntities>,
    light_entity: &'_ LightEntity,
    extracted_view_light: &'_ ExtractedView,
) -> &'w RenderVisibleEntities {
    match light_entity {
        LightEntity::Directional { light_entity, .. } => {
            let retained_view_entity = extracted_view_light.retained_view_entity;
            &shadow_map_visible_entities_query
                .get(*light_entity)
                .expect("Failed to get directional light visible entities")
                .subviews
                .get(&retained_view_entity)
                .expect("Failed to get directional light visible entities for cascade")
                .1
        }
        LightEntity::Point {
            light_entity,
            face_index,
        } => {
            // We replace the auxiliary entity with `PLACEHOLDER`
            // because all cubemap views for a single point light
            // currently share the same set of visible entities.
            let retained_view_entity = RetainedViewEntity {
                main_entity: extracted_view_light.retained_view_entity.main_entity,
                auxiliary_entity: None,
                subview_index: *face_index as u32,
            };
            &shadow_map_visible_entities_query
                .get(*light_entity)
                .expect("Failed to get point light visible entities")
                .subviews
                .get(&retained_view_entity)
                .expect("Failed to get point light visible entity for face")
                .1
        }
        LightEntity::Spot { light_entity } => {
            // We replace the auxiliary entity with `PLACEHOLDER`
            // because all shadow maps for a single spot light
            // currently share the same set of visible entities.
            let retained_view_entity = RetainedViewEntity {
                main_entity: extracted_view_light.retained_view_entity.main_entity,
                auxiliary_entity: None,
                subview_index: 0,
            };
            &shadow_map_visible_entities_query
                .get(*light_entity)
                .expect("Failed to get spot light visible entities")
                .subviews
                .get(&retained_view_entity)
                .expect("Failed to get spot light visible entity for view")
                .1
        }
    }
}

pub fn prepare_camera_visible_nodes_texture(
    mut commands: Commands,
    render_device: Res<RenderDevice>,
    render_queue: Res<RenderQueue>,
    render_octree_index: Res<RenderOctreeInstancesIndex>,
    opaque_phases: Res<ViewBinnedChunksRenderPhases<Opaque3dChunk>>,
    opaque_deferred_render_phases: Res<ViewBinnedChunksRenderPhases<Opaque3dChunkDeferred>>,
    alpha_mask_deferred_render_phases: Res<ViewBinnedChunksRenderPhases<AlphaMask3dChunkDeferred>>,
    transparent_phases: Res<ViewSortedRenderPhases<Transparent3d>>,
    views_3d: Query<
        (Entity, &ExtractedView, &RenderVisiblePointCloudEntities),
        With<ExtractedCamera>,
    >,
    mut visible_nodes_buffer: Local<Vec<VisibleOctreeNodeUniform>>,
    mut existing_visible_node_textures: Query<&mut VisibleNodesTexture>,
    fallback_visible_nodes_texture: Res<FallbackVisibleNodesTexture>,
) {
    // for each view
    for (entity, extracted_view, visible_nodes) in &views_3d {
        // skip if no phases
        // TODO: add other phases types here ?
        if !opaque_phases.contains_key(&extracted_view.retained_view_entity)
            && !transparent_phases.contains_key(&extracted_view.retained_view_entity)
            && !opaque_deferred_render_phases.contains_key(&extracted_view.retained_view_entity)
            && !alpha_mask_deferred_render_phases.contains_key(&extracted_view.retained_view_entity)
        {
            continue;
        };

        // Fetch or create the `VisibleNodesTexture` component
        let visible_nodes_texture = match existing_visible_node_textures.get_mut(entity) {
            Ok(ref mut existing_visibles_node_texture) => {
                std::mem::take(&mut **existing_visibles_node_texture)
            }
            Err(_) => VisibleNodesTexture::default(),
        };

        prepare_visible_nodes_texture(
            &mut commands,
            visible_nodes_texture,
            &render_device,
            &render_queue,
            &render_octree_index,
            &mut visible_nodes_buffer,
            entity,
            visible_nodes,
            &fallback_visible_nodes_texture,
        );
    }
}

pub fn prepare_cascades_visible_nodes_texture(
    mut commands: Commands,
    render_device: Res<RenderDevice>,
    render_queue: Res<RenderQueue>,
    render_octree_index: Res<RenderOctreeInstancesIndex>,
    shadow_phases: Res<ViewBinnedChunksRenderPhases<ShadowChunk>>,
    views_3d: Query<(Entity, &ExtractedView, &LightEntity)>,
    mut visible_nodes_buffer: Local<Vec<VisibleOctreeNodeUniform>>,
    shadow_map_visible_entities: Query<&RenderShadowMapVisiblePointCloudEntities>,
    mut existing_visible_node_textures: Query<&mut VisibleNodesTexture>,
    fallback_visible_nodes_texture: Res<FallbackVisibleNodesTexture>,
) {
    // for each view
    for (entity, extracted_view, light_entity) in &views_3d {
        // skip if no phases
        if !shadow_phases.contains_key(&extracted_view.retained_view_entity) {
            continue;
        };

        let LightEntity::Directional {
            light_entity,
            cascade_index: _,
        } = light_entity
        else {
            continue;
        };

        let Ok(shadow_map_visible_entities) = shadow_map_visible_entities.get(*light_entity) else {
            continue;
        };

        let Some(visible_nodes) = shadow_map_visible_entities
            .subviews
            .get(&extracted_view.retained_view_entity)
        else {
            // should happen on the first frame for a light
            continue;
        };

        // Fetch or create the `VisibleNodesTexture` component
        let visible_nodes_texture = match existing_visible_node_textures.get_mut(entity) {
            Ok(ref mut existing_visibles_node_texture) => {
                std::mem::take(&mut **existing_visibles_node_texture)
            }
            Err(_) => VisibleNodesTexture::default(),
        };

        prepare_visible_nodes_texture(
            &mut commands,
            visible_nodes_texture,
            &render_device,
            &render_queue,
            &render_octree_index,
            &mut visible_nodes_buffer,
            entity,
            visible_nodes,
            &fallback_visible_nodes_texture,
        );
    }
}

/// Prepare a visible nodes texture for given visible nodes `visible_nodes`
fn prepare_visible_nodes_texture(
    commands: &mut Commands<'_, '_>,
    mut visible_nodes_texture: VisibleNodesTexture,
    render_device: &RenderDevice,
    render_queue: &RenderQueue,
    render_octree_index: &RenderOctreeInstancesIndex,
    visible_nodes_buffer: &mut Vec<VisibleOctreeNodeUniform>,
    entity: Entity,
    visible_nodes: &RenderVisiblePointCloudEntities,
    fallback_visible_nodes_texture: &FallbackVisibleNodesTexture,
) {
    let octrees_count = visible_nodes.entities.len();
    // let octrees_count = view_render_phase.chunk_items.len();

    // if the visible nodes texture is not yet allocated or needs to be resized
    if !visible_nodes_texture
        .texture
        .as_ref()
        .map(|cached_texture| {
            octrees_count == 0 && cached_texture.texture.width() == 1
                || cached_texture.texture.width() == MAX_NODES as u32
                    && cached_texture.texture.height() == render_octree_index.max_index() + 1
        })
        .unwrap_or(false)
    {
        let texture = if octrees_count == 0 {
            CachedTexture {
                texture: fallback_visible_nodes_texture.texture.clone(),
                default_view: fallback_visible_nodes_texture.texture_view.clone(),
            }
        } else {
            // get the texture for containing visible nodes data

            // The size of the depth texture
            let size = Extent3d {
                width: MAX_NODES as u32,
                height: render_octree_index.max_index() + 1,
                depth_or_array_layers: 1,
            };

            let descriptor = TextureDescriptor {
                label: Some("pcl_visible_nodes_texture"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: Rgba8Uint,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            };

            let texture = render_device.create_texture(&descriptor);
            let default_view = texture.create_view(&TextureViewDescriptor::default());

            CachedTexture {
                texture,
                default_view,
            }
        };

        visible_nodes_texture.texture = Some(texture);
        visible_nodes_texture.has_changed = true;
    }

    if octrees_count == 0 {
        commands.entity(entity).insert(visible_nodes_texture);
        return;
    }

    // at this point, the texture is allocated
    let texture = visible_nodes_texture.texture.as_ref().unwrap();

    let required_buffer_size = (render_octree_index.max_index() as usize + 1) * MAX_NODES;

    // reuse allocations
    if visible_nodes_buffer.len() < required_buffer_size {
        visible_nodes_buffer.resize(required_buffer_size, VisibleOctreeNodeUniform::default());
    }

    let mut node_index =
        vec![HashMap::<NodeId, u32>::default(); render_octree_index.max_index() as usize + 1];

    for (main_entity, sorted_octree_nodes) in &visible_nodes.entities {
        // this index will contain, for each added chunk's node id, its index in the render
        // visible chunks
        let mut render_node_index = HashMap::<NodeId, usize>::new();

        let octree_index = render_octree_index
            .get(&main_entity.id())
            .expect("octree index out of bounds")
            .index() as usize;

        let node_mapping = &mut node_index[octree_index];

        let base_offset = octree_index * MAX_NODES;

        for (i, node_entity) in sorted_octree_nodes.iter().enumerate() {
            if i >= MAX_NODES {
                warn!("Too many nodes in octree, some will be ignored: {}", i);
                break;
            }

            let Some(topology) = node_entity.topology.as_octree() else {
                continue;
            };

            // we store the future index of the node
            render_node_index.insert(topology.node_id, i);

            // if there is a parent, update its children_mask / children array
            if let Some(parent_node_id) = topology.parent_id {
                if let Some(&parent_index) = render_node_index.get(&parent_node_id) {
                    let parent_chunk = &mut visible_nodes_buffer[base_offset + parent_index];

                    parent_chunk.children_mask |= topology.child_index.mask().bits();
                    let current_index = i as u16;
                    if current_index < parent_chunk.first_child_index {
                        parent_chunk.first_child_index = current_index;
                    }
                } else {
                    // TODO: fix this bug to make sure a child node is never visible if its ancestors are not.
                    debug!("A child chunk has no parent in visible nodes texture, this is a known bug to fix.");
                }
            }

            // transform offset in u8
            let offset = ((topology.offset.unwrap_or(0.0) + 10.0) * 10.0).min(255.0) as u8;

            // insert the visible chunk in
            visible_nodes_buffer[base_offset + i] = VisibleOctreeNodeUniform {
                children_mask: 0,
                offset,
                first_child_index: u16::MAX,
            };

            node_mapping.insert(topology.node_id, i as u32);
        }
    }

    #[cfg(feature = "trace")]
    let write_visible_nodes_texture_span = info_span!("write_visible_nodes_texture",).entered();

    render_queue.write_texture(
        texture.texture.as_image_copy(),
        bytemuck::cast_slice(&*visible_nodes_buffer),
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some((MAX_NODES * 4) as u32), // 4 bytes par texel RGBA8Uint
            rows_per_image: Some(render_octree_index.max_index() + 1),
        },
        Extent3d {
            width: MAX_NODES as u32,
            height: render_octree_index.max_index() + 1,
            depth_or_array_layers: 1,
        },
    );

    #[cfg(feature = "trace")]
    drop(write_visible_nodes_texture_span);

    commands.entity(entity).insert(visible_nodes_texture);
}

pub fn mark_visible_nodes_texture_not_changed(views: Query<&mut VisibleNodesTexture>) {
    for mut visible_nodes_texture in views {
        visible_nodes_texture.has_changed = false;
    }
}
