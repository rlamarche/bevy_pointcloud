# Examples

The examples live in the `examples/` folder of the repository. Run one with:

```bash
cargo run --example <name> --release
```

Add `--features <list>` when an example needs an optional loader (see the table).
The `potree` and `copc` loaders are not enabled by default, so examples that use
them need the matching feature. Examples that read a dataset expect the file
under `assets/` in the repository root.

| Example | What it shows | Extra features / assets |
|---|---|---|
| `minimal` | A point cloud built from a sphere mesh, with an FPS overlay and an orbit camera. | None |
| `spawn` | Spawning a point cloud at runtime from a configuration resource. | None |
| `camera` | Toggling between perspective and orthographic projection and between materials. | None (uses `branding/bevy_icon.png`) |
| `transparency` | Order-independent transparency with overlapping point clouds. | None |
| `atmosphere` | Physical sky and a directional sun with shadows. | None |
| `texture` | Textured point clouds on a sphere, a plane and a COPC file. | `--features copc`, `assets/pointclouds/` |
| `texture_plans` | Textured plane point clouds with an FPS overlay. | None (uses `branding/bevy_icon.png`) |
| `gradient` | A color gradient applied to a LAS/COPC point cloud. | `assets/pointclouds/lion_takanawa.copc.laz` |
| `las` | Loading a LAS/COPC file with normals and a diagnostics overlay. | `assets/pointclouds/lion_takanawa_normals_curvature.copc.laz` |
| `copc` | Loading a COPC file with custom settings and the Feathers UI. | `--features copc`; needs a local LiDAR file (hardcoded path, edit it first) |
| `transmissive` | Transmission and screen-space reflections with deferred rendering. | `--features copc`, `assets/pointclouds/` |
| `pbr` | Day/night cycle, atmosphere, SSAO and classification filtering. | `--features copc`; needs a local LiDAR file (hardcoded path) |
| `ssao` | Screen-space ambient occlusion with a render debug overlay. | `--features copc`; needs a local LiDAR file (hardcoded path) |
| `potree` | Loading a Potree dataset. | `--features potree`; `assets/potree/heidentor` |
| `viewer` | General-purpose viewer that takes a file path as argument. | `--features copc` for `.copc.laz` files |

The viewer is run with a file path after `--`:

```bash
cargo run --example viewer --release --features copc -- path/to/file.copc.laz
```
