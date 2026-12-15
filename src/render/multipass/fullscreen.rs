use core::marker::PhantomData;
use std::any::TypeId;

use bevy::{
    app::{App, Plugin},
    ecs::{
        component::Component,
        entity::Entity,
        schedule::IntoScheduleConfigs,
        system::{Commands, Query, Res},
    },
    log::{error_once, warn},
    render::{
        render_resource::{
            binding_types::{texture_2d, texture_2d_multisampled, uniform_buffer},
            BindGroup, BindGroupEntry, CachedRenderPipelineId, IntoBinding, PipelineCache,
            ShaderStages,
        },
        renderer::RenderDevice,
        view::Msaa,
        Render, RenderApp, RenderSystems,
    },
};

use crate::{
    render::{
        multipass::{
            mark_view_multipass_textures_not_changed, prepare_fullscreen_material_pipelines,
            prepare_multipass_textures, FullscreenMaterialPassPipeline, ViewMultipassTextures,
        },
        ErasedMaterialPreparedPasses, PointCloudMaterial, PreparedViewSettingsUniform,
        VisibleNodesTexture,
    },
    ViewSettings,
};

pub struct FullscreenPassPlugin<M, const PASS: usize> {
    _phantom: PhantomData<fn() -> M>,
}

impl<M: PointCloudMaterial, const PASS: usize> Default for FullscreenPassPlugin<M, PASS> {
    /// Creates a new [`PrepassPlugin`] with the given debug flags.
    fn default() -> Self {
        FullscreenPassPlugin {
            _phantom: PhantomData,
        }
    }
}

impl<M: PointCloudMaterial, const PASS: usize> Plugin for FullscreenPassPlugin<M, PASS> {
    fn build(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };

        render_app.add_systems(
            Render,
            (
                prepare_fullscreen_material_pipelines::<M, PASS>.in_set(RenderSystems::Prepare),
                prepare_fullscreen_bind_groups::<M, PASS>
                    .in_set(RenderSystems::PrepareBindGroups)
                    .after(prepare_multipass_textures::<M>)
                    .before(mark_view_multipass_textures_not_changed::<M>),
            ),
        );
    }
}

#[derive(Component)]
pub struct FullscreenMaterialPipelineId<M: PointCloudMaterial, const PASS: usize> {
    pub pipeline_id: CachedRenderPipelineId,
    pub _phantom: PhantomData<M>,
}

#[derive(Component)]
pub struct FullscreenMaterialBindGroup<M: PointCloudMaterial, const PASS: usize> {
    pub bind_group: Option<BindGroup>,
    _marker: PhantomData<M>,
}

impl<M: PointCloudMaterial, const PASS: usize> Default for FullscreenMaterialBindGroup<M, PASS> {
    fn default() -> Self {
        Self {
            bind_group: Default::default(),
            _marker: Default::default(),
        }
    }
}

/// Prepare the bind groups for both main textures for all views that have a [`FullscreenMaterial`]
pub fn prepare_fullscreen_bind_groups<M: PointCloudMaterial, const PASS: usize>(
    mut commands: Commands,
    mut view: Query<(
        Entity,
        &ErasedMaterialPreparedPasses,
        &VisibleNodesTexture,
        &ViewMultipassTextures<M>,
        &PreparedViewSettingsUniform<M>,
        &Msaa,
        Option<&mut FullscreenMaterialBindGroup<M, PASS>>,
    )>,
    point_cloud_pipeline: Res<FullscreenMaterialPassPipeline>,
    pipeline_cache: Res<PipelineCache>,
    render_device: Res<RenderDevice>,
) {
    let type_id = TypeId::of::<M>();

    for (
        entity,
        erased_material_prepared_passes,
        visible_nodes_texture,
        view_multipass_textures,
        prepared_view_settings_uniform,
        msaa,
        mut existing_bind_group,
    ) in &mut view
    {
        let Some(prepared_passes) = erased_material_prepared_passes.get(&type_id) else {
            // if there is no prepared pass, it means that it is not used
            continue;
        };
        let Some(pass_properties) = prepared_passes.get(&PASS) else {
            // the pass is not needed anymore, remove the cached if some bind group and skip
            if existing_bind_group.is_some() {
                commands
                    .entity(entity)
                    .remove::<FullscreenMaterialBindGroup<M, PASS>>();
            }

            continue;
        };

        // TODO: cache this layout somewhere ? (eg in a resource or component)
        let mut pointcloud_layout = point_cloud_pipeline.fullscreen_layout.clone();
        pointcloud_layout.entries.push(
            uniform_buffer::<<M::ViewSettings as ViewSettings>::Data>(false)
                .build(3, ShaderStages::VERTEX_FRAGMENT),
        );

        for input in &pass_properties.inputs {
            let entry = match msaa {
                Msaa::Off => texture_2d(input.texture_sample_type)
                    .build(input.binding_slot, input.visibility),
                _ => texture_2d_multisampled(input.texture_sample_type)
                    .build(input.binding_slot, input.visibility),
            };
            pointcloud_layout.entries.push(entry);
        }

        let layout = &pipeline_cache.get_bind_group_layout(&pointcloud_layout);

        let bind_group_exists = match &existing_bind_group {
            Some(existing_bind_group) => existing_bind_group.bind_group.is_some(),
            None => false,
        };

        if visible_nodes_texture.has_changed
            || view_multipass_textures.has_changed
            || !bind_group_exists
        {
            // Fetch or create the `FullscreenMaterialBindGroup` component
            let mut fullscreen_view_bind_group = match existing_bind_group {
                Some(ref mut existing_bind_group) => std::mem::take(&mut **existing_bind_group),
                None => FullscreenMaterialBindGroup::default(),
            };
            // first remove the previous bind group
            fullscreen_view_bind_group.bind_group = None;

            // then create a new if a texture is available
            // Inputs from passes that are not prepared for this view (a material bug): skip the
            // pass instead of panicking.
            let input_entries = pass_properties
                .inputs
                .iter()
                .map(|input| {
                    view_multipass_textures
                        .get(&input.source_pass)
                        .map(|pass_texture| BindGroupEntry {
                            binding: input.binding_slot,
                            resource: pass_texture.texture.default_view.into_binding(),
                        })
                })
                .collect::<Option<Vec<_>>>();
            if input_entries.is_none() {
                error_once!(
                    "Pass {} reads a pass that is not prepared for this view; skipping it",
                    pass_properties.label
                );
            }

            if let (Some(texture), Some(input_entries)) =
                (visible_nodes_texture.texture.as_ref(), input_entries)
            {
                let mut bind_group_entries = Vec::with_capacity(2 + input_entries.len());

                bind_group_entries.push(BindGroupEntry {
                    // keep the same binding index as in geometry passes
                    binding: 2,
                    resource: texture.default_view.into_binding(),
                });

                bind_group_entries.push(BindGroupEntry {
                    binding: 3,
                    resource: (&prepared_view_settings_uniform.view_settings_uniform_buffer)
                        .into_binding(),
                });

                bind_group_entries.extend(input_entries);

                let bind_group = render_device.create_bind_group(
                    "view_fullscreen_point_cloud_pass",
                    layout,
                    &bind_group_entries,
                );

                fullscreen_view_bind_group.bind_group = Some(bind_group);
            } else {
                warn!("Not computing fullscreen bindgroup for pass {}", PASS);
            }

            let mut entity_commands = commands.entity(entity);
            entity_commands.insert(fullscreen_view_bind_group);
        }
    }
}
