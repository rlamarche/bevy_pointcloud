# Materials

A material decides *how* a point cloud is colored and shaded. In this crate it has two parts:

- an **asset** (`SimplePointCloudMaterial`, `StandardPointCloudMaterial`, or your own), stored in `Assets<M>`;
- a **`PointCloudMaterial3d<M>`** component holding a `Handle<M>`, placed on the point cloud entity next to `PointCloud3d`.

Because the component only holds a handle, one material can be shared by any number of entities. Editing the asset updates all of them.

```rust,ignore
commands.spawn((
    PointCloud3d(cloud_handle),
    PointCloudMaterial3d(materials.add(SimplePointCloudMaterial::default())),
));
```

Two materials ship with the crate. For writing your own, see [Custom Materials](./custom_materials.md). For how materials reach the GPU, see [Materials Preparation](../internals/materials_preparation.md).

## SimplePointCloudMaterial

The general-purpose, unlit-style material. Use it for most scans: plain color, color ramps, textures, and X-ray display.

| Field | Meaning |
|---|---|
| `base_color` | Color before lighting. Multiplied by `base_color_texture` if set. Defaults to white. |
| `base_color_texture` | Optional `Handle<Image>`. Keep `base_color` white to show it as-is, or use another color to tint it. |
| `uv_transform` | `Affine2` applied to the UVs before sampling. Identity by default. |
| `render_mode` | `RenderMode::Normal` (default) or `RenderMode::XRay`. |
| `weighted_splats` | Toggle for weighted splat blending. |
| `color_stops` | Up to 8 color stops (`ColorStop`). Empty by default. |
| `end_color`, `gradient_direction`, `gradient_start`, `gradient_end` | Gradient along a world-space direction. All four must be set for the gradient to work. |
| `cull_mode` | `Option<Face>`: cull the front or back of a point. `None` (default) shows both sides. Needs normals; without them points are always visible. |
| `alpha_mode` | Bevy `AlphaMode`. Defaults to `Opaque`. |

## StandardPointCloudMaterial

The PBR variant. It wraps a regular Bevy `StandardMaterial`, so metallic, roughness, emissive, normal maps and the rest work as they do for meshes. Use it when the cloud has normals and should react to scene lighting.

| Field | Meaning |
|---|---|
| `material` | A Bevy `StandardMaterial`. |
| `render_mode` | `RenderMode::Normal` or `RenderMode::XRay`. |
| `weighted_splats` | Same toggle as in the simple material. |

## Per-entity settings

Some options are not part of the material, because they depend on the entity rather than the look. They live in the `SplatSettings` component, which is added automatically with `PointCloud3d`. Its fields use these types:

- **`PointSizeMode`** sets the unit of `point_size`.
  - `ScreenPixels`: pixels, ignoring the entity scale.
  - `ScreenPixelsLocal` (the enum default): pixels, multiplied by the entity's transform scale.
  - `WorldSpace`: world units (meters), ignoring the entity scale.
  - `LocalSpace`: local units, multiplied by the entity's transform scale.

  Note that `SplatSettings::default()` itself starts with `ScreenPixels` and `point_size: 1.0`.
- **`SplatOrientation`**: `Billboard` (default) always faces the camera. `FaceNormal` follows the point's normal, falling back to `default_normal` when the data has none.
- **`UVMapping`** chooses where texture coordinates come from when a `base_color_texture` is used: `SplatOnly` (default, the texture repeats on every point), `PointCloudOnly` (UVs stored in the data, stretched over the cloud), `Planar` (computed from `uv_u` and `uv_v`), or `Combined`. The docs mark `Combined` and `Planar` as needing stabilization.
- **`UVTransform`** is a helper struct (`offset`, `scale`, `rotation`) with `compute_matrix()`. `SplatSettings::uv_transform` itself is an `Affine2`.

`SplatSettings` also has `adaptive_point_size`, `min_point_size`, `max_point_size`, `radius` (`Some(0.5)` gives round points) and a custom `splat` mesh.

## Changing a material at runtime

Look the material up in `Assets` and mutate it. Every entity sharing the handle follows.

```rust,ignore
fn tint(
    mut materials: ResMut<Assets<SimplePointCloudMaterial>>,
    query: Query<&PointCloudMaterial3d<SimplePointCloudMaterial>>,
) {
    for handle in &query {
        if let Some(mat) = materials.get_mut(&handle.0) {
            mat.base_color = Color::srgb(1.0, 0.4, 0.2);
            mat.render_mode = RenderMode::XRay;
        }
    }
}
```

All the types above are re-exported from `bevy_pointcloud::prelude`.
