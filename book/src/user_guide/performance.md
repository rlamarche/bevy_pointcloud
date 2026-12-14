# Performance Tuning

A short checklist. Measure first (see [Observing](#observing)), then change one thing at a time.

## Build setup

- [ ] Run with `--release`. For fast debug builds, also optimise dependencies with `[profile.dev.package."*"] opt-level = 3` (see [Installation](../getting_started/installation.md)).
- [ ] Keep the `multi_threaded` feature enabled (it is in the default features). It forwards to `bevy/multi_threaded`.

## Levers

- [ ] **Detail per view**: lower `point_budget`, raise `min_radius`, or set `max_depth` on the camera's `PointCloudVisibilitySettings`. See [LOD, Culling & Budgets](./lod_culling.md).
- [ ] **GPU / CPU memory**: `max_size` and `max_cpu_size` in `PointCloudServerSettings`. `max_cpu_size` must be at least `max_size`. See [Memory & Streaming](./memory.md).
- [ ] **Upload spikes**: set `max_frame_upload_size` (`Option<usize>`, `None` by default) to spread GPU uploads over several frames. The highest-priority chunk of a frame is exempt from the cap. See [Memory & Streaming](./memory.md).
- [ ] **Loading throughput**: `max_concurrent_hierarchy_load_task` (default 4) and `max_concurrent_chunks_load_task` (default 8). Higher values load faster but put more pressure on I/O and CPU. See [Loading Data](./loading_data.md).
- [ ] **Flicker vs. churn**: `eviction_weight_margin` and `eviction_grace_period_ms` trade reactivity for stability. See [Server & Eviction](../internals/server.md).

## Observing

The plugin registers two Bevy diagnostics, both exposed as constants on `PointCloudVisiblityPlugin`:

| Constant | Path | Unit |
|---|---|---|
| `VISIBILITY_CHECK_TIME` | `pcl_octree_visibility_check` | ms |
| `BUDGET` | `pcl_octree_budget` | points |

Read them through `DiagnosticsStore`, or log them with Bevy's `LogDiagnosticsPlugin` (add `.filtered(...)` with these paths to limit the output).

```rust,ignore
use bevy::diagnostic::DiagnosticsStore;

fn print_diagnostics(diagnostics: Res<DiagnosticsStore>) {
    if let Some(ms) = diagnostics
        .get(&PointCloudVisiblityPlugin::VISIBILITY_CHECK_TIME)
        .and_then(|d| d.smoothed())
    {
        info!("visibility check: {ms:.2} ms");
    }
    if let Some(points) = diagnostics
        .get(&PointCloudVisiblityPlugin::BUDGET)
        .and_then(|d| d.value())
    {
        info!("selected points: {points}");
    }
}
```

For a full frame profile, enable the `trace` feature (span instrumentation), or `trace_tracy` (implies `trace` and `bevy/trace_tracy`) and connect the Tracy profiler.

## Known limits

- A single point cloud instance shows at most `MAX_NODES = 2048` nodes per view (`src/render/prepare.rs`), regardless of `point_budget`. See [LOD, Culling & Budgets](./lod_culling.md#known-limit-2048-nodes-per-instance).
- The visibility texture is `MAX_NODES` wide with one row per point cloud instance, so it grows with the number of instances. Many small instances are therefore costlier than one large one.
