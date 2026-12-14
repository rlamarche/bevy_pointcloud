# Materials: Extraction & Pipeline Specialization

Point cloud materials follow the structure of Bevy's `Material` pipeline, with a custom
trait and a split vertex layout. This page covers how a material gets from the main world
to a specialized render pipeline. Source: `src/render/material/`.

## Registering a material

A material implements `PointCloudMaterial` (an `Asset + AsBindGroup`). Besides the usual
shader and `alpha_mode` hooks, it defines a `PassId` (extra passes), a `ViewSettings` type
(per-view settings) and an optional `specialize` hook. Each material type needs its own
`PointCloudMaterialPlugin<M>`; the shared infrastructure lives in `MaterialsPlugin`.

`PointCloudMaterialPlugin<M>` on the main app:

- extracts `PointCloudMaterial3d<M>` and `M::ViewSettings` components,
- registers `M` as an asset and adds the `EntitiesNeedingSpecialization<M>` resource,
- runs `check_entities_needing_specialization::<M>` in `PostUpdate`, after `AssetEventSystems`,
- runs `clear_entities_needing_specialization_removed::<M>` in `First`.

On the render app it adds the bind group allocator (`RenderStartup`) and the extraction
and preparation systems described below.

## Dirty tracking

`check_entities_needing_specialization::<M>` collects entities whose `PointCloud3d`,
`PointCloudMaterial3d<M>` or chunk data changed into `EntitiesNeedingSpecialization::changed`.
It reads `RemovedComponents` for the same components to fill `removed`.

During `ExtractSchedule`, two systems copy these lists into the render-world
`PointCloudDirtySpecializations` (as `changed_renderables` / `removed_renderables`):

- `extract_entities_needs_specialization::<M>` in `DirtySpecializationSystems::CheckForChanges`
- `extract_entities_that_need_specializations_removed::<M>` in `DirtySpecializationSystems::CheckForRemovals`

## Material instance extraction

`RenderPointCloudMaterialInstances` maps each main entity to its material `AssetId`, with the
tick of its last update.

- `extract_point_cloud_materials::<M>` (in `MaterialExtractionSystems`) inserts or removes
  entries for entities whose `ViewVisibility` or `PointCloudMaterial3d<M>` changed.
- `early_sweep_material_instances::<M>` handles `PointCloudMaterial3d<M>` removals.
- `late_sweep_material_instances` handles `PointCloud3d` removals, then bumps
  `current_change_tick`.

Both sweeps only delete an entry whose tick is not the current one. That way an entity
that swapped material A for material B in the same frame keeps its freshly extracted entry.
`free_removed_point_cloud_materials::<M>` also drops the per-view bind groups of entities
that lost their material.

## Pipeline key

Specialization is driven by `ErasedPointCloudMaterialPipelineKey`, the type-erased form of
`PointCloudMaterialPipelineKey<M>`:

```rust
pub struct PointCloudMaterialPipelineKey<M: PointCloudMaterial> {
    pub mesh_key: MeshPipelineKey,
    pub splat_key: SplatPipelineKey,
    pub bind_group_data: M::Data,
    pub pass: Option<M::PassId>,
    pub view_settings_key: <M::ViewSettings as ViewSettings>::Key,
}
```

The erased key also carries the material `TypeId`. `splat_key` comes from the point cloud's
splat settings and gets `IS_OCTREE` for octree topologies.

## Specialization

`specialize_point_cloud_materials` runs in `RenderSystems::Specialize` (after
`prepare_assets::<RenderMesh>`, `collect_meshes_for_gpu_building` and
`set_mesh_motion_vector_flags`). For each visible chunk it gathers the mesh, material
instance, splat mesh and view settings key, builds the key, and calls the material's
`base_specialize` function. Chunks whose inputs are not ready yet are put in
`PendingPointCloudMaterialQueues` and retried on a later frame. Resulting pipeline ids are
stored per view in `SpecializedPointCloudMaterialPipelineCache`.

Each material registers type-erased `base_specialize`, `prepass_specialize` and
`user_specialize::<M>` functions. The last one rebuilds the typed key and calls
`PointCloudMaterial::specialize`, so a material can edit the descriptor or return
`false` to skip a pass.

### Two vertex layouts

Specialization receives two layouts: `splat_layout` (the shape mesh of a single point, taken
from `PointCloudInstance::splat`) and `instance_layout` (the chunk mesh holding per-point
data). In `PointCloudPipeline::specialize` they become two vertex buffers: the shape
(position, normal, uv at locations 0-2) first, then the chunk data with
`VertexStepMode::Instance`.

```mermaid
flowchart LR
    A[check_entities_needing_specialization] --> B[extract_entities_*]
    B --> C[PointCloudDirtySpecializations]
    D[extract_point_cloud_materials] --> E[RenderPointCloudMaterialInstances]
    C --> F[specialize_point_cloud_materials]
    E --> F
    F --> G[SpecializedPointCloudMaterialPipelineCache]
```
