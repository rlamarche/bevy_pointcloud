# bevy_pointcloud — Roadmap

Technical audit (2026-12-15, Bevy 0.20, branch `feat/examples-overhaul`) turned into a backlog of
items that can each be handed to an agent. Items are listed in execution order; IDs are stable and
should be referenced from commits and from `TODO(ID)` comments.

**Item format.** Priority: P0 blocks the release · P1 should ship in it · P2 nice to have · P3 later.
Release: `0.1` (first public release), `0.2`, `later`.

**Common verification commands**

```sh
RUSTFLAGS="-Awarnings" cargo check -q --message-format=short --features server
RUSTFLAGS="-Awarnings" cargo test -q --lib --features server
cargo clippy --all-targets --features potree,copc -- -D warnings
cargo hack check --each-feature --lib            # once F1 is done
cargo run --example viewer --features copc       # manual visual check
```

---

## Release scope at a glance

| Release | Items |
|---|---|
| **0.1** | F1–F5, T1–T4, B1–B12, C1–C4, D1, R1, A1–A6, S1–S6, L1–L3, E1, E4, E5, P1, P2 (Simple material) |
| **0.2** | LI1–LI4, MP1–MP3, X1, P2 (Standard material), E2, E3, E6, R2 |
| **later** | T5, L4, X2–X5 |

Dependency graph (main edges): `F1 → F2`, `F5 → T1 → T2/T3`, `F5 → A5`, `L1 → T4, P1`,
`S6 → P1 → P2`, `C1 → B3`, `C1 → C4 → D1`, `D1 → MP3, LI1`, `E5 → E6`, `LI1 → LI2/LI3 → LI4`,
`MP1 → MP2/MP3`.
Once F5 lands, these groups can run in parallel agents: {T1–T3}, {S1–S5}, {L1–L3}, {B1, B2},
{B9–B11}, {C1}. C1 → C4 → D1 is the main render-side sequence, and it is a single agent's job.
A1–A3 touch every file: do them **last** in 0.1, alone.

---

## Phase 0 — Foundations

### F1 · Fix feature gating — P0 · 0.1
- **Problem.** `cargo check --no-default-features` fails: `src/prelude.rs:2` imports server-only
  `FileSource`, `PointCloudMeshLoader`, `PointCloudServer`; `src/visibility/check.rs:7`,
  `src/visibility/light.rs:31`, `src/visibility/mod.rs:29` import `PointCloudLoadTasks`,
  `LoadRequestType`, `PointCloudServerSystems` without `cfg`. `src/server/byte_source/mod.rs:9`
  (`pub use file::*`) ignores `file_source`; `src/loader/potree/asset.rs:6` uses `FileSource` and
  `HttpSource` without their features.
- **Proposal.** Gate the load-request side of visibility behind `server` (no-op or `cfg`'d systems
  without it); gate prelude entries per feature; gate byte sources per feature.
- **Acceptance.** `cargo hack check --each-feature --lib` and `--no-default-features` pass.
- **Verify.** `cargo hack check --each-feature --lib`.

### F2 · Continuous integration — P0 · 0.1 · depends on F1
- **Problem.** No `.github/`. Untracked `rust-toolchain.toml` pins nightly while `rust-version = "1.95.0"`.
- **Proposal.** GitHub Actions: `fmt --check`, clippy `-D warnings` (lib + examples, features
  `potree,copc`), feature matrix (`cargo hack`), `cargo test`, `wasm32-unknown-unknown` check
  (webgl2 + webgpu), `mdbook build book`. Decide stable vs nightly: if nightly is only needed for
  rustfmt options, run `cargo +nightly fmt` in CI and build on stable.
- **Acceptance.** CI green on `main`; toolchain choice documented in README.

> **Status: CI green on GitHub** (PR #23, `.github/workflows/ci.yml`). Jobs: fmt, clippy
> `-D warnings` (all targets, `potree,copc`), `cargo hack check --each-feature --lib`, lib tests,
> headless render tests (`tests/`) on Mesa lavapipe, wasm32 check (webgl2). **Toolchain: stable.**
> `rust-toolchain.toml` was dropped and the nightly-only rustfmt options are commented out (stable
> `cargo fmt` changes nothing). `tests/streaming.rs` skips when its unversioned COPC file is
> missing. Remaining: webgpu wasm check, `mdbook build`, README note.

### F3 · Hygiene sweep — P1 · 0.1
- **Problem.** About 10 clippy warnings in `examples/common` (clone on Copy, `#[allow]`, redundant
  closures, duplicate trait bounds); about 190 lines of commented-out code (`render/prepass/mod.rs`
  33, `visibility/light.rs` 19, `render/render_phase/mod.rs` 16, `render/pipeline.rs` 14,
  `render/draw.rs` 12, `render/multipass/mod.rs` 11, `render/extract.rs` 11); root leftovers
  `bug.log`, `imgui.ini`, `NEXT_STEPS.md` (folded into this file as E1–E6, then deleted).
- **Proposal.** Fix the warnings; delete commented code (git history keeps it). Code worth keeping
  becomes a roadmap item and a `TODO(ID)`. Remove or gitignore the leftovers.
- **Acceptance.** `cargo clippy --all-targets --features potree,copc -- -D warnings` is clean;
  `grep -rnE '^\s*//\s*(let |use |fn |\.|\})' src` gives no meaningful hits.

> **Status: warnings and leftovers done** (F3a, `fix/batch-1`): clippy `-D warnings` is clean on
> all targets; `bug.log` and `imgui.ini` are gitignored. Commented-out code is removed only in the
> files C1a touched; the rest remains (with C1).

### F4 · TODO triage — P1 · 0.1
- **Problem.** 71 TODOs, many stale ("is this needed?").
- **Scope.** TODOs copied verbatim from Bevy with the code are **out of scope**: leave them (or
  delete them with the copied code, see C1). Check Bevy's source before touching a TODO.
- **Proposal.** Apply the disposition table in [Appendix A](#appendix-a--todo-disposition). Every
  remaining TODO uses the `TODO(<roadmap ID or #issue>): …` format; add a CI grep that rejects
  bare `TODO`.
- **Acceptance.** `grep -rn "TODO[^(]" src` returns nothing.

### F5 · Split core and render plugins — P0 · 0.1
- **Problem.** `PointCloudPlugin` (`src/lib.rs:61-108`) always adds `RenderPointCloudPlugin`, both
  material plugins and the shader libraries. The component hooks and spawn systems only exist there,
  so headless tests have to re-register them by hand (`src/lib.rs:585-587`).
  `PointCloudServer::from_world` panics if `Assets<PointCloud>` does not exist yet (`src/server/mod.rs:169`).
- **Proposal.** `PointCloudCorePlugin`: assets, hooks, spawn systems, server, visibility; no
  render dependency. `PointCloudRenderPlugin`: shaders, render app. `PointCloudPlugins`: a
  `PluginGroup` of core + render + default materials (see A5). Make plugin order irrelevant
  (`init_asset` is idempotent; call it from the server plugin too).
- **Acceptance.** `App::new().add_plugins((MinimalPlugins, AssetPlugin::default(), PointCloudCorePlugin::default()))`
  runs `update()` without panicking.

---

## Phase 1 — Tests

### T1 · Headless end-to-end harness — P0 · 0.1 · depends on F5
- **Proposal.** `tests/common/mod.rs`:
  - `test_app()`: `MinimalPlugins` + `AssetPlugin` + `init_asset::<Mesh>()` + `PointCloudCorePlugin`
    + `TimeUpdateStrategy::ManualDuration` (eviction uses `Time<Real>` with a 250 ms grace period,
    `src/server/eviction.rs:78,88,196`).
  - `run_until(app, predicate, max_frames)`: async tasks go through `IoTaskPool`
    (`src/server/mod.rs:207,256,312`), so loop `update()` with a bounded frame count.
  - `TestOctreeLoader`: synthetic depth-N octree, configurable points per node, `Proxy` nodes,
    injectable delay and failure, tiny meshes. Reuse the in-memory `ByteSource for Vec<u8>`
    (`src/server/byte_source/mod.rs:62-87`) and `PointCloudMeshLoader` (`src/loader/mesh.rs`).
  - Drive loads without a camera through `PointCloudLoadTasks::queue_load_request` and by filling
    `VisiblePointCloudOctreeEntities`.
- **Acceptance.** One smoke test loads a 3-level octree to full residency.

### T2 · Server invariant scenarios — P0 · 0.1 · depends on T1
One test per invariant in `AGENTS.md`:
parent loaded before child; CPU budget respected (`PointCloudCpuServerTotalSize <= max_cpu_size`
after convergence); GPU budget respected; CPU eviction is leaf-first; no CPU eviction of
GPU-resident or upload-queued chunks; `chunk_handle == None` after eviction triggers a reload;
`max_cpu_size < max_size` gets clamped with a warning; despawning a point cloud frees everything;
a failing chunk load does not wedge the queue; `InvalidGenerationError::Occupied` does not panic
(see B4). Also unit-test the pure predicates `is_clearly_worse` and `is_cpu_evictable`.
- **Acceptance.** `cargo test --features server` runs them all, each under 2 s.

### T3 · Visibility tests — P1 · 0.1 · depends on T1
- **Problem.** `check_point_cloud_nodes_visibility` needs `camera.physical_target_size()`
  (`src/visibility/check.rs:66-125`), which is `None` without a render target.
- **Proposal.** Extract the traversal core (`compute_visible_nodes_stack`) so it takes a viewport
  size argument, then test point budget, `MAX_NODES`, `ScreenPixelRadiusFilter`, parent-before-child
  ordering and directional cascades.

### T4 · Loader golden tests — P1 · 0.1 · depends on L1
Small fixtures in `tests/fixtures/` (LAS 1.2 with RGB, LAS 1.4 with extra-bytes normals, small COPC,
small Potree 2): assert point count, AABB, presence of attributes, color range, classification values.

### T5 · Render smoke test — P3 · later
Headless render of one frame (minimal scene) compared against a reference image with a tolerance.
Needs a GPU runner, so make it an opt-in CI job.

---

## Phase 2 — Correctness fixes

### B1 · Directional light extraction misses the first frame — P0 · 0.1
> **Status: fixed.** At app startup it doesn't show (frame 1 is black for everything, Bevy meshes
> included), but it does when a light is **spawned after the cloud is drawn**:
> `tests/shadows.rs::light_spawned_after_the_cloud_shadows_on_its_first_frame` saw the cube's shadow
> on the light's first frame and the cloud's one frame later. Fix: the system now runs **after**
> `extract_lights` and writes through an entity command, applied after Bevy's reinsertion of the
> components, so they exist from the light's first frame on; no skipped-lights set needed. (Static
> lights kept working only because `clear_all()` mutates `CascadesVisiblePointCloudEntities` every
> frame, so the `Changed` filter is always true.)

- **Problem.** `extract_lights_visible_point_cloud_chunks` (`src/render/extract.rs:276`) filters on
  `Changed<…>`. When `RenderShadowMapVisibleEntities` does not exist yet on the render light (Bevy's
  `extract_lights` inserts it through deferred commands in the same `ExtractSchedule`, and commands
  are not applied between extract systems), the light is skipped with `continue` (around line 325).
  A static light never changes, so it is **never re-extracted**: no point-cloud shadows until
  something moves.
- **Proposal.** Keep a `Local<EntityHashSet>` of skipped lights and process them on later frames
  regardless of the `Changed` filter (a second query without the filter, restricted to that set),
  **or** insert the missing `RenderExtractedShadowMapVisibleEntities`/`RenderShadowMapVisibleEntities`
  ourselves with `commands.entity(e).insert_if_new(..)` and fill them on the next frame. The first
  option is simpler and does not depend on Bevy internals.
- **Acceptance.** In `examples/shadow_cascades.rs`, with the camera and sun static from startup,
  shadows show up within 2 frames. Add a render-world unit test if feasible.

### B2 · Reactive (desktop) mode stalls streaming — P0 · 0.1
> **Status: fixed** (`src/server/streaming_state.rs`, `tests/reactive.rs`,
> `examples/desktop_reactive.rs`). Two differences with the proposal below. Redraws are **not**
> requested while the upload queue is merely non-empty: with a full GPU budget it stays so forever, and
> the app would never go idle; they are when the arbitration can change (new demand, or chunks still
> in their eviction grace period). And failed loads, which were retried every frame, now wait
> (0.5 s, doubled up to 30 s).

- **Problem.** Nothing requests redraws. Async results sit in the crossbeam channel
  (`src/server/mod.rs:174,380-384`) until a frame drains them (`src/server/task.rs:187`); new loads,
  uploads (`src/server/eviction.rs:259-269`) and render-asset preparation all need frames. Under
  `WinitSettings::desktop_app()`, refinement stops as soon as input stops.
- **Proposal.** Behind a `winit` feature:
  1. Store an `EventLoopProxyWrapper` in the server data and send `WinitUserEvent::WakeUp` when a
     task result is sent (`send_event`, `src/server/mod.rs:380`).
  2. A `Last` system writes `RequestRedraw` while there is work that can start: GPU upload queue
     non-empty, load requests pending with free concurrency slots, pending CPU eviction, root
     `Mesh3d` insertion pending.
  3. Do **not** redraw merely because tasks are in flight (step 1 covers that).
  4. Expose a `PointCloudStreamingState { idle, loading, uploading }` resource.
- **Acceptance.** New `examples/desktop_reactive.rs` (`WinitSettings::desktop_app()`): a COPC cloud
  converges with the mouse still; CPU usage drops to idle once converged.

### B3 · Broken shader paths — P1 · 0.1 · decide together with C1
- `src/render/prepass/prepass.wesl:190-197`: `compute_point_vertex_positions` gets 6 arguments
  instead of 7 (`pointcloud_functions.wesl:211`), so `MOTION_VECTOR_PREPASS` without
  `NORMAL_PREPASS_OR_DEFERRED_PREPASS` cannot compile; the previous position also uses the current
  `world_from_view`. Motion vectors are kept (C1): fix and cover with a TAA example.
- `prepass.wesl:262`, `materials/simple/simple_prepass.wesl:81`: `bevy_pbr::rgb9e5` should be
  `bevy_pbr::render::rgb9e5`, so `DEFERRED_PREPASS` is broken.
- `materials/standard/pbr_prepass.wesl:164,170`: undeclared `slot` under `BINDLESS`.
- `materials/standard/pbr.wesl:218` writes `a = weight`; `simple.wesl:142` writes `a = alpha * weight`.
  Align on `alpha * weight`.
- `src/render/functions.wesl:5`: broken, unused import.
- **Acceptance.** Each feature path is either deleted (C1) or covered by an example that compiles
  its shaders.

### B4 · Loader and server robustness bugs — P1 · 0.1
- `src/loader/las.rs:103` `point.unwrap()` panics in an IO task → propagate the error.
- Extra-bytes normals check `extra_bytes > 12` (`las.rs:258-264`, `copc/mod.rs:235`) → `>= 12`.
- Missing color falls back to alpha 0 in LAS (`las.rs:154,288`), so the normalize pass discards those
  points (`normalize.wesl:89`), vs alpha 1 in COPC/Potree → use alpha 1 everywhere.
- `LasLoaderSettings::load_colors` is never read (`las.rs:252`).
- `panic!` on `InvalidGenerationError::Occupied` (`src/server/task.rs:201`) → `error!` and drop the result.
- Fixed by L1 if L1 lands first; otherwise fix in place.

> **Status: done** (B4a, `fix/batch-1`). Unit tests in `src/loader/las.rs`
> reproduced two bugs: normals in exactly 12 extra bytes were ignored, and `LasLoader` gave
> colorless points alpha 0. Both are fixed, the normals one in COPC too. The `point.unwrap()` was
> not reachable in practice (`read_all()?` already validates the bytes; a truncated file is a
> clean error, kept as a test) but is now `?`. The `Occupied` panic is now an `error!`.
> `LasAssetLoader` now honors `load_colors` (test `load_colors_false_skips_colors`).

### B5 · Explicit shadow-pass shader def — P1 · 0.1
- **Problem.** `prepass.wesl:115` uses `VIEW_PROJECTION_ORTHOGRAPHIC` to detect shadow passes, so
  orthographic cameras lose the weighted-splat depth offset.
- **Proposal.** Push a `POINT_CLOUD_SHADOW_PASS` def from the light pipeline specialization
  (`src/render/light/`) and test it instead.
- **Acceptance.** `examples/camera.rs` in orthographic mode renders like perspective.

### B6 · Large-coordinate precision — P1 · 0.1
- **Problem.** Positions are cast f64→f32 in absolute coordinates (`las.rs:141,278`,
  `copc/mod.rs:312`); georeferenced data (around 1e6 m) jitters.
- **Proposal.** `PointDecodeSettings::origin` (L1). Default: the cloud AABB center. Store the f64
  origin on `PointCloud` and apply it through the entity `Transform`, documented as the
  user's responsibility for multi-cloud scenes.
- **Acceptance.** A UTM-coordinate COPC renders without vertex wobble when zoomed in.

### B7 · OIT never activates — P0 · 0.1
> **Status: fixed.** Regression introduced by the Bevy 0.20 migration (`09dba57` moved the OIT
> specialization into the multipass branch). Proven and covered by `tests/oit.rs` (simple and
> standard materials, with an object-sorting control).

- **Problem.** The OIT block in `render/material/specializer.rs:95-117` is inside the
  `if let (Some(pass), Some(pass_properties))` branch, so it only runs for multipass passes. The shaders
  only use OIT outside passes (`@if(!POINTCLOUD_PASS && MATERIAL_OIT_ENABLED)`, `pbr.wesl:176`,
  `simple.wesl:144`), so `MATERIAL_OIT_ENABLED` never takes effect. Lines 129 and 155 also overwrite the
  blend and depth-write values set by the OIT block. `examples/transparency.rs:85` adds
  `OrderIndependentTransparencySettings` and silently gets plain sorted alpha blending.
- **Proposal.** Move the OIT specialization to the non-pass branch and apply it after the default
  blend/depth settings. Add a visual check to the `transparency` example (toggle OIT and compare).
- **Acceptance.** With OIT on, the shader def is set and the OIT buffer is written; overlapping clouds
  blend in an order-independent way.

### B8 · Transmissive path can panic — P1 · 0.1 · decide together with C1
`render/material/queue.rs:225-259` builds `mesh_center` from the chunk entity plus the root mesh asset
and calls `.unwrap()` on `mesh_assets.get` (it can panic, and the result is inconsistent with the
transparent path at `queue.rs:331-345`). The point-cloud opaque pass is not ordered against
`main_transmissive_pass_3d` (`render/mod.rs:240-245`). Fix both or drop transmission support (C1).

### B9 · Render-world leaks with streaming — P0 · 0.1
> **Status: done.** The first two leaks are fixed, proven by `tests/leaks.rs` (20 spawn/despawn cycles left 21
> chunk instances and 21 cached bin entries). Chunk instances are freed at
> `RenderSystems::Cleanup` (`free_despawned_point_cloud_chunk_instances`), not at extraction: the
> instance of a chunk despawned this frame is still needed by `update_point_cloud_visible_entities`
> to find its root (freeing it earlier made `prepare.rs` panic with "octree index out of bounds").
> The third bullet was **not a bug**: the per-cloud uniform buffers are rewritten in place, so
> the bind group stays valid when `PointCloud3d` is replaced; uniforms and bind groups of despawned
> clouds are already freed (`update_render_octree_index`, `free_removed_point_cloud_materials`).
> Proven by `tests/leaks.rs` (`replacing_the_point_cloud_draws_the_new_one`,
> `despawned_point_clouds_free_their_gpu_state`); the stale TODOs saying otherwise were removed.

- **Problem.**
  - `RenderPointCloudChunkInstances` is inserted into (`render/extract.rs:271`) but never removed from.
    Every chunk ever streamed or evicted (despawned at `server/eviction.rs:511`) stays forever.
  - `BinnedChunksRenderPhase::remove` (`render/render_phase/mod.rs:428-442`) empties the inner map but
    leaves the outer `cached_entity_bin_keys` entry, so the outer map grows with every chunk ever seen.
  - `ViewPointCloudBindGroups` entries (`material/prepare.rs:664-682`) are only freed when
    `PointCloudMaterial3d` is removed (`material/extract.rs:182-197`) and only rebuilt when the
    visible-nodes texture changes. If `PointCloud3d` is replaced while keeping the material, a stale
    bind group keeps pointing at old buffers.
- **Proposal.** Remove instances on `RemovedComponents<PointCloudChunk3d>` (or with Bevy's
  render-entity despawn); remove the outer bin-key entry once empty; rebuild bind groups when the
  point-cloud uniform buffers change.
- **Acceptance.** In `viewer`, orbiting for minutes with a tight budget keeps the sizes of these maps
  bounded (log them in the diagnostics plugin).

### B10 · Multipass robustness — P1 · 0.1
> **Status: first three bullets fixed** (B10a). X-ray without multipass panicked (proven by
> `tests/multipass.rs`): `XRayNormalize` no longer declares the depth pass it never reads, and a
> pass reading an unprepared pass is skipped with `error_once!` instead of panicking. Pending
> queues are per pass (fixed by reading the code, no test: needs a material that is not ready at
> specialization). Passes 5–9 are chained (`MAX_MATERIAL_PASSES = 10`). Remaining: the silent
> fullscreen pass without a fragment shader.

- `PendingMultipassMeshMaterialQueues<M>` is keyed by view only and shared by every pass; each pass's
  specialize system calls `prepare_for_new_frame(view)` on it (`render/multipass/mod.rs:635-637`),
  which swaps and clears the queue, so pending entities of other passes are lost → key by `(view, pass)`.
- An input whose source pass has no transient texture hits `.unwrap()` (`multipass/prepare.rs:252-260`,
  `multipass/fullscreen.rs:187-195`). Concrete case: `render_modes = XRAY` without `MULTIPASS`:
  `XRayNormalize` takes `Depth` as input but `Depth` is not prepared (`materials/standard/mod.rs:279-290,336-338`,
  same in `simple/mod.rs`) → panic. Validate pass graphs and log an error instead.
- `register_passes` accepts up to 10 passes but `add_pass_system` only handles passes 0–4 and panics
  above that (`multipass/mod.rs:274-291`) → make the limits consistent, or remove the const-generic
  per-pass system (MP1).
- A fullscreen pass with no fragment shader silently does nothing (`multipass/specializer.rs:235`) → error.

### B11 · Specialization bookkeeping — P1 · 0.1
- The `removals` vectors are never filled (the push is commented out at `material/specialization.rs:504`
  and `multipass/mod.rs:882`), so materials that become "skip" keep stale pipelines.
- Ordering race: `render/camera.rs:623-631` clears and copies `views` in `PrepareAssets` while
  `check_prepass_views_need_specialization` (`prepass/mod.rs:178`) inserts into the same set in the
  same system set, with no ordering → its insertions can be wiped.
- `expire_specializations_for_views` is labelled `RenderSystems::Cleanup` but added to
  `ExtractSchedule` (`material/mod.rs:314`), so the label means nothing; it also allocates a `HashSet`
  each frame (`camera.rs:408`).
- Bevy's `clear_dirty_wireframe_specializations` / `expire_wireframe_specializations_for_views` are
  registered (`material/mod.rs:312,315`): unrelated to point clouds, possibly running twice → remove.
- `info!` on every view wipe (`camera.rs:589`) → `debug!`.

### B12 · Smaller render correctness issues — P2 · 0.1
- The prepass splat defs (`prepass/mod.rs:493-542`) lack `SPLAT_UV_TRANSFORM` and `UV_MAPPING_*` that
  the main pass sets (`pipeline.rs:103-150`), so UVs differ for alpha-masked textures. Fixed for good by S6/D1.
- `GpuPreprocessingMode` is fixed when a phase is first created (`render_phase/mod.rs:107-121`);
  toggling `NoIndirectDrawing` at runtime makes the `multi_draw_indirect` flag (`batching.rs:89`)
  disagree with the `batch_sets` variant and nothing is drawn.
- `Ord` on the bin key ignores `asset_id` while `Eq` includes it (`phase.rs:301-313`).
- Deferred material on a camera with `DepthPrepass` but no `DeferredPrepass` panics
  (`prepass/mod.rs:1612,1651`, inherited from Bevy); `OpaqueRendererMethod::Auto` maps to Forward and
  ignores `DefaultOpaqueRendererMethod` (`material/prepare.rs:289-295`). Moot if C1 removes deferred.
- `key.set(RENDER_MODE_NORMAL)` with a value of 0 is a no-op (`materials/standard/mod.rs:89-92`); the
  panic message "Invalid pass in simple material specialization." is copy-pasted in `standard/mod.rs:460`.

---

## Phase 3 — Render core: dead Bevy-derived code, duplication, per-frame cost

### C1 · Prune copied Bevy mechanisms — P1 · 0.1

> **Status: C1a done** (`fix/batch-1`): the "Uncompiled / unused files", "Meshlets" and
> "Previous-view extraction" rows, `SetMeshBindGroup`, and from "Misc. unused items"
> `PendingPointCloudPhaseItemQueues`, `PassShader`, `MultiPassOpaqueDrawFunction`; unused WESL
> helpers in `functions.wesl`. Correction: `prepass_bindings.wesl` was not imported by our shaders
> (they import Bevy's `bevy_pbr::render::prepass_bindings`). Commented-out code removed in those
> files, except blocks tied to a TODO handled elsewhere (lightmaps, uniforms freeing,
> `early_deferred_prepass`). Remaining: every other row (they need decisions and tests).

Large parts of `src/render/` (`prepass/mod.rs` 1787 lines, `render_phase/`, `deferred/`, `draw.rs`,
`pipeline.rs`, `light/`, `multipass/`) were adapted from `bevy_pbr`. Reachability, from the audit:

| Mechanism | Status | Evidence | Decision |
|---|---|---|---|
| Skinning / morph | unreachable (point meshes have no joints) | `setup_morph_and_skinning_defs` result discarded (`pipeline.rs:247`, `prepass/mod.rs:689`); `HAS_PREVIOUS_SKIN/MORPH` set in `prepass/mod.rs:1288-1301`, `specialization.rs:420-433`, `multipass/mod.rs:796-809` but read by no `.wesl`; `PrepassPipeline.skins_use_uniform_buffers`/`mesh_layouts` (`prepass/mod.rs:257,263`); unused imports `prepass.wesl:2-4`; `SetMeshBindGroup` (`draw.rs:63-242`) never referenced | **delete** |
| Lightmaps | unreachable (all lookups commented out) | `prepass/mod.rs:1267-1279`, `specialization.rs:406-412`, `multipass/mod.rs:782-788`, `draw.rs:161-165`; `RenderLightmaps` fetched but unused (`prepass/mod.rs:1009,1058`, `light/mod.rs`); `MULTIPLE_LIGHTMAPS_IN_ARRAY` + `binding_arrays_are_usable` copy (`prepass/mod.rs:290-331,403,674`) | **delete** |
| Meshlets | commented code only | `prepass/mod.rs:188-195`, `resources.rs:322-336`, `Meshlet*FragmentShader` labels (`material/mod.rs:592-599`), `pbr_prepass.wesl:145` | **delete** |
| Previous-view extraction | not registered; Bevy does it | `extract_camera_previous_view_data` ×2 (`prepass/mod.rs:838`, `multipass/mod.rs:401`); commented block `prepass/mod.rs:202-251` | **delete** |
| `MultipassPipeline` / `MultipassViewBindGroup` | unused (`DrawMultipass` uses Bevy's `SetMeshViewBindGroup`) but 2 bind groups built per frame | `multipass/mod.rs:295-475`; duplicate `buffer_layout` (`prepass/mod.rs:273`, `multipass/mod.rs:310`) | **delete** |
| Uncompiled / unused files | dead | `multipass/multipass_bindings.rs` (not a module); `prepass/prepass_bindings.rs` (2 uncalled fns); `prepass/prepass_bindings.wesl` (contains Rust, registered at `prepass/mod.rs:105`, never imported) | **delete** |
| Misc. unused items | dead | `PendingPointCloudPhaseItemQueues` (`resources.rs:27`, init `render/mod.rs:178`); `PassShader` (`pass.rs:50`); `MultiPassOpaqueDrawFunction` (`material/mod.rs:611`); `RenderMultidrawableChunks.range` (written `batching.rs:227`, never read); `DrawPointCloudInstanced` (duplicates `DrawPointCloudBatched`'s direct branch); `MySetItemPipeline` (≡ Bevy's `SetItemPipeline` except `Skip`) | **delete** (keep `MySetItemPipeline` only if `Skip` matters; then rename and document) |
| Late (two-phase occlusion) passes | reachable, harmful: draw geometry twice with `OcclusionCulling`, no GPU culling for points | `late_chunk_prepass`, `late_chunk_deferred_prepass` (`prepass/node.rs:90-134`, `deferred/node.rs:70-105`); background motion-vector draw `prepass/node.rs:225-243` repeats Bevy's work | **delete** |
| Deferred | reachable only with a `Deferred` material + `DeferredPrepass`; Hi-Z pyramid built without point clouds (`render/mod.rs:263`); latent panic (B12) | `render/deferred/`, phases in `render/mod.rs:118-147` | **delete for 0.1** (re-add later behind a feature if wanted) |
| Motion vectors | reachable (TAA via `MotionVectorPrepass`); relies on Bevy updating `PreviousGlobalTransform` on the root `Mesh3d` | `prepass.wesl:160-196,242-253`; broken combination in B3 | **keep, fix (B3), add TAA to an example** |
| Transmission | reachable, buggy (B8) | `queue.rs:225-259` | keep only if B8 is fixed and `transmissive` example validated |
| OIT | reachable, never activates (B7) | `material/specializer.rs:95-117` | **keep, fix (B7)** |
| GPU preprocessing / indirect | no GPU culling; indirect params written on CPU (`batching.rs:94-245`); mode only picks multi-draw-indirect vs direct | B12 toggle bug | keep multi-draw-indirect, drop the rest of the preprocessing coupling (see C4) |
| MSAA | consistent | — | keep |
| Visibility-range dither | reachable only with `VisibilityRange` on the root | — | keep (cheap), or delete if C4 removes the root `Mesh3d` |
| ~40 shader defs without local consumer (`pipeline.rs:265-495`) | **used** by Bevy's `pbr_functions`/`mesh_view_bindings` | — | keep |
| Bindless | disabled (`material/specializer.rs:191`), broken (`pbr_prepass.wesl:164,170`) | — | delete the bindless branches |

Commented-out code to remove at the same time (lines): `prepass/mod.rs` 158, `multipass/mod.rs` 65,
`pipeline.rs` 53 (feature-def block 214-234), `light/mod.rs` 48, `render_phase/mod.rs` 47
(`render_non_meshes` 391-424, 315-322), `draw.rs` 43 (306-329), `specialization.rs` 36, `extract.rs` 35
(445-460), `queue.rs` 29, `resources.rs` 28.
- **Acceptance.** The table lands in `book/src/internals/render_pipeline.md` with the final decisions;
  deleted mechanisms leave no references; `ssao`, `transparency`, `transmissive`, `shadow_cascades` and
  `viewer` still run.

### C2 · Bevy fork boundaries — P2 · 0.1
- **Problem.** `render_phase/` forks Bevy's binned phases. Several workarounds exist because Bevy
  items are private: `early_deferred_prepass` (`render/mod.rs:248`), `render_lightmaps`
  (`light/mod.rs:301`), `draw.rs:161`, the private field at `prepass/mod.rs:1267`.
- **Proposal.** Document in `book/src/internals/render_pipeline.md` why each fork exists and what
  would let us drop it; open upstream Bevy PRs or issues for the visibility changes; delete the
  workarounds that C1 made pointless.

### C3 · Remove dead code — P2 · 0.1
`GpuUploadQueue::is_empty`/`len` (no callers), `EvictionQueue::pop_eviction_candidate` (tests only
→ `#[cfg(test)]`), unused WESL functions (`count_bits_before`, `is_bit_set`, duplicate
`count_one_bits_compat`). Run `cargo check` with and without `server`.

### C4 · Drop the root `Mesh3d` hack — P1 · 0.1 · depends on C1
- **Problem.** A root-level `Mesh3d` (`lib.rs:297-311`) exists so Bevy creates a mesh instance. It is
  used for `render_mesh_queue_data(root)` (`prepass/mod.rs:1185`, `specialization.rs:358`,
  `multipass/mod.rs:730`), which only reads skin/morph flags and serves as a "pending" gate, and for
  `MeshUniform` fields (`render/prepare.rs:83-105`). Bevy therefore runs GPU preprocessing and culling
  on that mesh every frame for nothing, and it forces `.after(collect_meshes_for_gpu_building /
  set_mesh_motion_vector_flags)` ordering constraints.
- **Proposal.** Build the per-cloud uniform (transform, previous transform for motion vectors, flags)
  ourselves from the extracted `PointCloud3d`; replace the pending gate with our own readiness check;
  remove the root `Mesh3d` insertion and the ordering constraints.
- **Acceptance.** No `Mesh3d` on point-cloud entities; motion vectors still correct (TAA example);
  shadows, prepass and multipass unchanged.

### D1 · One specialize/queue pipeline for all phases — P1 · 0.1 · depends on C4
- **Problem.** The lookup chain "chunk → root → material → mesh → material asset → splat → mesh key →
  splat key → view-settings key" is repeated almost verbatim in `material/specialization.rs:302-466`,
  `prepass/mod.rs:1131-1342`, `multipass/mod.rs:663-843` and `light/mod.rs` (`specialize_shadows`);
  queue code is repeated ×4. Splat shader defs are duplicated (`pipeline.rs:103-150` vs
  `prepass/mod.rs:493-542`, already diverged, see B12). The view-settings layout entry
  `uniform_buffer::<Data>().build(3, …)` is built in 5 places (`material/prepare.rs:318,491,640`,
  `multipass/prepare.rs:186`, `multipass/fullscreen.rs:136`). Bind-group preparation is duplicated
  (`prepare_view_point_cloud_bind_groups` vs `prepare_pointcloud_bind_groups`);
  `extract_camera_multipass_phase` duplicates `extract_camera_phase`; eight identical phase-item
  structs and identical key pairs (`Opaque3dChunkBinKey` ≡ `OpaqueChunkNoLightmap3dBinKey`, batch-set
  keys too, `phase.rs:128-375`).
- **Proposal.** A `ChunkSpecializationContext` system param + `resolve_chunk_keys(entity) -> Option<ChunkKeys>`
  used by all specializers; a single `splat_shader_defs(key)` fn; a single cached view-settings layout per
  material (resource); a generic phase-item macro or generic struct; one bind-group preparation path.
- **Acceptance.** Each phase's specialize system is a thin wrapper; the diff deletes more than it adds;
  all examples render identically.

### R1 · Per-frame render cost — P1 · 0.1
- Visible-nodes texture (2048×(max+1)×4 B) uploaded per view per frame even when unchanged
  (`render/prepare.rs:672-685`) → upload only dirty rows/views.
- Dead `node_index` `Vec<HashMap>` allocated per view per frame, never read (`prepare.rs:609-615,665`) → delete.
- Both uniform buffers rewritten for every point cloud every frame (`prepare.rs:52-161`) → only on change.
- `update_render_octree_index` (`extract.rs:50-66`) adds every `PointCloud3d` each frame, flat ones
  included (`With<ViewVisibility>` does not check visibility) → only octrees, only visible ones.
- Render octree index (`resources.rs:29-84`) relies on `as_ffi() as u32 - 1` (slotmap implementation
  detail), ignores generations, keeps a `HashMap` alongside the `SlotMap`, and `max_index` only
  decrements by 1 → replace with a free-list `Vec<u32>` allocator.
- `base_specialize`/`prepass_specialize` clone `PointCloudPipeline`/`PrepassPipeline` (with
  `MeshPipeline`/`MeshLayouts`) per work item even on cache hits (`specialization.rs:537,568`) → borrow.
- Multipass: layouts cloned and rebuilt per frame (`multipass/prepare.rs:185`, `fullscreen.rs:135`,
  `material/prepare.rs:639`); a `FullscreenMaterialPipelineSpecializer` built per frame cloning
  `MeshPipeline` (`multipass/prepare.rs:358-363`); `FullscreenMaterialPipelineId` and
  `ViewPointCloudPassBindGroups` reinserted through commands per frame (`multipass/prepare.rs:280-281,371-376`);
  `draw_functions.read().id()` per queued item (`multipass/mod.rs:1050`).
- Full sort of every bin every frame (`batching.rs:55-67`).
- **Acceptance.** Tracy capture of `viewer` before/after; render-world prepare time drops measurably at
  a static camera.

### R2 · Retained render state — P2 · 0.2
Cached indirect parameters (`batching.rs:135-190`) are only invalidated by dequeue/requeue (fine while
slab offsets are stable): document the invariant and add a debug assertion. Extend R1 toward fully
retained extraction (see X3).

---

## Phase 4 — API and code organization

### A1 · Explicit re-exports — P1 · 0.1 · do last
- **Problem.** `src/lib.rs:37-46` and every `render/*/mod.rs` use `pub use xxx::*`, so pipelines,
  phases and `prepare_*`/`queue_*` systems all end up public at the crate root.
- **Proposal.** List re-exports by name. Make render internals `pub(crate)`. Expose a curated
  `bevy_pointcloud::render::material` module with only what custom materials need
  (`PointCloudMaterial`, `PassDescriptor`, `PassParams`, `PassInput`, `PassOutput`, `ViewSettings`,
  `PointCloudMaterialPlugin`).
- **Acceptance.** `cargo doc` shows only intended items; examples and the book still compile.

### A2 · Module layout — P2 · 0.1 · do with A1
Target layout: `core/` (asset types, components, topology), `server/`, `visibility/`, `render/`
(internal), `material/` (public trait + pass API, currently `render/material/pass.rs` and
`render/material/mod.rs`), `materials/{simple,standard}`, `loaders/{las,copc,potree}`. Move
`PointCloudViewSettings` out of `materials/mod.rs` and into a view-settings module.

### A3 · Prelude — P1 · 0.1
Prelude = plugins, user components (`PointCloud3d`, `PointCloudMaterial3d`, settings components),
asset types, built-in materials, loaders, each behind its feature `cfg`. Nothing render-internal.

### A4 · Naming and docs — P1 · 0.1
Fix `PointCloudVisiblityPlugin` (typo); harmonize `*Systems` set names and `*Settings` structs;
remove `#![expect(missing_docs)]` (`src/lib.rs:1`) and document every public item; resolve the
`#[expect(clippy::single_element_loop, reason = "todo")]` at `materials/simple/mod.rs:347` and
`materials/standard/mod.rs:404`.

### A5 · Opt-in materials — P0 · 0.1 · depends on F5
- **Problem.** Both material plugins are always registered (`src/lib.rs:92-94`, TODO there), and
  `MaterialsPlugin` is always added in `src/render/mod.rs:131`.
- **Proposal.** `PointCloudCorePlugin` + `PointCloudRenderPlugin` register no material.
  `PointCloudPlugins` (group) adds `SimplePointCloudMaterialPlugin` and
  `StandardPointCloudMaterialPlugin` by default; users can call
  `.build().disable::<StandardPointCloudMaterialPlugin>()`. Shared material infrastructure
  (`MaterialsPlugin`) is added idempotently by the first material plugin (`is_plugin_added`).
- **Acceptance.** An app with only the Simple material compiles and renders; no Standard pipelines
  are specialized.

### A6 · API stability policy — P1 · 0.1
Add `book/src/intro/stability.md` with [Appendix B](#appendix-b--api-stability).

---

## Phase 5 — Shaders refactor

### S1 · Single normalize pass — P1 · 0.1
`materials/simple/normalize.wesl` and `materials/standard/pbr_normalize.wesl` are byte-identical.
Merge them into `render/multipass/normalize.wesl` (referenced at `simple/mod.rs:277` and
`standard/mod.rs:334`); drop the unused local `PointCloudViewSettings` struct (`normalize.wesl:45-52`);
make the x-ray opacity (hard-coded 0.9 at line 110, TODO) an `xray_opacity` field on
`PointCloudViewSettings`.

### S2 · Shared point vertex builder — P1 · 0.1
The `pointcloud.wesl:13-127` and `prepass.wesl:30-156` vertex shaders are about 80% the same.
Add `render/point_vertex.wesl` with `build_point_vertex(shape, instance) -> PointVertex` (clip, view,
world, normal, tangent, radius, uv, shape_uv, color). The weighted-splat depth offset becomes
`apply_weighted_splat_depth_offset()`, gated by a material key def (resolves the TODOs at
`pointcloud.wesl:97` and `prepass.wesl:114`). The prepass calls it a second time with the previous
model for motion vectors, if those survive C1.

### S3 · Shared fragment preamble — P1 · 0.1
The splat-radius discard plus clipping-plane loop is copied 8 times (`simple.wesl:39-58`,
`pbr.wesl:74-94`, `simple_prepass.wesl:30-49,91-110`, `pbr_prepass.wesl:45-65,211-231`,
`prepass.wesl:221-230,272-281`). Add `render/point_fragment.wesl`: `splat_discard(shape_uv) -> f32`,
`clip_planes_discard(world_pos)`, `splat_weight(dist_sq, shape_uv)`. Settle the `@if`-block scoping
style (hoist variables, as `pbr.wesl:72` does).

### S4 · Single view-settings binding — P1 · 0.1
`@binding(3) view_settings` is declared in 5 files. Add `render/view_settings_bindings.wesl`; move the
`PointCloudViewSettings` WGSL struct out of `simple_types.wesl`. Factor the `PbrVertexOutput`
construction (`pbr_prepass.wesl:45-107,211-273`, `pbr.wesl:106-132`) into
`materials/standard/pbr_input.wesl`.

### S5 · Small shader cleanups — P2 · 0.1
`render/bits.wesl` with `count_one_bits` behind `@if(WEBGL2)` (resolves `functions.wesl:222`);
loop-based `evaluate_gradient` bounded by a `COLOR_STOP_COUNT` def (`simple_functions.wesl:17-95`);
clipping-plane count as a shader def (TODOs at `materials/simple/mod.rs:376`,
`materials/standard/mod.rs:433`); delete the `MESHLET_MESH_MATERIAL_PASS` branches.

### S6 · Shared vertex attribute table — P1 · 0.1 · prerequisite for P1
The main pass (`render/pipeline.rs:155-212`, `forward_io.wesl:13-26`) and the prepass
(`render/prepass/mod.rs:527-663`, `prepass_io.wesl:11-24`) assign attribute locations separately and
differently (normal 4 vs 6, uv0 5 vs 4). One Rust table `point attribute → (location, shader def)`
used by both specializers and mirrored by one WESL include. Adding an attribute (P1) then means a
single edit.

---

## Phase 6 — Loaders refactor

### L1 · Shared point decoding — P1 · 0.1
- **Problem.** The per-point loop (positions, colors, normals) is copied 4 times (`las.rs:138-156`,
  `las.rs:271-298`, `copc/mod.rs:302-336`, `potree/mod.rs:236-295`), and so are color normalization,
  extra-bytes normals, mesh building, AABB computation, `FilterClassification` (`copc/mod.rs:78`
  takes `&Classification`, `potree/mod.rs:57` takes `u8`), the two-pass count/fill, the density →
  point-size offset (`copc/mod.rs:249`, `potree/mod.rs:138`). Settings differ per loader.
- **Proposal.** `src/loader/points.rs`:
  - `PointRecord { position: DVec3, color: Option<[u16;3]>, normal: Option<[f32;3]>, classification, intensity, return_number, number_of_returns, gps_time, point_source_id }`,
    `From<&las::Point>` (covers LAS and COPC) plus a Potree adapter.
  - `PointDecodeSettings { colors: ColorRange (Auto|Bits8|Bits16|Custom), normals: NormalSource (None|ExtraBytes{offset, ty}|Native), filter: FilterClassification, attributes: AttributeMask, origin, compute_offset }`.
    Read the Extra Bytes VLR instead of assuming bytes 0..12.
  - `PointBatchBuilder::with_capacity(n, &settings)`, `.push(&PointRecord)`, `.finish() -> ChunkLoadResult`
    (mesh, AABB, density offset, final point count).
- **Acceptance.** The loaders only do I/O and hierarchy mapping; T4 passes; examples unchanged visually.

### L2 · One LAS path — P1 · 0.1
- **Problem.** `LasAssetLoader` (Bevy `AssetLoader`, flat, outside the server budget; used by
  `las`, `viewer`, `texture`, `transmissive`) and `LasLoader<S>` (an `OctreeLoader` faking a
  single-node octree: it decodes the whole file in `load_initial_hierarchy` just for the AABB, then
  again in `load_chunk`; its root is never CPU-evicted, `eviction.rs:396`; only `gradient.rs` uses it).
- **Decision.** Keep `LasAssetLoader` (idiomatic: asset server, asset sources, web, hot reload).
  Remove `LasLoader<S>`; port `gradient.rs`. Document that `.copc.laz` should go through
  `CopcLoader` (several examples load COPC files flat today) and that large plain LAS files should
  be converted to COPC. A real streaming LAS loader is X2.
- **Acceptance.** One LAS loader type; `gradient` runs.

### L3 · Hierarchy builder helper — P2 · 0.1
`OctreeHierarchyBuilder::insert(parent: Option<BuilderNodeId>, index, params, data)` to remove the
root/child duplication (`copc/mod.rs:192-212`, `potree/mod.rs:355-382`).

### L4 · Lazy COPC hierarchy — P2 · later
Implement `load_sub_hierarchy` for COPC hierarchy pages (`copc/mod.rs:162`) so huge files don't
read the whole hierarchy up front.

---

## Phase 7 — Eviction and streaming polish (from the former `NEXT_STEPS.md`)

| ID | Item | Prio · Release |
|---|---|---|
| E1 | Warn when `point_budget * bytes_per_point > max_size` (bytes/point from the first decoded chunk); document the relation on both settings; lower default `point_budget` for `DirectionalLight` | P1 · 0.1 |
| E2 | Trim surplus GPU eviction victims (walk picked victims back and restore the ones not needed), `load_evict_chunk_meshes` | P2 · 0.2, only if flicker remains |
| E3 | Hysteresis in the visibility traversal: ordering-only bonus for previously visible nodes (`visibility/stack.rs`), exposed as a setting | P2 · 0.2 |
| E4 | Run `PointCloudServerSystems` after `CheckPointCloudNodesVisibility` (TODO at `server/mod.rs:78`); check it still runs before `AssetEventSystems` | P1 · 0.1 |
| E5 | Track byte totals inside `EvictionQueue`; remove `PointCloudServerTotalSize` / `PointCloudCpuServerTotalSize` (public API change) | P1 · 0.1 |
| E6 | A single eviction pass for GPU+CPU with one predicate; one `debug!` summary line per frame and budget | P2 · 0.2 · depends on E5 |

**Fixed (found while testing, `fix/batch-1`):** under a tight GPU budget (2 MiB on the lion), getting close made the
whole cloud vanish: `load_evict_chunk_meshes` GPU-evicted the root to upload a heavier child, which can't be drawn
without its parent. GPU eviction is now leaf-first (no victim with a GPU-resident child) and never takes an ancestor
of the chunk being uploaded. Covered by `tests/streaming.rs` (2 MiB: never hidden; 4 MiB: children still uploaded).

Each one is validated by T2 plus the manual `viewer` scenario with tight budgets (64 MiB GPU).
**Not planned: ranked admission of decodes.** `process_chunk_loads` (`src/server/task.rs`) only checks
"CPU total > `max_cpu_size`" before starting a decode; unlike eviction, it doesn't rank the request
against resident chunks. Ranking it would need a size estimate before decode (only the hierarchy's
point count is known), around 50 lines, and couples task dispatch to the eviction queue. The visible
flicker was not caused by this asymmetry (GPU-side logs explained it), so it's not worth it unless a
CPU-only load/evict loop shows up in practice.

---

## Phase 8 — Features

### P1 · Extra point attributes — P1 · 0.1 (classification + intensity) · depends on S6, L1
Custom `MeshVertexAttribute`s: classification (`Uint8`, packed), intensity (`Unorm16`), later return
number/number of returns, GPS time, point source id. Opt-in through `PointDecodeSettings::attributes`.
Also pack color as `Unorm8x4` (16 → 4 bytes/point) when the source is 8-bit. Shader defs
`VERTEX_CLASSIFICATION`, `VERTEX_INTENSITY`.

### P2 · Classification and attribute coloring in materials — P1 · 0.1 (Simple), 0.2 (Standard)
`ColorSource` on the material: `Rgb | Classification | Intensity | Elevation(gradient) | ReturnNumber`.
Classification palette as a 256×1 texture, defaulting to the ASPRS classes. A per-class visibility
mask (`[u32; 8]` uniform) discards points in the fragment shader (or vertex shader, by collapsing
them), which replaces load-time filtering without a reload. Load-time `FilterClassification` stays
for memory savings. Example: `examples/classification.rs` with a class toggle panel.

### LI1 · Light visibility abstraction — P1 · 0.2
- **Problem.** Point-cloud visibility and extraction only exist for `DirectionalLight`
  (`visibility/light.rs`, `render/extract.rs:276` with `Without<SpotLight>`,
  `material/prepare.rs:585` `prepare_cascade_view_settings_uniforms`). `specialize_shadows`
  (`render/light/mod.rs:108`) already matches `LightEntity::Point/Spot`, but nothing fills those views.
- **Proposal.** A generic "light view" layer: each light yields a list of `(retained view entity,
  frustum, LOD projection params)`; one traversal (`compute_visible_nodes_stack`) per light view
  feeds `PointCloudLoadTasks` and the per-view visible set; one extraction system fills
  `RenderShadowMapVisibleEntities` per subview. Move directional cascades onto it first, with no
  behavior change (protected by B1 and T3).

### LI2 · Spot light shadows — P1 · 0.2 · depends on LI1
Single perspective frustum; `VisibleMeshEntities` counterpart; view-settings uniform per spot view.

### LI3 · Point light shadows — P2 · 0.2 · depends on LI1
Six cubemap frusta (`CubemapVisibleEntities`); lower default point budget; share the traversal
across faces when possible.

### LI4 · Light budgets — P2 · 0.2
Per-light `PointCloudVisibilitySettings` defaults per light type; make sure the union of camera and
light cuts stays within the GPU budget (with E1); let users opt a light out of point-cloud shadows.

### MP1 · Multipass v2: MRT and custom depth — P1 · 0.2
- **Problem.** `PassParams` (`render/material/pass.rs:62`) has a single `PassOutput`
  (`TransientTarget{format}` or `MainColorTarget`) and only `depth_write_enabled`. The specializer
  builds `targets: vec![Some(color_target_state)]` (`render/multipass/specializer.rs:239`). There
  are no multiple render targets, no custom depth texture, format or compare function, and inputs
  address a pass, not a target.
- **Proposal.**
  - `PassParams.outputs: SmallVec<[PassTarget; 4]>` with
    `PassTarget { kind: Transient{format} | MainColor, blend, clear, write_mask }`.
  - `PassParams.depth: PassDepth { None, Main{write, compare}, Transient{format, write, compare, clear}, FromPass(idx) }`.
  - `PassInput { source_pass, target: TargetRef (Color(i) | Depth), … }`.
  - Per-target clear values (today hardcoded to `LinearRgba::NONE`, `multipass/prepare.rs:127`; OIT
    revealage must clear to 1). Textures keyed by `(pass, target)` instead of pass id
    (`multipass/components.rs:146`); node builds an attachment vector (today `[color_attachment]`,
    `multipass/mod.rs:1180`); specializer fills every `targets[i]` (today only `targets[0]`,
    `material/specializer.rs:128,147`, `multipass/specializer.rs:239`).
  - Depth: today every pass uses the main `ViewDepthStencilTexture` with `StoreOp::Store`
    (`multipass/mod.rs:1181`), compare fixed to `GreaterEqual` (`Always` for fullscreen), no depth
    input binding (which is why the "Depth" pass writes R16F/RG16F color), and pass depth writes leak
    into the main depth buffer. Add a `TextureSampleType::Depth` input with a depth-only aspect view.
  - Optional MSAA resolve targets (inputs are currently sampled as multisampled textures).
  - Pass placement: allow passes before the opaque pass and after the transparent pass (today chained
    between `main_opaque_pass_3d` and `main_transparent_pass_3d`, `multipass/mod.rs:233-292`); remove
    the const-generic `MaterialPassPlugin<M, N>` per-pass system limit (B10).
  - Cache the bind group layouts (TODOs at `multipass/prepare.rs:184`, `multipass/fullscreen.rs:134`).
- **Acceptance.** An existing EDL/x-ray material ported without visual change; a test material
  with 2 color targets and a custom depth.

### MP2 · Weighted blended OIT — P2 · 0.2 · depends on MP1
Approximate OIT material/mode: accumulation `Rgba16Float` (One/One) + revealage `R8Unorm`
(Zero/OneMinusSrc, cleared to 1) in one MRT geometry pass without depth write, then a fullscreen
composite pass. Example `examples/oit.rs`. (Workaround possible today with two geometry passes, at
double the geometry cost, and only once clear values are configurable.)

### MP3 · Deduplicate multipass and the main path — P2 · 0.2
Whatever D1 left: share pipeline construction between `render/multipass/` and `render/material/`;
merge the copy-pasted Geometry/Fullscreen branches of `material/prepare.rs:422-515`; move the
`StandardPasses` enum and the `prepare_pass` logic duplicated in `materials/standard/mod.rs` and
`materials/simple/mod.rs` into a shared "point cloud passes" helper (Depth / Attribute / EDL normalize /
X-ray).
Also resolve the specializer TODOs at `material/specializer.rs:107,110` (tail blending, MSAA + OIT).

### X1 · Material extension story — P2 · 0.2
`StandardPointCloudMaterial` (`materials/standard/mod.rs:47-189,422-640`) has exactly the shape of
`ExtendedMaterial<StandardMaterial, E>` (`Data = (StandardMaterial::Data, ExtKey)`), but hand-delegates
`AsBindGroup` and **reimplements Bevy's private `StandardMaterial::specialize`** (key → shader-def table,
cull mode, a copied private constant `STANDARD_MATERIAL_KEY_DEPTH_BIAS_SHIFT` at line 652) — a
maintenance risk at every Bevy upgrade. `ExtendedMaterial` can't be used as-is because it implements
Bevy's `Material`, not `PointCloudMaterial` (different specialize signature: two vertex layouts, splat
key, pass, view-settings key; `PassId`/`ViewSettings` associated types).
Steps, in order:
1. Call `<StandardMaterial as Material>::specialize` with a constructed `MaterialPipelineKey` to drop the
   copied def table and constant (check field visibility of `MaterialPipeline` first; if blocked, open an
   upstream PR to expose a `standard_material_shader_defs(key)` helper).
2. Add a local `PointCloudMaterialExtension` trait + `ExtendedPointCloudMaterial<B: PointCloudMaterial, E>`
   so users can add uniforms/shader hooks without forking the Standard material. (Implementing
   `PointCloudMaterial` for Bevy's `ExtendedMaterial<StandardMaterial, E>` is possible since the trait
   is local, but `MaterialExtension` cannot express passes or view settings.)
3. Document the decision in `book/src/user_guide/custom_materials.md`.

### X2 · Streaming LAS — P3 · later
A tiling `OctreeLoader` for plain LAS: an on-the-fly spatial index (or an offline conversion to COPC),
replacing the removed `LasLoader<S>`.

### X3 · Performance backlog — P3 · later
GPU culling for shadow passes (`light/phase.rs:217`); parallel cascade traversal
(`visibility/light.rs:177`); extract only changed or visible instances (`extract.rs:75,219-220`,
`prepare.rs:68`); cache per-node max scale (`check.rs:299`); avoid the sort in
`render_phase/batching.rs:63`; replace the slotmap at `render/resources.rs:45`.

### X4 · Clipping and view control — P3 · later
Spherical and cylindrical clipping shapes (`components.rs:169,175`); per-camera and per-light opt-out
of point-cloud checks (`check.rs:70`, `light.rs:84`); loading status exposed to users
(`server/mod.rs:299`, covered by `PointCloudStreamingState` in B2).

### X5 · EDL settings layout — P3 · later
Fixed-size neighbour array instead of `Vec<Vec4>` (`materials/mod.rs:88`).

---

## Appendix A — TODO disposition

| Disposition | TODOs |
|---|---|
| **Covered by an item** | `lib.rs:92`, `render/mod.rs:131` → A5 · `pointcloud.wesl:97`, `prepass.wesl:114` → S2 · `prepass.wesl:115` → B5 · `normalize.wesl:110`, `pbr_normalize.wesl:110` → S1 · `functions.wesl:222` → S5 · `simple/mod.rs:376`, `standard/mod.rs:433` → S5 · `pbr_prepass.wesl:145` → C1/S5 (delete) · `las.rs:93` → L2 · `las.rs:260`, `copc/mod.rs:236,292,301` → L1/P1 · `copc/mod.rs:162` → L4 · `server/mod.rs:78` → E4 · `multipass/prepare.rs:166,184`, `fullscreen.rs:134` → MP1 · `material/specializer.rs:107,110` → MP3 · `light/mod.rs:301`, `prepass/mod.rs:1267`, `draw.rs:161`, `render/mod.rs:248` → C2 · `light/phase.rs:217`, `light.rs:177`, `extract.rs:75,219`, `prepare.rs:68`, `check.rs:299`, `batching.rs:63`, `resources.rs:45` → X3 · `components.rs:169,175`, `check.rs:70`, `light.rs:84`, `server/mod.rs:299` → X4 · `materials/mod.rs:88` → X5 · `material/prepare.rs:369` → LI1 · `standard/mod.rs:203` → P2 |
| **Investigate as a bug (P1, new ticket each)** | `render/prepare.rs:650` (a child can be visible when its ancestors are not) · ~~`render/prepare.rs:160`~~ and ~~`render/mod.rs:201`~~ (done in B9: no leak, no double free; TODOs removed) · `material/specialization.rs:75,145` · `lib.rs:375` (mesh handle not ready yet) · `extract.rs:175` (default asset id) · `server/task.rs:214` (cleanup loaders) · `server/task.rs:530` (fallback when the plugin is missing) · `prepass/phase.rs:58` (batch per point cloud because of the uniform) · `material/prepare.rs:552` (`Changed` filter vs `RemovedComponents`) |
| **Answer, then delete** | `render/components.rs:70` · `pipeline.rs:246` · `prepass/mod.rs:688` · `material/mod.rs:384` · `light/mod.rs:546` · `check.rs:193` · `light.rs:270` · `simple.wesl:121`, `pbr.wesl:207` (already guarded by `WEIGHTED_SPLATS_ENABLED`) · `visibility/budget.rs:3` · `components.rs:217` |
| **Blocked upstream, keep with link** | `prepass/node.rs:253` (bevyengine/bevy#9710) · `render_phase/mod.rs:322` (gfx-rs/wgpu#7974) |

## Appendix B — API stability

Bevy breaks its API every release (about every 4 months), so "stable" can only mean **stable within
one Bevy version cycle**.

1. **0.1 — preview.** All 0.1 items done: every public item is documented and exported on purpose
   (no globs), the prelude is feature-correct, the AGENTS.md invariants are covered by e2e tests, git
   dependencies are replaced by published crates (`potree-rs`, the `copc` fork upstreamed or published).
   Breaking changes still expected.
2. **0.2 — shape-defining.** Lights (LI*) and multipass v2 (MP*) set the final shape of
   `PointCloudMaterial`, the pass API and light settings. This is the main remaining source of churn:
   do not announce stability before it.
3. **Stable (within the Bevy cycle).** Two consecutive releases with no breaking change to the
   user-facing surface (plugins, components, settings, `OctreeLoader`, `PointCloudMaterial`, pass API).
   From then on, breaking releases only follow Bevy upgrades, with a migration guide in the book.

Blockers for publishing on crates.io whatever the stability level: git dependencies
(`potree` from `rlamarche/potree-rs@main`, `copc-streaming` from `rlamarche/copc@feat/add-send`).
