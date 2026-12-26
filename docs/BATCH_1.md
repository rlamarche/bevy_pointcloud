# Batch 1 — Fixes and safety net

First work batch taken from [`ROADMAP.md`](ROADMAP.md). Goal: fix the bugs users hit (shadows,
desktop apps, leaks, panics), make every feature combination build, and put CI in place so later
batches can't regress. **No large refactor**: every item is local and can be reviewed on its own.

Base: a new branch from `main` (e.g. `fix/batch-1`), with one commit per item and the roadmap ID in
the commit message (`fix(B1): …`).

## Progress

Merged in `main` (PR #23), except B2: moved to its own branch, `fix/b2-reactive`.

| Item | State | Proof | Commit |
|---|---|---|---|
| F1 | done | `cargo hack check --each-feature --lib` (19/19) | `3eb9189` |
| B1 | fixed: a light spawned after the cloud was drawn got its point cloud shadow one frame late (not visible at startup: frame 1 is black for everything) | `tests/shadows.rs::light_spawned_after_the_cloud_shadows_on_its_first_frame` | `86e5432`, `75caa21` + next |
| B7 | done (regression from the Bevy 0.20 migration) | `tests/oit.rs` fails without the fix | `85b3148` |
| B9 | done: 2 leaks fixed; the 3rd case (stale `ViewPointCloudBindGroups`) proven not to be a bug | `tests/leaks.rs` (21 → 1 entries after 20 cycles; replacement drawn; GPU state freed) | `d0034e6` + next |
| B10a | done | `tests/multipass.rs` (x-ray without multipass panicked) | `44befce` |
| — | **new bug fixed**: under a tight GPU budget the cloud vanished up close (root GPU-evicted for a child) | `tests/streaming.rs` (2 and 4 MiB) | `3af6147` |
| B4a | done, `load_colors` included | unit tests in `loader/las.rs` (normals at 12 extra bytes, alpha of colorless points, `load_colors`) | `7e12471` + next |
| F3a | done | clippy `-D warnings` on all targets | `92d694c` |
| C1a | done | builds, clippy, tests; `viewer`, `ssao`, `shadow_cascades`, `transparency` start without errors | `be0eb0a` |
| F2 | done: the 6 jobs are green on GitHub. Left: webgpu wasm check, `mdbook build`, README toolchain note | PR #23 checks | `0a776bd` |
| B2 | done: finished loads wake the event loop, redraws are requested only while a frame can make progress; failed loads are retried with a growing delay | `tests/reactive.rs`; `desktop_reactive`: complete and drawn after about 20 frames without input, then only the 5 s tick of `desktop_app` | `fix/b2-reactive` |

Wasm: the lib checks for `wasm32-unknown-unknown` (webgl2, stable); the full wasm build of the
viewer (`build_wasm.sh`) is not tested yet.

## Why these items

| Criterion | Items |
|---|---|
| Visible bugs in the main use cases | B1 (no shadows on a static scene), B2 (desktop/reactive stalls), B7 (OIT does nothing) |
| Unbounded memory growth while streaming | B9 |
| Panics reachable from the public API | B4 (subset), B10 (subset) |
| Required before anything else can be checked automatically | F1, F3 (subset), F2 |
| Large, risk-free cleanup | C1a (dead files and items only) |

Left for batch 2: F5 + T1/T2 (core plugin split and the headless test harness), then C1 (rest), C4,
D1, A5. They are larger and touch the plugin structure; batch 1 deliberately avoids them so it can
merge quickly.

---

## Order and parallelism

```
1. F1 ──► 2. F3a ──► 3. F2            (sequential, one agent; small)
4. B1, B2, B7, B9, B4a, B10a          (independent, parallel agents, after step 1)
5. C1a                                (last: deletes code, so it conflicts with nothing once 4 is merged)
```

---

## Items

### 1. F1 · Fix feature gating
- `cargo check --no-default-features` fails: `src/prelude.rs:2` imports server-only items;
  `src/visibility/check.rs:7`, `visibility/light.rs:31` and `visibility/mod.rs:29` import server items
  without a `cfg`; `server/byte_source/mod.rs:9` and `loader/potree/asset.rs:6` ignore
  `file_source`/`http_source`.
- Gate the load-request side of visibility behind `server`, and gate prelude entries and byte sources
  per feature.
- **Done when:** `cargo hack check --each-feature --lib` and `cargo check --no-default-features --lib` pass.

### 2. F3a · Clippy-clean examples
- Fix the ~10 clippy warnings in `examples/common` (clone on Copy, `#[allow]` → `#[expect]`, redundant
  closures, duplicate trait bounds, useless conversion).
- Remove `bug.log` and `imgui.ini` from the working tree, or add them to `.gitignore`. Decide whether
  `rust-toolchain.toml` (nightly) is committed or dropped (see F2).
- Out of scope: commented-out code removal (that comes with C1).
- **Done when:** `cargo clippy --all-targets --features potree,copc -- -D warnings` is clean.

### 3. F2 · Minimal CI
- GitHub Actions on push/PR: `cargo fmt --check`, the clippy command above, `cargo hack check
  --each-feature --lib`, `cargo test --lib --features server`, and `cargo check --target
  wasm32-unknown-unknown --features webgl2` on the lib.
- Use stable for build/clippy/tests; use nightly only for `fmt` if `rustfmt.toml` needs it.
- Cache with `Swatinem/rust-cache`. `mdbook` can wait.
- **Done when:** CI is green on the branch.

### 4a. B1 · Directional light extraction misses the first frame
- `extract_lights_visible_point_cloud_chunks` (`src/render/extract.rs:276`) is filtered on
  `Changed<…>`. When Bevy's `RenderShadowMapVisibleEntities` is not there yet (inserted by deferred
  commands in the same `ExtractSchedule`), the light is skipped with `continue` (around line 325) and,
  if static, never extracted again.
- Fix: remember skipped lights in a `Local<EntityHashSet>` and process them on later frames regardless
  of the change filter (a second query without the filter, restricted to that set). Remove an entity
  from the set once it has been extracted.
- **Done when:** `cargo run --example shadow_cascades --features potree` with a static camera and sun
  shows point-cloud shadows from startup. Note in the PR how this was checked.

### 4b. B2 · Reactive (desktop) mode
- Nothing wakes the event loop when a chunk finishes loading (`src/server/mod.rs:380`, results drained
  at `src/server/task.rs:187`), so with `WinitSettings::desktop_app()` streaming stops as soon as input
  stops.
- Fix, behind `bevy_winit` (already a bevy feature of the crate; add a crate feature `winit`, on by default):
  1. In the task result path (`send_event`), wake the loop: `EventLoopProxyWrapper` +
     `WinitUserEvent::WakeUp` (check the exact Bevy 0.20 API).
  2. A system in `Last` writes `RequestRedraw` while there is startable work: GPU upload queue not
     empty, load requests pending with free concurrency slots, pending root `Mesh3d` insertion. Do
     not request redraws just because tasks are in flight (step 1 covers that).
  3. Expose a small public `PointCloudStreamingState` resource (`is_idle()`, pending/in-flight counts).
- Add `examples/desktop_reactive.rs` (a COPC cloud + `WinitSettings::desktop_app()`).
- **Done when:** in that example the cloud fully refines with the mouse still, and CPU usage goes back
  to idle once converged.

### 4c. B7 · OIT never activates
- The OIT block in `src/render/material/specializer.rs:95-117` only runs inside the multipass branch,
  but the shaders only use OIT outside passes (`@if(!POINTCLOUD_PASS && MATERIAL_OIT_ENABLED)`,
  `materials/standard/pbr.wesl:176`, `materials/simple/simple.wesl:144`). Lines 129 and 155 also
  overwrite the OIT blend/depth-write settings.
- Fix: apply the OIT specialization in the non-pass branch, after the default blend/depth settings.
- **Done when:** in `examples/transparency.rs`, `MATERIAL_OIT_ENABLED` is set (log or RenderDoc) and
  overlapping clouds blend without sorting artifacts. Add an OIT on/off toggle to the example if cheap.

### 4d. B9 · Render-world leaks while streaming
- `RenderPointCloudChunkInstances` is inserted into (`src/render/extract.rs:271`) but never removed
  from; chunks despawned by eviction (`src/server/eviction.rs:511`) stay forever.
- `BinnedChunksRenderPhase::remove` (`src/render/render_phase/mod.rs:428-442`) leaves the empty outer
  `cached_entity_bin_keys` entry.
- `ViewPointCloudBindGroups` (`material/prepare.rs:664-682`) are only freed when `PointCloudMaterial3d`
  is removed (`material/extract.rs:182-197`): also rebuild them when `PointCloud3d` changes.
- Fix: remove instances for despawned chunks (main-world `RemovedComponents<PointCloudChunk3d>`
  extracted, or Bevy's render-entity cleanup); drop empty outer entries.
- **Done when:** with `examples/viewer.rs` and a tight GPU budget, orbiting for a few minutes keeps
  `RenderPointCloudChunkInstances.len()` and the bin-key map size bounded. Log them at `debug!` and
  paste the numbers in the PR.

### 4e. B4a · Loader panics and data bugs (subset of B4)
- `src/loader/las.rs:103` `point.unwrap()` → propagate the error.
- Extra-bytes normals: `extra_bytes > 12` → `>= 12` (`las.rs:258-264`, `copc/mod.rs:235`).
- Missing-color fallback alpha 0 in LAS (`las.rs:154,288`) → alpha 1, as COPC/Potree do (alpha 0
  points get discarded by the normalize pass).
- `src/server/task.rs:201` `panic!` on `InvalidGenerationError::Occupied` → `error!` and drop the result.
- Out of scope: `load_colors` cleanup and the shared decoder (L1).
- **Done when:** unit tests cover the normals threshold and color fallback where feasible; `las` and
  `copc` examples still render.

### 4f. B10a · Multipass panics (subset of B10)
- An input whose source pass has no transient texture hits `.unwrap()`
  (`src/render/multipass/prepare.rs:252-260`, `multipass/fullscreen.rs:187-195`). It is reachable with
  `render_modes = XRAY` without `MULTIPASS` (`materials/standard/mod.rs:279-290,336-338`, same in
  `materials/simple/mod.rs`) → either prepare the `Depth` pass whenever x-ray needs it, or skip the pass
  with a one-time `warn!`.
- `register_passes` accepts up to 10 passes but `add_pass_system` panics above 5
  (`multipass/mod.rs:274-291`) → make both limits equal and fail at plugin build time with a clear
  message.
- `PendingMultipassMeshMaterialQueues<M>` is shared by every pass and cleared by each
  (`multipass/mod.rs:635-637`) → key it by `(view, pass)`.
- **Done when:** the `viewer` example with only x-ray enabled no longer panics.

### 5. C1a · Delete provably dead code (subset of C1)
Only items with no runtime effect:
- Files: `src/render/multipass/multipass_bindings.rs` (not declared as a module),
  `src/render/prepass/prepass_bindings.rs` (2 uncalled functions),
  `src/render/prepass/prepass_bindings.wesl` (contains Rust; unregister it at `prepass/mod.rs:105`).
- Items: `PendingPointCloudPhaseItemQueues` (`render/resources.rs:27`, init `render/mod.rs:178`),
  `PassShader` (`material/pass.rs:50`), `MultiPassOpaqueDrawFunction` (`material/mod.rs:611`),
  `SetMeshBindGroup` (`render/draw.rs:63-242`), the two unregistered `extract_camera_previous_view_data`
  copies (`prepass/mod.rs:838`, `multipass/mod.rs:401`), meshlet commented blocks, `Meshlet*FragmentShader`
  labels (`material/mod.rs:592-599`), unused WESL functions (`count_bits_before`, `is_bit_set`,
  duplicate `count_one_bits_compat`) and the broken import at `render/functions.wesl:5`.
- Commented-out code in the files touched above.
- Out of scope: skin/morph, lightmaps, deferred, late passes, `MultipassPipeline` (they need the C1
  decisions and testing → batch 2).
- **Done when:** builds, clippy and tests pass; every example still starts (`cargo build --examples
  --features potree,copc`, then a quick run of `viewer`, `ssao`, `shadow_cascades`, `transparency`).

---

## Batch-level verification

```sh
cargo fmt --check
cargo clippy --all-targets --features potree,copc -- -D warnings
cargo hack check --each-feature --lib
RUSTFLAGS="-Awarnings" cargo test -q --lib --features server
cargo run --example shadow_cascades --features potree   # B1
cargo run --example desktop_reactive --features copc    # B2
cargo run --example transparency                       # B7
cargo run --example viewer --features copc              # B9, B10a
```

When the batch is merged, update `ROADMAP.md`: mark F1, F2, B1, B2, B7, B9 done; mark B4, B10, F3, C1
partially done, with what remains.

## Next batch (preview)
F5 (core/render plugin split) → T1/T2 (headless e2e tests of budgets and eviction) → A5 (opt-in
materials) → C1 rest + C4 (root `Mesh3d` removal). That batch builds the safety net needed before
the bigger refactors (D1, S*, L*).
