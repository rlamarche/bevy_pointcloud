use bevy::{
    ecs::{
        entity::Entity,
        query::ROQueryItem,
        system::{
            lifetimeless::{Read, SRes},
            SystemParamItem,
        },
    },
    log::warn,
    render::{
        batching::gpu_preprocessing::{IndirectParametersIndexed, IndirectParametersNonIndexed},
        mesh::{allocator::MeshAllocator, RenderMesh, RenderMeshBufferInfo},
        render_asset::RenderAssets,
        render_phase::{
            CachedRenderPipelinePhaseItem, PhaseItem, PhaseItemExtraIndex, RenderCommand,
            RenderCommandResult, TrackedRenderPass,
        },
        render_resource::PipelineCache,
        renderer::RenderDevice,
    },
};

use crate::render::{
    point_cloud::point_cloud_bind_group_offsets,
    render_phase::batching::PhaseIndirectParametersBuffers, RenderPointCloudChunkInstances,
    RenderPointCloudInstances, RenderPointCloudMaterialInstances, ViewPointCloudBindGroups,
};

/// A [`RenderCommand`] that sets the pipeline for the [`CachedRenderPipelinePhaseItem`].
pub struct MySetItemPipeline;

impl<P: CachedRenderPipelinePhaseItem> RenderCommand<P> for MySetItemPipeline {
    type Param = SRes<PipelineCache>;
    type ViewQuery = ();
    type ItemQuery = ();
    #[inline]
    fn render<'w>(
        item: &P,
        _view: (),
        _entity: Option<()>,
        pipeline_cache: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        if let Some(pipeline) = pipeline_cache
            .into_inner()
            .get_render_pipeline(item.cached_pipeline())
        {
            pass.set_render_pipeline(pipeline);
            RenderCommandResult::Success
        } else {
            RenderCommandResult::Skip
        }
    }
}

pub struct SetPointCloudBindGroup<const I: usize>;
impl<P: PhaseItem, const I: usize> RenderCommand<P> for SetPointCloudBindGroup<I> {
    type Param = (
        SRes<RenderPointCloudChunkInstances>,
        SRes<RenderPointCloudMaterialInstances>,
        SRes<RenderDevice>,
    );
    type ViewQuery = (Entity, Read<ViewPointCloudBindGroups>);
    type ItemQuery = ();

    fn render<'w>(
        item: &P,
        (view_entity, view_point_cloud_bind_groups): ROQueryItem<'w, '_, Self::ViewQuery>,
        _: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        (render_point_cloud_chunk_instances, material_instances, render_device): SystemParamItem<
            'w,
            '_,
            Self::Param,
        >,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let Some(chunk_instance) = render_point_cloud_chunk_instances.get(&item.entity()) else {
            warn!("render_point_cloud_chunk_instance missing 2");
            return RenderCommandResult::Skip;
        };

        let Some(material_instance) = material_instances
            .instances
            .get(&chunk_instance.root_entity)
        else {
            warn!("missing material instance 1");
            return RenderCommandResult::Skip;
        };

        let Some(material_bind_groups) = view_point_cloud_bind_groups
            .bind_groups
            .get(&material_instance.asset_id.type_id())
        else {
            warn!(
                "view point cloud bind groups missing for point cloud {:?} and view {:?} and material type id {:?}",
                chunk_instance.root_entity, view_entity, material_instance.asset_id.type_id()
            );
            return RenderCommandResult::Skip;
        };

        let Some(bind_group) = material_bind_groups.get(&chunk_instance.root_entity) else {
            warn!(
                "view point cloud bind group missing for point cloud {:?} and view {:?} and material type id {:?}",
                chunk_instance.root_entity, view_entity, material_instance.asset_id.type_id()
            );
            return RenderCommandResult::Skip;
        };

        pass.set_bind_group(
            I,
            bind_group,
            point_cloud_bind_group_offsets(&render_device),
        );
        RenderCommandResult::Success
    }
}

pub struct DrawPointCloudInstanced;

impl<P: PhaseItem> RenderCommand<P> for DrawPointCloudInstanced {
    type Param = (
        SRes<RenderPointCloudInstances>,
        SRes<RenderPointCloudChunkInstances>,
        SRes<RenderAssets<RenderMesh>>,
        SRes<MeshAllocator>,
    );
    type ViewQuery = ();
    type ItemQuery = ();

    fn render<'w>(
        item: &P,
        _view: (),
        _item_query: Option<()>,
        (
            render_point_cloud_instances,
            render_point_cloud_chunk_instances,
            meshes,
            mesh_allocator,
        ): SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let mesh_allocator = mesh_allocator.into_inner();

        let Some(chunk_instance) = render_point_cloud_chunk_instances.get(&item.entity()) else {
            return RenderCommandResult::Skip;
        };

        let Some(pointcloud_instance) =
            render_point_cloud_instances.get(&chunk_instance.root_entity)
        else {
            return RenderCommandResult::Skip;
        };

        let splat_mesh_id = pointcloud_instance.splat;

        let Some(splat_mesh) = meshes.get(splat_mesh_id) else {
            return RenderCommandResult::Failure("splat mesh missing");
        };

        let Some(quad_vertex_buffer_slice) = mesh_allocator.mesh_vertex_slice(&splat_mesh_id)
        else {
            return RenderCommandResult::Failure("unable to get quad vertex slice");
        };

        let Some(vertex_buffer_slice) =
            mesh_allocator.mesh_vertex_slice(&chunk_instance.mesh_asset_id)
        else {
            warn!("vertex buffer slice not found");
            return RenderCommandResult::Skip;
        };

        pass.set_vertex_buffer(0, quad_vertex_buffer_slice.buffer.slice(..));
        pass.set_vertex_buffer(1, vertex_buffer_slice.buffer.slice(..));

        match &splat_mesh.buffer_info {
            RenderMeshBufferInfo::Indexed {
                count,
                index_format,
            } => {
                let Some(index_buffer_slice) = mesh_allocator.mesh_index_slice(&splat_mesh_id)
                else {
                    warn!("index_buffer_slice slice not found for shape");
                    return RenderCommandResult::Skip;
                };

                pass.set_index_buffer(index_buffer_slice.buffer.slice(..), *index_format);

                pass.draw_indexed(
                    index_buffer_slice.range.start..(index_buffer_slice.range.start + count),
                    quad_vertex_buffer_slice.range.start as i32,
                    vertex_buffer_slice.range,
                );
            }
            RenderMeshBufferInfo::NonIndexed => {
                pass.draw(quad_vertex_buffer_slice.range, vertex_buffer_slice.range);
            }
        }

        RenderCommandResult::Success
    }
}

pub struct DrawPointCloudBatched;

impl<P: PhaseItem> RenderCommand<P> for DrawPointCloudBatched {
    type Param = (
        SRes<RenderPointCloudInstances>,
        SRes<RenderPointCloudChunkInstances>,
        SRes<RenderAssets<RenderMesh>>,
        SRes<MeshAllocator>,
        SRes<PhaseIndirectParametersBuffers<P>>,
    );
    type ViewQuery = ();
    type ItemQuery = ();

    fn render<'w>(
        item: &P,
        _view: (),
        _item_query: Option<()>,
        (
            render_point_cloud_instances,
            render_point_cloud_chunk_instances,
            meshes,
            mesh_allocator,
            indirect_parameters_buffer,
        ): SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let mesh_allocator = mesh_allocator.into_inner();
        let indirect_parameters_buffer = indirect_parameters_buffer.into_inner();

        let Some(chunk_instance) = render_point_cloud_chunk_instances.get(&item.entity()) else {
            return RenderCommandResult::Skip;
        };

        let Some(pointcloud_instance) =
            render_point_cloud_instances.get(&chunk_instance.root_entity)
        else {
            return RenderCommandResult::Skip;
        };

        let splat_mesh_id = pointcloud_instance.splat;

        let Some(splat_mesh) = meshes.get(splat_mesh_id) else {
            return RenderCommandResult::Failure("splat mesh missing");
        };

        let Some(quad_vertex_buffer_slice) = mesh_allocator.mesh_vertex_slice(&splat_mesh_id)
        else {
            return RenderCommandResult::Failure("unable to get quad vertex slice");
        };

        let Some(vertex_buffer_slice) =
            mesh_allocator.mesh_vertex_slice(&chunk_instance.mesh_asset_id)
        else {
            warn!("vertex buffer slice not found");
            return RenderCommandResult::Skip;
        };

        pass.set_vertex_buffer(0, quad_vertex_buffer_slice.buffer.slice(..));
        pass.set_vertex_buffer(1, vertex_buffer_slice.buffer.slice(..));

        match &splat_mesh.buffer_info {
            RenderMeshBufferInfo::Indexed {
                count,
                index_format,
            } => {
                let Some(index_buffer_slice) = mesh_allocator.mesh_index_slice(&splat_mesh_id)
                else {
                    warn!("index_buffer_slice slice not found for shape");
                    return RenderCommandResult::Skip;
                };

                pass.set_index_buffer(index_buffer_slice.buffer.slice(..), *index_format);

                match item.extra_index() {
                    PhaseItemExtraIndex::None | PhaseItemExtraIndex::DynamicOffset(_) => {
                        pass.draw_indexed(
                            index_buffer_slice.range.start
                                ..(index_buffer_slice.range.start + count),
                            quad_vertex_buffer_slice.range.start as i32,
                            vertex_buffer_slice.range,
                        );
                    }
                    PhaseItemExtraIndex::IndirectParametersIndex {
                        range: indirect_parameters_range,
                        batch_set_index: _,
                    } => {
                        let Some(indirect_parameters_buffer) =
                            indirect_parameters_buffer.buffers.indexed.data_buffer()
                        else {
                            warn!(
                                "Not rendering mesh because indexed indirect parameters buffer \
                                 wasn't present",
                            );
                            return RenderCommandResult::Skip;
                        };

                        // Calculate the location of the indirect parameters
                        // within the buffer.
                        let indirect_parameters_offset = indirect_parameters_range.start as u64
                            * size_of::<IndirectParametersIndexed>() as u64;
                        let indirect_parameters_count =
                            indirect_parameters_range.end - indirect_parameters_range.start;

                        pass.multi_draw_indexed_indirect(
                            indirect_parameters_buffer,
                            indirect_parameters_offset,
                            indirect_parameters_count,
                        );
                    }
                }
            }
            RenderMeshBufferInfo::NonIndexed => {
                match item.extra_index() {
                    PhaseItemExtraIndex::None | PhaseItemExtraIndex::DynamicOffset(_) => {
                        pass.draw(quad_vertex_buffer_slice.range, vertex_buffer_slice.range);
                    }
                    PhaseItemExtraIndex::IndirectParametersIndex {
                        range: indirect_parameters_range,
                        batch_set_index: _,
                    } => {
                        let Some(indirect_parameters_buffer) =
                            indirect_parameters_buffer.buffers.non_indexed.data_buffer()
                        else {
                            warn!(
                                "Not rendering mesh because indexed indirect parameters buffer \
                                 wasn't present",
                            );
                            return RenderCommandResult::Skip;
                        };

                        // Calculate the location of the indirect parameters
                        // within the buffer.
                        let indirect_parameters_offset = indirect_parameters_range.start as u64
                            * size_of::<IndirectParametersNonIndexed>() as u64;
                        let indirect_parameters_count =
                            indirect_parameters_range.end - indirect_parameters_range.start;

                        pass.multi_draw_indirect(
                            indirect_parameters_buffer,
                            indirect_parameters_offset,
                            indirect_parameters_count,
                        );
                    }
                }
            }
        }

        RenderCommandResult::Success
    }
}
