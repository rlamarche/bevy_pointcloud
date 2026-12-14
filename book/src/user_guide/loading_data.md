# Loading Data

Point clouds are loaded through the `PointCloudServer` resource. Each format has an
`OctreeLoader` implementation; you pick one with a type parameter and hand it a *source*.
The call returns a `Handle<PointCloud>` immediately, and chunks stream in as the visibility
systems request them (see [Server & Eviction](../internals/server.md)).

```rust,ignore
let handle = point_cloud_server.load::<SomeLoader>(source);
// or, to tweak the loader settings:
let handle = point_cloud_server.load_with_settings::<SomeLoader>(source, |settings| { /* ... */ });
```

| Format | Cargo feature | Loader | Source | Settings |
|---|---|---|---|---|
| Potree | `potree` (`potree_fs` for local files) | `PotreeLoader<S>` | `PotreeAssetSource<S>` | `PotreeLoaderSettings` |
| COPC | `copc` | `CopcLoader<S>` | `S: ByteSource` | `CopcLoaderSettings` |
| LAS / LAZ | `las` (default) | `LasLoader<S>` | `S: ByteSource` | none |
| Mesh | none | `PointCloudMeshLoader` | `Mesh` | none |

## Potree

Enable `potree` (and `potree_fs` to read from disk). `PotreeAssetSource<FileSource>::from_path`
points at the dataset directory.

```rust,ignore
use bevy_pointcloud::{potree::{PotreeAssetSource, PotreeLoader}, prelude::*};

let handle = point_cloud_server.load::<PotreeLoader<_>>(
    PotreeAssetSource::<FileSource>::from_path("assets/potree/my_dataset")?,
);
```

`PotreeLoaderSettings` has a `filter_classification` field (`FilterClassification::None`,
`Include(set)` or `Exclude(set)`) to keep or drop points by class.

## COPC

Enable `copc`. The loader reads the hierarchy and chunks on demand through any byte source.

```rust,ignore
let handle = point_cloud_server.load_with_settings::<CopcLoader<_>>(
    FileSource::open("assets/pointclouds/my_cloud.copc.laz")?,
    |settings| settings.load_normals = true,
);
```

`CopcLoaderSettings` fields: `compute_offset`, `load_normals`, `load_colors`
(default `true`), `min_color` / `max_color` (colour range, default `0..65535`) and
`filter_classification`.

## LAS / LAZ

The `las` feature is on by default and exposes `LasLoader<S>` (re-exported in the prelude).
It loads the whole file as a single-node cloud and takes no settings on the server path.

```rust,ignore
let handle = point_cloud_server.load::<LasLoader<_>>(FileSource::open("assets/my_cloud.laz")?);
```

There is also a Bevy `AssetLoader` (`LasAssetLoader`) that goes through the `AssetServer`,
configured with `LasLoaderSettings` (`load_normals`, `load_colors`, `min_color`, `max_color`):

```rust,ignore
use bevy_pointcloud::{las::LasLoaderSettings, prelude::*};

let handle = asset_server
    .load_builder()
    .with_settings::<LasLoaderSettings>(|s| s.load_normals = true)
    .load::<PointCloud>("pointclouds/my_cloud.copc.laz");
```

## Mesh (procedural)

`PointCloudMeshLoader` turns any Bevy `Mesh` into a point cloud. It needs no feature.

```rust,ignore
let handle = point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(0.5).mesh().ico(8)?);
```

## Byte sources

Loaders for COPC, LAS and Potree are generic over a `ByteSource`, which provides async
range reads (`read_range`, `read_to_end`):

- `FileSource` (feature `file_source`, default): `FileSource::open(path)` for local files.
- `HttpSource` (feature `http_source`, default): `HttpSource::open(url)` for remote files.
  It issues HTTP `Range` requests, so the server must support them.

Switching from local to remote only changes the source; the loader call stays the same:

```rust,ignore
let handle = point_cloud_server.load::<CopcLoader<_>>(
    HttpSource::open("https://example.com/cloud.copc.laz")?,
);
```

To support another format or storage backend, see
[Writing a Custom Loader](./custom_loader.md).
