# Installation

This guide will walk you through adding `bevy_pointcloud` to your Bevy project.

## Prerequisites

Before starting, ensure you have a working Bevy setup. If you are new to Bevy or need to configure your system's graphics dependencies, please follow the official [Bevy Setup and Installation Guide](https://bevyengine.org/learn/quick-start/getting-started/setup/).

The crate is named `bevy_pointcloud`. It requires **Rust 1.95 or newer** (`rust-version = "1.95.0"`) and uses the 2024 edition.

## Compatibility Matrix

Because Bevy evolves rapidly, please ensure your project's Bevy version matches the plugin's target version:

| Bevy Version | `bevy_pointcloud` Version / Branch |
| :--- | :--- |
| **0.20** | `branch = "main"` (Development) |
| *To Be Announced* | `0.1.0` (Future crates.io release) |

## Adding the Dependency

Since the plugin is actively developed and not yet published on [crates.io](https://crates.io), you must pull it directly from the Git repository.

### Option 1: Using Cargo CLI (Recommended)

Run the following command in your project root to automatically add the Git dependency to your `Cargo.toml`:

```bash
cargo add bevy_pointcloud --git https://github.com/rlamarche/bevy_pointcloud --branch main
```

### Option 2: Manual `Cargo.toml` Editing

Open your `Cargo.toml` file and add `bevy_pointcloud` under the `[dependencies]` section:

```toml
[dependencies]
bevy_pointcloud = { git = "https://github.com/rlamarche/bevy_pointcloud", branch = "main" }
```

> 💡 **Note on Crates.io:** Once the plugin reaches a stable milestone, standard versioning will be available via `bevy_pointcloud = "0.1"`.

## Cargo Features

The default features are `las`, `server`, `file_source`, `http_source`, `multi_threaded` and `winit`. They cover most use cases. To pick a smaller set, set `default-features = false` and list the features you need:

```toml
bevy_pointcloud = { git = "https://github.com/rlamarche/bevy_pointcloud", branch = "main", default-features = false, features = ["server", "file_source", "potree"] }
```

| Feature | Description |
| :--- | :--- |
| `las` | LAS/LAZ loader (enables the `las` crate with `laz`) |
| `server` | Streaming octree server (`crossbeam-channel`, `priority-queue`) |
| `file_source` | Read data from the local filesystem (`async-fs`) |
| `http_source` | Read data over HTTP (`ehttp`) |
| `multi_threaded` | Enables Bevy's `multi_threaded` feature |
| `winit` | Wakes Bevy's winit event loop when a chunk is loaded, for apps that render on demand (`bevy_winit`, with X11 support on Linux) |
| `potree` | Potree loader (`potree` crate, async) |
| `potree_fs` | Potree loader with filesystem support (`potree/fs`) |
| `copc` | COPC loader (`copc-streaming`, `async-lock`) |
| `webgl2` | Enables Bevy's `webgl2` backend |
| `webgpu` | Enables Bevy's `webgpu` backend |
| `dev` | Enables Bevy's `dev` and `embedded_watcher` features |
| `trace` | Tracing support (no extra dependency) |
| `trace_tracy` | `trace` plus Bevy's `trace_tracy` (Tracy profiler) |
| `experimental_pbr_pcss` | Experimental PBR soft shadows (no extra dependency) |
| `pbr_light_textures` | PBR light textures (no extra dependency) |
| `shader_format_glsl` | GLSL shader format (no extra dependency) |

## Running the Examples

The repository's `examples/` directory contains sample apps, such as `minimal`, `las`, `potree` and `copc`. From a clone of the repository, run one with:

```bash
cargo run --example minimal --release
```

Examples using an optional loader declare it with `required-features`: add the matching `--features` (for instance `--features potree` for `potree`). See [Examples](../user_guide/examples.md).

## Performance Tip

Point clouds involve handling millions of vertices and heavy GPU data streaming. To avoid stuttering and low framerates during development, always run your project with optimizations enabled:

```bash
# Run with compiler optimizations
cargo run --release
```

If you want to keep fast compilation times for your own code but need full performance for dependencies (like Bevy and this plugin), add the following profile optimization to your `Cargo.toml`:

```toml
# Optimize dependencies even in dev mode
[profile.dev.package."*"]
opt-level = 3
```
