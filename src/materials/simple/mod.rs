use bevy::{
    app::Plugin,
    asset::{embedded_asset, Asset, Handle},
    color::{Color, ColorToComponents, LinearRgba},
    image::Image,
    material::AlphaMode,
    math::{Affine2, Vec3, Vec4},
    pbr::MeshPipelineKey,
    reflect::{std_traits::ReflectDefault, Reflect},
    render::{
        render_asset::RenderAssets,
        render_resource::{
            AsBindGroup, AsBindGroupShaderType, BlendComponent, BlendFactor, BlendOperation,
            BlendState, Face, ShaderStages, ShaderType, TextureFormat,
        },
        texture::GpuImage,
    },
    shader::{load_shader_library, ShaderDefVal, ShaderRef},
};
use bitflags::bitflags;

use crate::{
    render::{
        shader_ref, PassDescriptor, PassInput, PassKind, PassOutput, PassParams,
        PointCloudMaterial, PointCloudMaterialPipeline, PointCloudMaterialPipelineKey,
        PointCloudMaterialPlugin, TransientTarget,
    },
    ColorStop, ColorStopUniform, PointCloudViewSettings, PointCloudViewSettingsKey, RenderMode,
    StandardPasses, ViewSettings,
};

pub struct SimplePointCloudMaterialPlugin;

impl Plugin for SimplePointCloudMaterialPlugin {
    fn build(&self, app: &mut bevy::app::App) {
        load_shader_library!(app, "simple_bindings.wesl");
        load_shader_library!(app, "simple_functions.wesl");
        load_shader_library!(app, "simple_types.wesl");
        embedded_asset!(app, "simple.wesl");
        embedded_asset!(app, "simple_prepass.wesl");
        embedded_asset!(app, "normalize.wesl");

        app.add_plugins(PointCloudMaterialPlugin::<SimplePointCloudMaterial>::default());
    }
}

/// A material with "standard" properties used in PBR lighting.
/// Standard property values with pictures here:
/// <https://google.github.io/filament/notes/material_properties.html>.
///
/// May be created directly from a [`Color`] or an [`Image`].
///
/// The `StandardMaterial` can be extended with more data and custom
/// shaders using [`ExtendedMaterial`]. Examples of how to do this can
/// be found in the Bevy examples.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(SimplePointCloudMaterialKey)]
#[data(0, SimplePointCloudMaterialUniform, binding_array(0))]
// #[bindless(index_table(range(0..31)))]
#[reflect(Default, Debug, Clone)]
pub struct SimplePointCloudMaterial {
    /// The color of the surface of the material before lighting.
    ///
    /// Doubles as diffuse albedo for non-metallic, specular for metallic and a mix for everything
    /// in between. If used together with a `base_color_texture`, this is factored into the final
    /// base color as `base_color * base_color_texture_value`.
    ///
    /// Defaults to [`Color::WHITE`].
    pub base_color: Color,

    pub render_mode: RenderMode,

    pub weighted_splats: bool,

    /// A vec of color stops. Up to 8 color stops are currently supported.
    /// Empty by default.
    pub color_stops: Vec<ColorStop>,

    /// The end color, must be filled for the gradient to work.
    /// Defaults to `None`.
    pub end_color: Option<Color>,

    /// The gradient direction, must be filled for the gradient to work.
    /// Defaults to `None`.
    pub gradient_direction: Option<Vec3>,

    /// The gradient start bound (projected from world position), must be filled for the gradient
    /// to work.
    pub gradient_start: Option<f32>,

    /// The gradient end bound (projected from world position), must be filled for the gradient to
    /// work.
    pub gradient_end: Option<f32>,

    /// Whether to cull the "front", "back" or neither side of a point.
    /// If set to `None`, the two sides of the point are visible.
    ///
    /// Defaults to `None`.
    /// Note: you need normals for this culling to work properly.
    /// Without normals, the point will always be visible.
    #[reflect(ignore, clone)]
    pub cull_mode: Option<Face>,

    /// How to apply the alpha channel of the `base_color_texture`.
    ///
    /// See [`AlphaMode`] for details. Defaults to [`AlphaMode::Opaque`].
    pub alpha_mode: AlphaMode,

    /// The texture component of the material's color before lighting.
    /// The actual pre-lighting color is `base_color * this_texture`.
    ///
    /// See [`base_color`] for details.
    ///
    /// You should set `base_color` to [`Color::WHITE`] (the default)
    /// if you want the texture to show as-is.
    ///
    /// Setting `base_color` to something else than white will tint
    /// the texture. For example, setting `base_color` to pure red will
    /// tint the texture red.
    ///
    /// [`base_color`]: StandardMaterial::base_color
    #[texture(1)]
    #[sampler(2)]
    #[dependency]
    pub base_color_texture: Option<Handle<Image>>,

    /// The transform applied to the UVs corresponding to `ATTRIBUTE_UV_0` on the mesh before
    /// sampling. Default is identity.
    pub uv_transform: Affine2,
}

impl Default for SimplePointCloudMaterial {
    fn default() -> Self {
        SimplePointCloudMaterial {
            // White because it gets multiplied with texture values if someone uses
            // a texture.
            base_color: Color::WHITE,
            render_mode: RenderMode::Normal,
            weighted_splats: false,
            color_stops: Vec::new(),
            gradient_direction: None,
            gradient_start: None,
            gradient_end: None,
            end_color: None,
            cull_mode: None,
            alpha_mode: AlphaMode::Opaque,
            base_color_texture: None,
            uv_transform: Affine2::IDENTITY,
        }
    }
}

impl From<Color> for SimplePointCloudMaterial {
    fn from(color: Color) -> Self {
        SimplePointCloudMaterial {
            base_color: color,
            ..Default::default()
        }
    }
}

impl PointCloudMaterial for SimplePointCloudMaterial {
    type PassId = StandardPasses;
    type ViewSettings = PointCloudViewSettings;

    fn fragment_shader() -> ShaderRef {
        shader_ref(bevy::asset::embedded_path!("simple.wesl"))
    }

    fn prepass_fragment_shader() -> ShaderRef {
        shader_ref(bevy::asset::embedded_path!("simple_prepass.wesl"))
    }

    fn enable_prepass() -> bool {
        true
    }

    fn enable_shadows() -> bool {
        true
    }

    /// Returns this material's [`AlphaMode`]. Defaults to [`AlphaMode::Opaque`].
    #[inline]
    fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode
    }

    fn pass_descriptor(pass: &Self::PassId) -> PassDescriptor<Self::PassId> {
        match pass {
            StandardPasses::Depth => PassDescriptor {
                id: StandardPasses::Depth,
                kind: PassKind::Geometry,
                label: "depth",
            },
            StandardPasses::Attribute => PassDescriptor {
                id: StandardPasses::Attribute,
                kind: PassKind::Geometry,
                label: "attribute",
            },
            StandardPasses::EDLNormalize => PassDescriptor {
                id: StandardPasses::EDLNormalize,
                kind: PassKind::Fullscreen,
                label: "edl_normalize",
            },
            StandardPasses::XRay => PassDescriptor {
                id: StandardPasses::XRay,
                kind: PassKind::Geometry,
                label: "xray",
            },
            StandardPasses::XRayNormalize => PassDescriptor {
                id: StandardPasses::XRayNormalize,
                kind: PassKind::Fullscreen,
                label: "xray_normalize",
            },
        }
    }

    fn prepare_pass(
        pass: &Self::PassId,
        settings_key: &<Self::ViewSettings as ViewSettings>::Key,
    ) -> Option<PassParams> {
        if matches!(pass, StandardPasses::XRay | StandardPasses::XRayNormalize)
            && !settings_key.contains(PointCloudViewSettingsKey::RENDER_MODE_XRAY)
        {
            return None;
        }
        if matches!(
            pass,
            StandardPasses::Depth | StandardPasses::Attribute | StandardPasses::EDLNormalize
        ) && !settings_key.contains(PointCloudViewSettingsKey::RENDER_MODE_MULTIPASS)
        {
            return None;
        }

        match pass {
            StandardPasses::Depth => Some(PassParams {
                vertex_shader: ShaderRef::Default,
                fragment_shader: ShaderRef::Default,
                inputs: vec![],
                output: PassOutput::TransientTarget(TransientTarget {
                    format: if settings_key.edl_enabled() {
                        TextureFormat::Rg16Float
                    } else {
                        TextureFormat::R16Float
                    },
                }),
                blend: None,
                depth_write_enabled: Some(true),
            }),
            StandardPasses::XRay | StandardPasses::Attribute => {
                Some(PassParams {
                    vertex_shader: ShaderRef::Default,
                    fragment_shader: ShaderRef::Default,
                    inputs: vec![],
                    output: PassOutput::TransientTarget(TransientTarget {
                        format: TextureFormat::Rgba32Float,
                    }),
                    blend: Some(BlendState {
                        color: BlendComponent {
                            // To match Potree blending
                            src_factor: BlendFactor::SrcAlpha,
                            dst_factor: BlendFactor::One,
                            operation: BlendOperation::Add,
                        },
                        alpha: BlendComponent {
                            // To match Potree blending
                            src_factor: BlendFactor::One,
                            dst_factor: BlendFactor::One,
                            operation: BlendOperation::Add,
                        },
                    }),
                    depth_write_enabled: Some(false),
                })
            }
            StandardPasses::XRayNormalize | StandardPasses::EDLNormalize => Some(PassParams {
                vertex_shader: ShaderRef::Default,
                fragment_shader: shader_ref(bevy::asset::embedded_path!("normalize.wesl")),
                inputs: vec![
                    PassInput {
                        source_pass: StandardPasses::Depth.into(),
                        binding_slot: 10,
                        texture_sample_type:
                            bevy::render::render_resource::TextureSampleType::Float {
                                filterable: false,
                            },
                        visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                    },
                    {
                        if matches!(pass, StandardPasses::XRayNormalize) {
                            PassInput {
                                source_pass: StandardPasses::XRay.into(),
                                binding_slot: 11,
                                texture_sample_type:
                                    bevy::render::render_resource::TextureSampleType::Float {
                                        filterable: false,
                                    },
                                visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                            }
                        } else {
                            PassInput {
                                source_pass: StandardPasses::Attribute.into(),
                                binding_slot: 11,
                                texture_sample_type:
                                    bevy::render::render_resource::TextureSampleType::Float {
                                        filterable: false,
                                    },
                                visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                            }
                        }
                    },
                ],
                output: PassOutput::MainColorTarget,
                blend: {
                    if matches!(pass, StandardPasses::XRayNormalize) {
                        Some(BlendState {
                            color: BlendComponent {
                                src_factor: BlendFactor::SrcAlpha,
                                dst_factor: BlendFactor::OneMinusSrcAlpha,
                                operation: BlendOperation::Add,
                            },
                            alpha: BlendComponent {
                                src_factor: BlendFactor::Zero,
                                dst_factor: BlendFactor::One,
                                operation: BlendOperation::Add,
                            },
                        })
                    } else {
                        None
                    }
                },
                depth_write_enabled: Some(false),
            }),
        }
    }

    fn fullscreen_specialize(
        _pipeline: &crate::render::multipass::FullscreenMaterialPassPipeline,
        descriptor: &mut bevy::material::descriptor::RenderPipelineDescriptor,
        _pass: Self::PassId,
        settings_key: <Self::ViewSettings as ViewSettings>::Key,
    ) -> bevy::ecs::error::Result<(), bevy::material::specialize::SpecializedMeshPipelineError>
    {
        // Collect all shader defs for both vertex and fragment stages
        let mut shader_defs = Vec::new();

        // Evaluate single boolean flags
        #[expect(clippy::single_element_loop, reason = "todo")]
        for (flags, shader_def) in [(PointCloudViewSettingsKey::EDL_ENABLED, "RENDER_MODE_EDL")] {
            if settings_key.intersects(flags) {
                shader_defs.push(shader_def.into());
            }
        }

        // Forward shader defs to the vertex stage
        descriptor.vertex.shader_defs.extend(shader_defs.clone());

        // Forward shader defs to the fragment stage if it exists
        if let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.shader_defs.extend(shader_defs);
        }

        Ok(())
    }

    fn specialize(
        _pipeline: &PointCloudMaterialPipeline,
        descriptor: &mut bevy::material::descriptor::RenderPipelineDescriptor,
        _splat_layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _instance_layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        key: PointCloudMaterialPipelineKey<Self>,
    ) -> bevy::ecs::error::Result<bool, bevy::material::specialize::SpecializedMeshPipelineError>
    {
        // Extract the custom material key from the bind group data
        let material_key = key.bind_group_data;

        // TODO: use this key to define a shaderdef with number of clipping planes
        let settings_key = key.view_settings_key;

        let render_mode = material_key.render_mode();
        let weighted_splats_enabled = material_key.weighted_splats_enabled();
        let edl_enabled = settings_key.edl_enabled();

        let is_prepass = descriptor
            .vertex
            .shader_defs
            .iter()
            .any(|d| matches!(d, ShaderDefVal::Bool(name, true) if name == "PREPASS_PIPELINE"));

        let should_render = match key.pass {
            None => {
                is_prepass
                    || !matches!(render_mode, RenderMode::XRay)
                        && !weighted_splats_enabled
                        && !edl_enabled
            }
            Some(StandardPasses::Depth) | Some(StandardPasses::Attribute) => {
                matches!(render_mode, RenderMode::Normal)
                    && (weighted_splats_enabled || edl_enabled)
            }
            Some(StandardPasses::XRay) => {
                matches!(render_mode, RenderMode::XRay)
            }
            _ => panic!("Invalid pass in simple material specialization."),
        };

        // Collect all shader defs for both vertex and fragment stages
        let mut shader_defs = Vec::new();

        // Evaluate single boolean flags
        for (flags, shader_def) in [
            (PointCloudViewSettingsKey::EDL_ENABLED, "RENDER_MODE_EDL"),
            (
                PointCloudViewSettingsKey::EDL_ENABLED,
                "POINTCLOUD_NEEDS_LOG_DEPTH",
            ),
            (
                PointCloudViewSettingsKey::CLIPPING_PLANES,
                "CLIPPING_PLANES",
            ),
            (
                PointCloudViewSettingsKey::CLIPPING_PLANES,
                "POINTCLOUD_NEEDS_WORLD_POSITION",
            ),
            (
                PointCloudViewSettingsKey::CLIPPING_SPHERES,
                "CLIPPING_SPHERES",
            ),
        ] {
            if settings_key.intersects(flags) {
                shader_defs.push(shader_def.into());
            }
        }

        // Evaluate multi-bit point size mode using the mask
        match material_key.render_mode() {
            RenderMode::Normal => {
                shader_defs.push("RENDER_MODE_NORMAL".into());
            }
            RenderMode::XRay => {
                shader_defs.push("RENDER_MODE_XRAY".into());
            }
        }

        // Evaluate single boolean flags
        for (flags, shader_def) in [
            (
                SimplePointCloudMaterialKey::BASE_COLOR_TEXTURE,
                "POINTCLOUD_NEEDS_UVS",
            ),
            (
                SimplePointCloudMaterialKey::WEIGHTED_SPLATS_ENABLED,
                "WEIGHTED_SPLATS_ENABLED",
            ),
            (
                SimplePointCloudMaterialKey::GRADIENT,
                "SIMPLE_MATERIAL_GRADIENT",
            ),
            (
                SimplePointCloudMaterialKey::GRADIENT,
                "POINTCLOUD_NEEDS_WORLD_POSITION",
            ),
            (
                SimplePointCloudMaterialKey::COLOR_STOP_1,
                "SIMPLE_MATERIAL_COLOR_STOP_1",
            ),
            (
                SimplePointCloudMaterialKey::COLOR_STOP_2,
                "SIMPLE_MATERIAL_COLOR_STOP_2",
            ),
            (
                SimplePointCloudMaterialKey::COLOR_STOP_3,
                "SIMPLE_MATERIAL_COLOR_STOP_3",
            ),
            (
                SimplePointCloudMaterialKey::COLOR_STOP_4,
                "SIMPLE_MATERIAL_COLOR_STOP_4",
            ),
            (
                SimplePointCloudMaterialKey::COLOR_STOP_5,
                "SIMPLE_MATERIAL_COLOR_STOP_5",
            ),
            (
                SimplePointCloudMaterialKey::COLOR_STOP_6,
                "SIMPLE_MATERIAL_COLOR_STOP_6",
            ),
            (
                SimplePointCloudMaterialKey::COLOR_STOP_7,
                "SIMPLE_MATERIAL_COLOR_STOP_7",
            ),
            (
                SimplePointCloudMaterialKey::COLOR_STOP_8,
                "SIMPLE_MATERIAL_COLOR_STOP_8",
            ),
            (
                SimplePointCloudMaterialKey::UV_TRANSFORM,
                "SIMPLE_MATERIAL_HAS_UV_TRANSFORM",
            ),
        ] {
            if material_key.intersects(flags) {
                shader_defs.push(shader_def.into());
            }
        }

        // Forward shader defs to the vertex stage
        descriptor.vertex.shader_defs.extend(shader_defs.clone());

        // Forward shader defs to the fragment stage if it exists
        if let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.shader_defs.extend(shader_defs);
        }

        // Generally, we want to cull front faces if `CULL_FRONT` is present and
        // backfaces if `CULL_BACK` is present. However, if the view has
        // `INVERT_CULLING` on (usually used for mirrors and the like), we do
        // the opposite.
        descriptor.primitive.cull_mode = match (
            material_key.contains(SimplePointCloudMaterialKey::CULL_FRONT),
            material_key.contains(SimplePointCloudMaterialKey::CULL_BACK),
            key.mesh_key.contains(MeshPipelineKey::INVERT_CULLING),
        ) {
            (true, false, false) | (false, true, true) => Some(Face::Front),
            (false, true, false) | (true, false, true) => Some(Face::Back),
            _ => None,
        };

        // if `!should_render`, the prepass will still render, having all correct shaderdefs.
        Ok(should_render)
    }
}

// NOTE: These must match the bit flags in bevy_pbr/src/render/pbr_types.wesl!
bitflags::bitflags! {
    /// Bitflags info about the material a shader is currently rendering.
    /// This is accessible in the shader in the [`SimplePointCloudMaterialUniform`]
    #[repr(transparent)]
    pub struct SimplePointCloudMaterialFlags: u32 {
        const BASE_COLOR_TEXTURE         = 1 << 0;

        const ALPHA_MODE_RESERVED_BITS   = Self::ALPHA_MODE_MASK_BITS << Self::ALPHA_MODE_SHIFT_BITS; // ← Bitmask reserving bits for the `AlphaMode`
        const ALPHA_MODE_OPAQUE          = 0 << Self::ALPHA_MODE_SHIFT_BITS;                          // ← Values are just sequential values bitshifted into
        const ALPHA_MODE_MASK            = 1 << Self::ALPHA_MODE_SHIFT_BITS;                          //   the bitmask, and can range from 0 to 7.
        const ALPHA_MODE_BLEND           = 2 << Self::ALPHA_MODE_SHIFT_BITS;                          //
        const ALPHA_MODE_PREMULTIPLIED   = 3 << Self::ALPHA_MODE_SHIFT_BITS;                          //
        const ALPHA_MODE_ADD             = 4 << Self::ALPHA_MODE_SHIFT_BITS;                          //   Right now only values 0–5 are used, which still gives
        const ALPHA_MODE_MULTIPLY        = 5 << Self::ALPHA_MODE_SHIFT_BITS;                          // ← us "room" for two more modes without adding more bits
        const ALPHA_MODE_ALPHA_TO_COVERAGE = 6 << Self::ALPHA_MODE_SHIFT_BITS;

        const NONE                       = 0;
        const UNINITIALIZED              = 0xFFFF;
    }
}

impl SimplePointCloudMaterialFlags {
    const ALPHA_MODE_MASK_BITS: u32 = 0b111;
    const ALPHA_MODE_SHIFT_BITS: u32 = 32 - Self::ALPHA_MODE_MASK_BITS.count_ones();
}

/// The GPU representation of the uniform data of a [`StandardMaterial`].
#[derive(Clone, Default, ShaderType)]
pub struct SimplePointCloudMaterialUniform {
    /// Doubles as diffuse albedo for non-metallic, specular for metallic and a mix for everything
    /// in between.
    pub base_color: Vec4,

    pub end_color: Vec4,

    pub gradient_direction: Vec4,

    // Affine2 packed into 2x Vec4 (Col 0-1 in A, Translation in B)
    // Used in shader only when SIMPLE_MATERIAL_HAS_UV_TRANSFORM shader def is set
    pub uv_transform_a: Vec4,
    pub uv_transform_b: Vec4,

    pub color_stops: [ColorStopUniform; 8],

    pub gradient_start: f32,

    pub gradient_end: f32,

    /// The [`SimplePointCloudMaterialFlags`] accessible in the `wgsl` shader.
    pub flags: u32,
}

impl AsBindGroupShaderType<SimplePointCloudMaterialUniform> for SimplePointCloudMaterial {
    fn as_bind_group_shader_type(
        &self,
        _images: &RenderAssets<GpuImage>,
    ) -> SimplePointCloudMaterialUniform {
        let mut flags = SimplePointCloudMaterialFlags::NONE;
        if self.base_color_texture.is_some() {
            flags |= SimplePointCloudMaterialFlags::BASE_COLOR_TEXTURE;
        }

        if self.color_stops.len() > 8 {
            panic!("Up to 8 color stops are supported in SimplePointCloudMaterial.");
        }

        // Decompose Affine2 into two Vec4s for std140 layout alignment
        let uv_mat = self.uv_transform.matrix2;
        let uv_trans = self.uv_transform.translation;

        let uv_transform_a = Vec4::new(
            uv_mat.col(0).x,
            uv_mat.col(0).y,
            uv_mat.col(1).x,
            uv_mat.col(1).y,
        );
        let uv_transform_b = Vec4::new(uv_trans.x, uv_trans.y, 0.0, 0.0);

        match self.alpha_mode {
            AlphaMode::Opaque => flags |= SimplePointCloudMaterialFlags::ALPHA_MODE_OPAQUE,
            AlphaMode::Mask(_c) => {
                // alpha_cutoff = c;
                flags |= SimplePointCloudMaterialFlags::ALPHA_MODE_MASK;
            }
            AlphaMode::Blend => flags |= SimplePointCloudMaterialFlags::ALPHA_MODE_BLEND,
            AlphaMode::Premultiplied => {
                flags |= SimplePointCloudMaterialFlags::ALPHA_MODE_PREMULTIPLIED;
            }

            AlphaMode::Add => flags |= SimplePointCloudMaterialFlags::ALPHA_MODE_ADD,
            AlphaMode::Multiply => flags |= SimplePointCloudMaterialFlags::ALPHA_MODE_MULTIPLY,
            AlphaMode::AlphaToCoverage => {
                flags |= SimplePointCloudMaterialFlags::ALPHA_MODE_ALPHA_TO_COVERAGE;
            }
        };

        SimplePointCloudMaterialUniform {
            base_color: LinearRgba::from(self.base_color).to_vec4(),
            color_stops: [
                #[expect(
                    clippy::get_first,
                    reason = "It is more idiomatic given the following lines."
                )]
                self.color_stops.get(0).cloned().unwrap_or_default().into(),
                self.color_stops.get(1).cloned().unwrap_or_default().into(),
                self.color_stops.get(2).cloned().unwrap_or_default().into(),
                self.color_stops.get(3).cloned().unwrap_or_default().into(),
                self.color_stops.get(4).cloned().unwrap_or_default().into(),
                self.color_stops.get(5).cloned().unwrap_or_default().into(),
                self.color_stops.get(6).cloned().unwrap_or_default().into(),
                self.color_stops.get(7).cloned().unwrap_or_default().into(),
            ],
            end_color: self
                .end_color
                .map(|c| LinearRgba::from(c).to_vec4())
                .unwrap_or_default(),
            gradient_direction: self.gradient_direction.unwrap_or_default().extend(0.0),
            gradient_start: self.gradient_start.unwrap_or_default(),
            gradient_end: self.gradient_end.unwrap_or_default(),
            flags: flags.bits(),
            uv_transform_a,
            uv_transform_b,
        }
    }
}

bitflags! {
    /// The pipeline key for `StandardMaterial`, packed into 64 bits.
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    pub struct SimplePointCloudMaterialKey: u64 {
        const CULL_FRONT               = 1_u64 <<  0;
        const CULL_BACK                = 1_u64 <<  1;
        const GRADIENT                 = 1_u64 <<  2;

        const RENDER_MODE_0            = 1_u64 <<  3;

        const RENDER_MODE_MASK          = Self::RENDER_MODE_0.bits();

        const RENDER_MODE_NORMAL       = 0;
        const RENDER_MODE_XRAY         = Self::RENDER_MODE_0.bits();

        const BASE_COLOR_TEXTURE       = 1_u64  <<  4;

        const WEIGHTED_SPLATS_ENABLED  = 1_u64  <<  5;

        const COLOR_STOP_1             = 1_u64 <<  6;
        const COLOR_STOP_2             = 1_u64 <<  7;
        const COLOR_STOP_3             = 1_u64 <<  8;
        const COLOR_STOP_4             = 1_u64 <<  9;
        const COLOR_STOP_5             = 1_u64 <<  10;
        const COLOR_STOP_6             = 1_u64 <<  11;
        const COLOR_STOP_7             = 1_u64 <<  12;
        const COLOR_STOP_8             = 1_u64 <<  13;
        const UV_TRANSFORM             = 1_u64 <<  14;
    }
}

impl SimplePointCloudMaterialKey {
    pub fn render_mode(&self) -> RenderMode {
        match *self & SimplePointCloudMaterialKey::RENDER_MODE_MASK {
            SimplePointCloudMaterialKey::RENDER_MODE_NORMAL => RenderMode::Normal,
            SimplePointCloudMaterialKey::RENDER_MODE_XRAY => RenderMode::XRay,
            _ => unreachable!("Invalid render mode bits state encountered in pipeline key."),
        }
    }
    pub fn weighted_splats_enabled(&self) -> bool {
        self.contains(SimplePointCloudMaterialKey::WEIGHTED_SPLATS_ENABLED)
    }
}

// const STANDARD_MATERIAL_KEY_DEPTH_BIAS_SHIFT: u64 = 32;

impl From<&SimplePointCloudMaterial> for SimplePointCloudMaterialKey {
    fn from(material: &SimplePointCloudMaterial) -> Self {
        let mut key = SimplePointCloudMaterialKey::empty();

        key.set(
            SimplePointCloudMaterialKey::RENDER_MODE_NORMAL,
            material.render_mode == RenderMode::Normal,
        );
        key.set(
            SimplePointCloudMaterialKey::RENDER_MODE_XRAY,
            material.render_mode == RenderMode::XRay,
        );
        key.set(
            SimplePointCloudMaterialKey::BASE_COLOR_TEXTURE,
            material.base_color_texture.is_some(),
        );
        key.set(
            SimplePointCloudMaterialKey::WEIGHTED_SPLATS_ENABLED,
            material.weighted_splats,
        );
        key.set(
            SimplePointCloudMaterialKey::CULL_FRONT,
            material.cull_mode == Some(Face::Front),
        );
        key.set(
            SimplePointCloudMaterialKey::CULL_BACK,
            material.cull_mode == Some(Face::Back),
        );
        key.set(
            SimplePointCloudMaterialKey::GRADIENT,
            material.end_color.is_some()
                && material.gradient_direction.is_some()
                && material.gradient_start.is_some()
                && material.gradient_end.is_some(),
        );
        key.set(
            SimplePointCloudMaterialKey::COLOR_STOP_1,
            !material.color_stops.is_empty(),
        );
        key.set(
            SimplePointCloudMaterialKey::COLOR_STOP_2,
            material.color_stops.len() >= 2,
        );
        key.set(
            SimplePointCloudMaterialKey::COLOR_STOP_3,
            material.color_stops.len() >= 3,
        );
        key.set(
            SimplePointCloudMaterialKey::COLOR_STOP_4,
            material.color_stops.len() >= 4,
        );
        key.set(
            SimplePointCloudMaterialKey::COLOR_STOP_5,
            material.color_stops.len() >= 5,
        );
        key.set(
            SimplePointCloudMaterialKey::COLOR_STOP_6,
            material.color_stops.len() >= 6,
        );
        key.set(
            SimplePointCloudMaterialKey::COLOR_STOP_7,
            material.color_stops.len() >= 7,
        );
        key.set(
            SimplePointCloudMaterialKey::COLOR_STOP_8,
            material.color_stops.len() >= 8,
        );

        key.set(
            SimplePointCloudMaterialKey::UV_TRANSFORM,
            !material.uv_transform.eq(&Affine2::IDENTITY),
        );

        key
    }
}
