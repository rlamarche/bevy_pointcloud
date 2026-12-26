# LOD, Culling & Budgets

Point clouds are stored as an octree: the root node is a coarse overview and deeper nodes add detail. Every frame, for each active camera, the plugin walks the octree and decides which nodes to render. The algorithm itself is described in [Visibility Systems](../internals/visibility_systems.md); this page covers the knobs you can turn.

## What decides what is shown

For each camera, the walk keeps a node only if it passes all of these:

- **Frustum culling**: nodes outside the camera frustum are skipped.
- **Screen size**: each node gets a screen-space pixel radius. Nodes are prioritised by it, so the ones covering the most pixels are refined first. Nodes (other than the root) below `min_radius` are dropped.
- **Point budget**: nodes are added until their cumulative point count would exceed `point_budget`.
- **Maximum depth**: nodes deeper than `max_depth` are not shown, and the walk does not descend past it.
- **Node cap**: a hard limit of 2048 visible nodes per point cloud instance (see below).

Nodes that are visible but not yet in memory are queued for loading, see [Memory & Streaming](./memory.md).

## `PointCloudVisibilitySettings`

This component is attached to the **camera** (it is a required component of `Camera`, so you only add it to override the defaults). Directional lights get one as well, for shadow casting.

| Field | Type | Default | Effect |
|---|---|---|---|
| `min_radius` | `Option<f32>` | `Some(30.0)` | Minimum on-screen pixel radius for a node (except the root) to be shown. Lower values give more detail, at a higher cost. `None` disables the filter. |
| `point_budget` | `Option<usize>` | `Some(1_000_000)` | Maximum number of points selected per view. The default suits small devices (phones); raise it on desktop GPUs, up to 10 million or more. `None` means unlimited (still bounded by the node cap). |
| `max_depth` | `Option<u32>` | `None` | Deepest octree level that may be shown. `None` means no limit. |

```rust,ignore
use bevy::prelude::*;
use bevy_pointcloud::prelude::*;

commands.spawn((
    Camera3d::default(),
    PointCloudVisibilitySettings {
        min_radius: Some(20.0),
        point_budget: Some(5_000_000),
        ..default()
    },
));
```

## Opting a camera out

Add the `SkipPointCloudVisibility` marker component to a camera to stop the visibility check for it. Its visible set is then not recomputed, so no new nodes are selected or requested for that view. Inactive cameras (`Camera::is_active == false`) are skipped as well.

## Known limit: 2048 nodes per instance

`MAX_NODES` is 2048 (`src/render/prepare.rs`; the visibility budget uses the same value). It caps the number of nodes drawn for a single point cloud instance in a view, whatever `point_budget` says. If you raise the budget and see no extra detail, you have probably hit this cap.
