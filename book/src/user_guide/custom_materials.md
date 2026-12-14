# Custom Materials

A custom material is a Bevy asset that implements `PointCloudMaterial`. The built-in materials (see [Materials](./materials.md)) are written the same way, so `src/materials/simple/` is a good reference. For what happens to a material at render time, see [Materials Preparation](../internals/materials_preparation.md).

## A minimal material

```rust
use bevy::{prelude::*, render::render_resource::AsBindGroup, shader::ShaderRef};
use bevy_pointcloud::{
    prelude::*,
    render::{NoPassId, PointCloudMaterial, PointCloudMaterialPlugin},
    EmptyViewSettings,
};

#[derive(Asset, AsBindGroup, Reflect, Clone)]
pub struct TintMaterial {
    #[uniform(0)]
    pub tint: LinearRgba,
}

impl PointCloudMaterial for TintMaterial {
    // No extra render passes and no per-view settings.
    type PassId = NoPassId;
    type ViewSettings = EmptyViewSettings;

    fn fragment_shader() -> ShaderRef {
        "shaders/tint.wesl".into()
    }
}
```

Register the plugin once, then spawn a point cloud with a handle to your material:

```rust,ignore
app.add_plugins((DefaultPlugins, PointCloudPlugin::default()))
    .add_plugins(PointCloudMaterialPlugin::<TintMaterial>::default());

// in a system:
commands.spawn((
    PointCloud3d(point_cloud),
    PointCloudMaterial3d(materials.add(TintMaterial { tint: LinearRgba::RED })),
));
```

`PassId` and `ViewSettings` are only needed for multipass techniques (e.g. the depth/attribute/EDL passes of the built-in materials). `NoPassId` and `EmptyViewSettings` are the no-op choices. Built-in materials use `StandardPasses` and `PointCloudViewSettings` instead.

## Shaders

Shaders are written in [WESL](https://wesl-lang.dev/) (`.wesl` files), not plain WGSL. Each stage has an override that returns a `ShaderRef`; the default is the built-in shader.

| Method | Used for |
| --- | --- |
| `vertex_shader` / `fragment_shader` | Main color pass |
| `prepass_vertex_shader` / `prepass_fragment_shader` | Prepasses and shadow maps |
| `deferred_vertex_shader` / `deferred_fragment_shader` | Deferred rendering |

A user shader can be loaded from your assets folder, as above. Shaders that ship inside a crate are embedded instead: call `embedded_asset!` in your plugin and return `bevy_pointcloud::render::shader_ref(embedded_path!("my.wesl"))`.

The built-in shaders share code through WESL imports of the library files in `src/render/` (`forward_io.wesl`, `pointcloud_functions.wesl`, `pointcloud_bindings.wesl`, ...). `src/materials/simple/simple.wesl` shows the pattern:

```wgsl
import package::{
    render::{
        pointcloud_functions,
        forward_io::{InstanceInput, ShapeInput, VertexOutput},
        pointcloud_bindings::pointcloud
    }
};

@fragment
fn fragment(vertex_output: VertexOutput) -> FragmentOutput { /* ... */ }
```

Copy `simple.wesl` and `simple_prepass.wesl` as a starting point rather than writing the entry points from scratch. Note that `package::` there refers to this crate's own sources.

## Optional trait methods

| Method | Default | Purpose |
| --- | --- | --- |
| `alpha_mode` | `Opaque` | Opaque, mask or blended rendering |
| `opaque_render_method` | `Forward` | Forward or deferred, for opaque/mask materials |
| `depth_bias` | `0.0` | Bias the view depth to force draw order and avoid z-fighting |
| `enable_prepass` | `true` | Render the material in prepasses |
| `enable_shadows` | `true` | Cast shadows |
| `enable_oit` | `true` | Use order independent transparency (needs the camera setting and a supported alpha mode) |
| `reads_view_transmission_texture` | `false` | Read the opaque color output, which moves rendering to a transmissive pass |

`specialize`, `pass_descriptor` and `prepare_pass` are lower level hooks for custom pipelines and passes.

## Changing the point shape

The shape is not part of the material. It is set per entity with the `SplatSettings` component, which `PointCloud3d` requires and adds with defaults:

- `splat: Option<Handle<Mesh>>` replaces the default quad or triangle with your own mesh.
- `radius: Option<f32>` truncates the splat to a circle in the fragment shader.
- `orientation` selects how the splat faces the camera (`SplatOrientation`).
- `point_size_mode`, `point_size`, `min_point_size` and `max_point_size` control sizing.
