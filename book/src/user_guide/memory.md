# Memory & Streaming

Large octree point clouds are streamed: chunks are decoded on the CPU, uploaded to the GPU when visible, and evicted when budgets are exceeded. This page covers how to tune those budgets. For the mechanism behind them, see [Server & Eviction](../internals/server.md).

## Two budgets

- **GPU budget (`max_size`)**: how many bytes of chunk meshes may live on the GPU.
- **CPU budget (`max_cpu_size`)**: how many bytes of decoded chunk meshes may be kept in RAM.

The GPU upload clones from the CPU-resident mesh, so everything on the GPU is also in RAM. That is why `max_cpu_size` must be at least `max_size`. If it is smaller, it is clamped up to `max_size` and a warning is logged when the plugin is built.

## Settings

All of these live in `PointCloudServerSettings` (requires the `server` feature).

| Field | Default | Raise / lower when |
| --- | --- | --- |
| `max_size` | 512 MiB | Raise to keep more of the cloud on the GPU if you have VRAM to spare. Lower on constrained GPUs. |
| `max_cpu_size` | 1 GiB | Raise to cache more decoded chunks, which avoids reloading. Never below `max_size`. |
| `max_frame_upload_size` | `None` (no cap) | Set a byte cap if uploads cause frame-time spikes. The highest-priority chunk of a frame is exempt. |
| `max_concurrent_hierarchy_load_task` | 4 | Number of hierarchy loads in flight at once. |
| `max_concurrent_chunks_load_task` | 8 | Number of chunk loads in flight at once. |
| `eviction_weight_margin` | 0.25 | Raise if sibling chunks flicker. A resident chunk must be this fraction lighter than the candidate (25% by default) to be evicted. |
| `eviction_grace_period_ms` | 250 | Raise if chunks are evicted and reloaded after briefly leaving the visible set. A chunk must stay unseen this long before it counts as stale. |

## Symptoms

- **Frame stalls on camera moves:** set `max_frame_upload_size` to spread GPU uploads across frames.
- **Flickering between neighbouring chunks:** raise `eviction_weight_margin` and/or `eviction_grace_period_ms`.
- **Chunks popping in late:** the budgets may be too small for the view, so visible chunks keep evicting each other. Raise `max_size` and `max_cpu_size`, together. Loading throughput is set by the two `max_concurrent_*` fields.

## Applying the settings

Pass the settings to `PointCloudPlugin` when adding it. They are applied when the plugin builds, so the `max_cpu_size >= max_size` clamp applies to them:

```rust
use bevy::prelude::*;
use bevy_pointcloud::{PointCloudPlugin, PointCloudServerSettings};

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins(PointCloudPlugin {
            settings: PointCloudServerSettings {
                max_size: 256 * 1024 * 1024,
                max_cpu_size: 512 * 1024 * 1024,
                max_frame_upload_size: Some(32 * 1024 * 1024),
                ..default()
            },
            ..default()
        })
        .run();
}
```

The settings are also a public `Resource` (`ResMut<PointCloudServerSettings>`) if you need to change them later, but the clamp only runs at plugin build time, so keep `max_cpu_size >= max_size` yourself in that case.

## Rendering on demand

Apps using `WinitSettings::desktop_app()` only run a frame on input. The server makes streaming work there without any setup (default `winit` feature):

- a loading task wakes the event loop when it ends;
- redraws are requested while a frame can make progress (chunks to upload, chunks about to be evictable), then stop. A view that doesn't fit in the budgets doesn't keep the app busy;
- the app is also kept awake while render pipelines compile in the background, so a loaded cloud is always drawn.

With a custom runner, call `PointCloudServer::set_waker` with a function that makes your app run a frame, and handle Bevy's `RequestRedraw` messages.

The `PointCloudStreamingState` resource tells what is going on, for instance to show a loading indicator: `is_idle()`, `loads_in_flight`, `pending_loads`, `pending_uploads` and `blocked_by_budget`.

A hierarchy or a chunk that fails to load is retried after a delay: 0.5 s, doubled at each failure up to 30 s. The retry doesn't request a frame: in a reactive app, it waits for the next one.
