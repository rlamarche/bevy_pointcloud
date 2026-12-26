# Examples

The examples live in the `examples/` folder of the repository. Run one with:

```bash
cargo run --example <name> --release --features <list>
```

Each example declares the optional loaders it needs with `required-features` (see the table):
Cargo tells you which feature to add if one is missing. Examples reading a dataset expect it
under `assets/` in the repository root; the streaming ones also accept another file as argument.

All interactive examples share the code in `examples/common/`: a settings panel built with
`bevy_feathers` (`H` hides it, its header can be dragged), the camera/UI input arbitration (the
camera ignores clicks that start on the panel, the wheel scrolls the panel), the framing of the
camera on loaded clouds, the visible octree node bounds (`B`) and a streaming statistics section
(GPU/CPU residency against the budgets, loads in flight, budgets editable at runtime).

| Example | What it shows | Features / assets |
|---|---|---|
| `minimal` | The smallest app: a sphere mesh converted to a lit point cloud. | — |
| `camera` | The four point size modes, perspective vs orthographic projection, animated entity scale. | `branding/bevy_icon.png` |
| `spawn` | Spawning and despawning point cloud instances at runtime. | `branding/bevy_icon.png` |
| `transparency` | Alpha blending with order-independent transparency, lit and unlit materials. | — |
| `atmosphere` | Physical sky, sun disk, environment reflections, day/night cycle. | — |
| `texture_plans` | Textured planes, custom splat meshes (cuboids), animated UVs. | `branding/bevy_icon.png` |
| `texture` | UV mapping modes on spheres, planes and a LAS/COPC cloud. | `las`; `pointclouds/lion_takanawa.copc.laz` |
| `gradient` | Color gradient with color stops along an axis, fitted to the cloud bounds. | `las`; `pointclouds/lion_takanawa.copc.laz` |
| `las` | LAS/COPC through the asset server with normals, lit/unlit materials, shadows. | `las`; `pointclouds/lion_takanawa_normals_curvature.copc.laz` |
| `transmissive` | Transmission and screen-space reflections (deferred rendering). | `las`; `pointclouds/lion_takanawa.copc.laz` |
| `copc` | Streaming a COPC file: level of detail, coloring, memory budgets. | `copc`; optional path argument |
| `desktop_reactive` | Streaming in an app that only renders on demand (`WinitSettings::desktop_app()`). | `copc`; optional path argument (+ `potree` for a Potree directory) |
| `pbr` | Streamed COPC with normals, atmosphere, SSAO, fog, classification filter. | `copc`; optional path argument |
| `ssao` | Screen-space ambient occlusion, render debug overlays, two clouds split by classification. | `copc`; optional path argument |
| `potree` | Showcase: Potree streaming with materials, splats, clipping, LOD, sun and statistics. | `potree`; `potree/heidentor` |
| `potree_orthophoto` | Orthographic top/front/side views with cuboid splats. | `potree`; `potree/heidentor` |
| `shadow_cascades` | Shadow-only chunk streaming driven by the light cascades (with a `--headless` self-check). | `potree`; `potree/heidentor` |
| `viewer` | General-purpose viewer and web demo: local paths or `http(s)://` URLs, from the command line, the panel or drag & drop. | `copc` (+ `potree` for Potree octrees) |

The viewer opens `.las`, `.laz`, `.copc.laz` files and Potree 2 octrees (a directory, or the URL of
its `metadata.json`). COPC and Potree are streamed with range requests, LAS/LAZ are loaded at once.
The source is given after `--`, typed in the panel's *Open* field, or (local files) dropped on the
window. Memory budgets can be set from the command line:

```bash
cargo run --example viewer --release --features copc,potree -- path/to/file.copc.laz --gpu-mib 512 --cpu-mib 1024
cargo run --example viewer --release --features copc,potree -- https://example.com/heidentor/metadata.json
```

The viewer only renders when something changes (input, streaming, animation), on the web too. Uncheck
*Render on demand* in the panel to render continuously, for instance to measure the frame rate.

On Linux, winit only supports file drag & drop on X11: under Wayland the viewer switches to
XWayland unless `--wayland` is passed.

### Web build

`./build_wasm.sh viewer` builds the viewer for WebGPU into `wasm/` (needs a nightly toolchain,
`wasm-bindgen` and `wasm-opt`). Options, as environment variables:

- `BACKEND=webgl2` builds for WebGL2 instead of WebGPU;
- `OUT_DIR=<dir>` changes the output directory (default `wasm`);
- `FAST=1` skips LTO and `wasm-opt` for quick iterations (much bigger wasm, not for deployment).

```bash
BACKEND=webgl2 OUT_DIR=wasm/webgl2 FAST=1 ./build_wasm.sh viewer
```
 On the web, the cloud comes from the `?url=` query parameter of the
page. The page must be cross-origin isolated (`Cross-Origin-Opener-Policy: same-origin` and
`Cross-Origin-Embedder-Policy: require-corp`, see `wasm/serve.js`) and the data server must allow
CORS and HTTP range requests.
