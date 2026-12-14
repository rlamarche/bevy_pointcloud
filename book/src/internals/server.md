# Server & Eviction

`PointCloudServer` (in `src/server/`) owns everything between "a file on disk or behind HTTP" and "a mesh on the GPU". It spawns async load tasks on the `IoTaskPool`, receives their results through an internal channel, and keeps memory under the budgets set in `PointCloudServerSettings`. Which nodes are visible is decided elsewhere, see [Visibility Systems](./visibility_systems.md).

## Settings

`PointCloudServerPlugin` takes a `PointCloudServerSettings` and inserts it as a resource.

| Field | Meaning |
| --- | --- |
| `max_size` | GPU budget for chunk meshes, in bytes (default 512 MiB). |
| `max_cpu_size` | CPU budget for decoded `PointCloudChunk::mesh` payloads (default 1 GiB). |
| `max_frame_upload_size` | Optional per-frame GPU upload cap. The highest-priority chunk of a frame is exempt. |
| `max_concurrent_hierarchy_load_task` | Hierarchy loads in flight at once (default 4). |
| `max_concurrent_chunks_load_task` | Chunk loads in flight at once (default 8). |
| `eviction_weight_margin` | A resident chunk must weigh at least this fraction less than the candidate to be evicted (default `0.25`). |
| `eviction_grace_period_ms` | A chunk must stay unseen this long before it counts as stale (default 250). |

The last two exist purely against flicker: without them, two chunks of near-identical weight can keep swapping places from one frame to the next.

## Load flow

```mermaid
flowchart TD
    V[Visibility pass<br/>clears and refills PointCloudLoadTasks] --> P[process_point_cloud_load_tasks]
    P -->|within max_concurrent_*| T[Async task on IoTaskPool]
    T -->|InternalPointCloudEvent| E[handle_internal_point_cloud_events]
    E -->|ChunkLoaded| C[PointCloudChunk asset + entity<br/>mesh on CPU, mesh_handle None]
    C --> U[update_gpu_upload_and_evict_queues]
    U --> G[load_evict_chunk_meshes<br/>GPU upload / eviction]
    G --> X[evict_cpu_chunks<br/>CPU eviction]
```

`PointCloudLoadTasks` holds two heaps, one for hierarchy loads and one for chunk loads. The visibility pass clears and rebuilds them every time, since priorities depend on the camera. `process_point_cloud_load_tasks` runs after the visibility check and pops the highest-weight requests until the concurrency limits are hit. Chunk loads are skipped entirely while the CPU budget is exceeded.

Before dispatching a chunk load, `process_chunk_loads` rechecks that the node still has `chunk_handle == None` and that its parent chunk is still CPU-resident.

Results come back as `InternalPointCloudEvent` values (`Loaded`, `SubHierarchyLoaded`, `ChunkLoaded`, plus the `...Failed` variants). On `ChunkLoaded`, `handle_internal_point_cloud_events` creates the `PointCloudChunk`, stores its handle in `node.chunk_handle` and spawns the chunk entity, linked to its parent with `ChildChunkOf`. It also registers the chunk in `CpuEvictionQueue` right away, so a chunk whose node left the view during decoding is still counted and evictable. If the parent was CPU-evicted while the load was in flight, the new chunk is dropped and `chunk_handle` is reset.

## Upload and eviction

Each frame the `PointCloudServerSystems` set runs three systems in a chain:

1. `update_gpu_upload_and_evict_queues` refills `GpuUploadQueue` from visible chunks that have a mesh but no `mesh_handle`. It also records visible chunks in `GpuEvictionQueue` and `CpuEvictionQueue` (the octree root is never tracked for CPU eviction). It recomputes `PointCloudServerTotalSize` and `PointCloudCpuServerTotalSize`.
2. `load_evict_chunk_meshes` pops uploads by priority. If a chunk doesn't fit under `max_size`, it picks GPU victims that are clearly worse (see below). It evicts them only if that frees enough room, so a failed upload never hides chunks for nothing.
3. `evict_cpu_chunks` runs while the CPU total exceeds `max_cpu_size`. It drops chunks that pass `is_cpu_evictable`, resets `node.chunk_handle` to `None`, despawns the entity and removes the chunk asset.

"Clearly worse" (`is_clearly_worse`) means stale for at least `eviction_grace_period_ms`, or weighing less than the reference by more than `eviction_weight_margin`. For CPU eviction the reference is the highest pending load weight, so only staleness applies when nothing is waiting to load.

## Invariants

- `node.chunk_handle == None` means "not CPU-resident, reload on next visibility pass". CPU eviction must reset it, since this is the only signal the visibility check uses to re-queue a load.
- Parent before child: a chunk is only loaded or kept if its parent chunk is CPU-resident, both in the visibility check and in the `should_load` guard of `process_chunk_loads`.
- CPU eviction is leaf-first only. A chunk with a CPU-resident child is never evicted, because despawning it cascades through `ChildChunkOf`'s `linked_spawn` and would orphan live children.
- CPU eviction never touches a chunk queued in `GpuUploadQueue`. A GPU-resident chunk is only eligible once stale. GPU work always runs before CPU eviction in the chain.
- `max_cpu_size >= max_size`, because GPU upload clones from `chunk.mesh`. The plugin clamps a smaller value up and logs a `warn!` at build time.
