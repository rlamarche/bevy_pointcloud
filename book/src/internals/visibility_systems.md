# Visibility Systems

How the plugin decides, every frame, which octree nodes are drawn and which ones need to be loaded. Everything runs in `PostUpdate`, next to Bevy's own visibility systems.

## System sets

`PointCloudVisibilitySystems` has four sets:

| Set | Systems | Role |
| --- | --- | --- |
| `CalculateBounds` | none registered by this plugin | Placeholder variant. |
| `CheckPointCloudNodesVisibility` | `update_removed_point_clouds_visibility`, `check_point_cloud_nodes_visibility`, `update_point_clouds_visibility` (chained) | Select the visible nodes of each camera. |
| `UpdateViewVisibility` | `set_visible_point_cloud_chunk_visibility` | Publish the chunks to Bevy's visibility data. |
| `CheckLightVisibility` | `check_point_cloud_nodes_dir_lights_visibility` | Same selection for directional light cascades (shadows). |

```mermaid
flowchart TD
    CV["VisibilitySystems::CheckVisibility (Bevy)"] --> Check
    TP["TransformSystems::Propagate (Bevy)"] --> Check
    Check["CheckPointCloudNodesVisibility"] --> Update
    Server["PointCloudServerSystems"] --> Update
    Update["UpdateViewVisibility"] --> Light
    DL["check_dir_light_mesh_visibility (Bevy)"] --> Light
    Light["CheckLightVisibility"]
```

`CheckPointCloudNodesVisibility` runs after Bevy's `CheckVisibility` (so `VisibleEntities` already lists the visible `PointCloud3d`) and after transform propagation. `UpdateViewVisibility` runs after `PointCloudServerSystems`, so freshly loaded chunks are taken into account, and before `CheckLightVisibility` so shadows see the result.

## `CheckPointCloudNodesVisibility`

`check_point_cloud_nodes_visibility` loops over the active cameras. Each camera is configured by its `PointCloudVisibilitySettings`, and skipped entirely if it has the `SkipPointCloudVisibility` marker (its visible lists are then left as they were). It first clears `PointCloudLoadTasks`, then for each camera:

- Flat point clouds are added to `VisiblePointCloudFlatEntities` if their chunk exists.
- The root node of each octree is pushed on a priority `BinaryHeap` (reused between frames), weighted by its screen pixel radius from `compute_screen_pixel_radius`.
- `compute_visible_nodes_stack` pops nodes by decreasing weight across all point clouds of the view. For each node it:
  1. drops it if `ScreenPixelRadiusFilter` says it is too small (`min_radius`; the root is never filtered);
  2. frustum-culls it (sphere test, then AABB/OBB), skipping the test for children of a fully visible node;
  3. checks `PointCloudPointBudget` (`point_budget`, `max_depth`, and the `MAX_NODES` cap on nodes);
  4. if the chunk is not CPU-resident (`chunk_handle` is `None`), queues a load request in `PointCloudLoadTasks`: the hierarchy for `Proxy` nodes, the chunk for `Loaded` nodes that fit in the budget;
  5. otherwise adds it to the visible list, links it to its parent, and pushes its children.

The result goes into the camera's **`VisiblePointCloudOctreeEntities`** component (one entry per point cloud, with a `VisiblePointCloudNodeEntity` list where parents always come before children). The `PointCloudPointBudget` total is reported through the `pcl_octree_budget` diagnostic, and the pass duration through `pcl_octree_visibility_check`.

`update_point_clouds_visibility` then resolves each node to its chunk entity and mesh, and fills `GlobalVisiblePointCloudNodes` and `GlobalVisiblePointCloudChunks`. A node only gets a `mesh_asset_id` when its parent has one too, so a child is never rendered before its parent.

## `UpdateViewVisibility`

`set_visible_point_cloud_chunk_visibility` copies the chunk entities from `VisiblePointCloudFlatEntities` and `VisiblePointCloudOctreeEntities` into Bevy's `VisibleEntities` (under the `PointCloudChunk3d` type) and marks their `ViewVisibility` as visible. Octree nodes are only included once their mesh is ready. From there, extraction and queueing treat chunks like any other 3D object.

## `CheckLightVisibility`

`check_point_cloud_nodes_dir_lights_visibility` does the same selection per shadow cascade, using the cascade frusta of each `DirectionalLight`. Results are stored in `CascadesVisiblePointCloudEntities`, and the light uses its own `PointCloudVisibilitySettings`.
