# Data Preparation Pipeline

How point cloud data gets from the main world into the render world, and what is built from it before drawing.

## 1. Extraction

These systems run in `ExtractSchedule`.

- **`extract_pointcloud_instances`** fills `RenderPointCloudInstances` with one `RenderPointCloudInstance` per visible `PointCloud3d` (transforms, `Aabb`, splat settings, topology kind, ...).
- **`extract_pointcloud_chunk_instances`** fills `RenderPointCloudChunkInstances` with a `RenderPointCloudChunkInstance` per `PointCloudChunk3d`. It only looks at chunks whose component or asset changed.
- **`extract_lights_visible_point_cloud_chunks`** does the same job for directional lights, reading `CascadesVisiblePointCloudEntities` so shadow cascades know which chunks to draw. It runs before Bevy's `extract_lights`.
- **`update_render_octree_index`** keeps `RenderOctreeInstancesIndex` up to date, running after `extract_cameras`. Each visible `PointCloud3d` gets a stable, auto-incremented index; the index is released (and the prepared uniform dropped) when the component is removed.

## 2. Preparation

These systems run in the `Render` schedule.

### Visible entities

`prepare_point_cloud_visible_entities` and `prepare_shadow_map_point_cloud_visible_entities` reset the per-view `RenderVisiblePointCloudEntities` / `RenderShadowMapVisiblePointCloudEntities` for the new frame. `update_point_cloud_visible_entities` and `update_shadow_map_point_cloud_visible_entities` then apply the entities added to or removed from Bevy's `RenderVisibleEntities` (for `PointCloudChunk3d`), using the chunk instances extracted above.

### Visible nodes texture

`prepare_camera_visible_nodes_texture` (cameras) and `prepare_cascades_visible_nodes_texture` (directional light cascades) build a `VisibleNodesTexture` for each view. Shaders use it to navigate the octree of the visible nodes.

- **Layout:** an `Rgba8Uint` texture, `MAX_NODES` (2048) texels wide. There is one row per octree, the row being the index from `RenderOctreeInstancesIndex`, so the height is `max_index + 1`.
- **Texel:** a `VisibleOctreeNodeUniform` made of `children_mask` (u8), `offset` (u8, the node's point size offset, quantized) and `first_child_index` (u16, `u16::MAX` when the node has no visible child). A texel's column is the node's position in the view's sorted visible node list, which is why parents must come before their children.
- **Limits:** nodes past `MAX_NODES` in a given octree are ignored with a warning. The visibility pass enforces the same cap through `PointCloudPointBudget`.
- **Allocation:** the texture is recreated when the number of rows changes. With no visible octree, a shared `FallbackVisibleNodesTexture` is used instead. `mark_visible_nodes_texture_not_changed` clears the `has_changed` flag at the end of the frame so bind groups are only rebuilt when needed.

### Uniforms

`prepare_point_cloud_uniforms` builds a `PreparedPointCloudUniforms` entry per `PointCloud3d`, holding a `MeshUniform` and a `PointCloudUniform`. The latter carries the AABBs, spacing, transform, material binding slot, splat settings, and the octree index (`u32::MAX` for flat point clouds).

All chunks of a point cloud share this single uniform. A dedicated uniform per chunk would force a lot of rebinding during draw calls.

## Data flow

```mermaid
flowchart LR
    subgraph Main["Main World"]
        Root[PointCloud3d]
        Chunk[PointCloudChunk3d]
        Vis[VisibleEntities]
    end
    subgraph Render["Render World"]
        Index[RenderOctreeInstancesIndex]
        Inst[RenderPointCloudInstances]
        Instances[RenderPointCloudChunkInstances]
        Uniforms[PreparedPointCloudUniforms]
        Visible[RenderVisiblePointCloudEntities]
        Tex[VisibleNodesTexture]
    end
    Root -->|extract_pointcloud_instances| Inst
    Root -->|update_render_octree_index| Index
    Chunk -->|extract_pointcloud_chunk_instances| Instances
    Vis -->|update_point_cloud_visible_entities| Visible
    Instances --> Visible
    Inst -->|prepare_point_cloud_uniforms| Uniforms
    Index --> Uniforms
    Visible -->|prepare_camera_visible_nodes_texture| Tex
    Index --> Tex
```
