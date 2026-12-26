# bevy_pointcloud

## Module map

- `src/server/mod.rs` — plugin wiring; GPU/CPU memory budgets; upload/eviction systems entry point.
- `src/server/task.rs` — load-task priority queues, chunk decode dispatch, `ChunkLoaded` event handling.
- `src/server/resources.rs` — `GpuUploadQueue`/`GpuEvictionQueue`/`CpuEvictionQueue` priority queues.
- `src/server/eviction.rs` — `PointCloudServerTotalSize`/`PointCloudCpuServerTotalSize`, `cleanup_loaders`.
- `src/server/streaming_state.rs` — `PointCloudStreamingState`, redraw requests for reactive (desktop) apps.
- `src/server/octree_loader/` — `OctreeLoader` trait, hierarchy builder (off-thread `SlotMap`).
- `src/server/byte_source/` — `ByteSource` trait; `FileSource`/`HttpSource` async range reads.
- `src/point_cloud/mod.rs` — `PointCloud`/`PointCloudChunk` asset definitions.
- `src/point_cloud/topology/` — `OctreeTopology`, `PointCloudNode`, `NodeId` (slotmap-keyed).
- `src/loader/` — format loaders (Potree, LAS, COPC) implementing `OctreeLoader`.
- `src/visibility/check.rs` — `compute_visible_nodes_stack`, visibility-driven load queueing.
- `src/visibility/light.rs` — directional light cascade visibility (same check/update split).
- `src/visibility/budget.rs` — `PointCloudPointBudget`, `MAX_NODES` per-frame cap.
- `src/render/prepare.rs`, `extract.rs`, `camera.rs` — render-world extraction & pipeline specialization.
- `src/components.rs` — `ChildChunkOf`/`ChildrenChunks` entity relationship.
- `src/server/diagnostics.rs` — `PointCloudServerDiagnosticsPlugin` (residency/loads diagnostics).
- `examples/common/` — shared example code: Feathers settings panel/widgets (`ui.rs`), camera/UI
  mouse arbitration (`camera_input.rs`), framing, sun, node gizmos, streaming stats.

## Critical invariants

- `node.chunk_handle == None` means "not CPU-resident, reload on next visibility pass" — this is
  the only signal `compute_visible_nodes_stack` needs to re-queue a load; eviction must reset it.
- A chunk is only renderable if its parent chunk is already resident/uploaded (parent-before-child
  ordering), enforced both in visibility check and in `process_chunk_loads`'s `should_load` guard.
- CPU eviction is **leaf-first only**: never evict a chunk with a CPU-resident child — despawning a
  chunk entity cascades via `ChildChunkOf`'s `linked_spawn`, which would orphan live children.
- CPU eviction must never touch a chunk that is GPU-resident or queued in `GpuUploadQueue`; GPU
  upload/eviction always runs before CPU eviction in the same frame's system chain.
- `max_cpu_size >= max_size` always (GPU upload clones from `chunk.mesh`, so GPU residency is a
  subset of CPU residency) — violations are clamped up with a `warn!` at plugin build time and
  whenever `PointCloudServerSettings` changes (`server/diagnostics.rs::clamp_server_settings`).
- `PointCloudLoadTasks` heaps are fully cleared (`clear_point_cloud_load_tasks`) and rebuilt every
  frame by the camera pass then the directional light cascade pass (priorities are view-dependent)
  — not tracked incrementally. `process_point_cloud_load_tasks` runs after both passes.
- Redraws are requested only when a frame can make progress: a non-empty queue blocked by a budget
  must not request any, or a reactive app never goes idle. Finished loads wake the app (`send_event`).
- Camera and light visibility are both split in two: a traversal (`check_*`, queues loads) then an
  `update_*` pass resolving chunk entities/meshes (`resolve_visible_chunks`). The server's
  upload/eviction queues consume the union of camera and cascade visible nodes.

## Build & test

- Prefer: `RUSTFLAGS="-Awarnings" cargo check -q --message-format=short` (saves tokens).
- Server/loader code is behind the `server` feature: add `--features server` to check/test it.
- Tests: `RUSTFLAGS="-Awarnings" cargo test -q --lib --features server`.

## Workflow

- Think and run searches/greps in English; answer the user in French.
- If `docs/` contains architecture docs, check them before re-deriving design from source.
