# Render Pipeline & Passes

This chapter covers what happens in the render world once materials are prepared (see [Materials Preparation](./materials_preparation.md)): queueing chunks into render phases, the draw commands, and the passes that consume those phases.

## Queueing chunks

`queue_material_meshes` (`src/render/material/queue.rs`) runs for every view. For each visible point cloud chunk it:

1. looks up the specialized pipeline in `SpecializedPointCloudMaterialPipelineCache` (using the parent point cloud entity, since chunks share their cloud's material),
2. resolves the material through `RenderPointCloudMaterialInstances`,
3. picks a phase from the material's `AlphaMode`.

| Alpha mode | Phase | Kind |
|---|---|---|
| `Opaque`, `AlphaToCoverage` | `Opaque3dChunk` | binned |
| `Mask(_)` | `AlphaMask3dChunk` | binned |
| `Blend`, `Premultiplied`, `Add`, `Multiply` | `Transparent3d` | sorted |
| transmissive materials | `Transmissive3d` | sorted |

Binned phases batch chunks by pipeline, material bind group and mesh slab. Chunks whose pipeline, mesh or material is not ready yet are stored in `PendingPointCloudMaterialQueues` and retried on the next frame.

## Draw commands

The forward draw functions are defined in `src/render/material/draw.rs`:

```mermaid
flowchart LR
    A[MySetItemPipeline] --> B["SetMeshViewBindGroup<0>"]
    B --> C["SetMeshViewBindingArrayBindGroup<1>"]
    C --> D["SetPointCloudBindGroup<2>"]
    D --> E["SetMaterialBindGroup<3>"]
    E --> F{Draw}
    F -->|binned phases| G[DrawPointCloudBatched]
    F -->|sorted phases| H[DrawPointCloudInstanced]
```

- `SetPointCloudBindGroup` binds the per-view point cloud bind group (`ViewPointCloudBindGroups`).
- `SetMaterialBindGroup` binds the material bind group allocated for the cloud's material.
- `DrawPointCloudInstanced` draws one chunk: the shape mesh (quad/splat) is vertex slot 0, the chunk's point data is the instance buffer.
- `DrawPointCloudBatched` does the same through indirect parameters (`multi_draw_indirect` / `multi_draw_indexed_indirect`), so a whole batch is one call.

## Passes

Chunks are rendered by their own systems, scheduled next to Bevy's `Core3d` passes (`src/render/mod.rs`):

```mermaid
flowchart LR
    SH[Shadow chunk passes<br/>early / late] --> PP[Chunk prepass<br/>early / late]
    PP --> DP[Chunk deferred prepass<br/>early / late]
    DP --> MO[Main opaque chunk pass]
    MO --> MT[Bevy transparent pass]
```

- **Forward** (`src/render/material`): `main_opaque_pass_3d_chunk` runs after Bevy's opaque pass and before the transparent one.
- **Prepass** (`src/render/prepass`): depth/normal/motion prepass for `Opaque3dChunkPrepass` and `AlphaMask3dChunkPrepass`, early and late, chained after Bevy's own prepasses. It uses `DrawPrepass` or `DrawDepthOnlyPrepass`.
- **Deferred** (`src/render/deferred`): `Opaque3dChunkDeferred` and `AlphaMask3dChunkDeferred` phases, with their own early/late chunk passes.
- **Shadows** (`src/render/light`): `ShadowChunk` phase, rendered per view and for shared (directional) shadow maps, early and late.
- **Multipass** (`src/render/multipass`): user-defined material passes (`PassKind::Geometry` or `PassKind::Fullscreen`), registered per material and pass index. Geometry passes use `DrawMultipass`; fullscreen passes are post-processing nodes and need no render phase.

Each pass keeps its own specialized pipeline cache and pending queue (for example `PendingPrepassMeshMaterialQueues`, `PendingShadowQueues`, `PendingMultipassMeshMaterialQueues`), mirroring the forward path above.
