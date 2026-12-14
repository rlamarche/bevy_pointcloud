# Writing a Custom Loader

Built-in formats are covered in [Loading Data](./loading_data.md). If your data lives in
another format, you implement `OctreeLoader`. The trait and its helpers are behind the
`server` cargo feature (enabled by default).

## What the loader does, and what it doesn't

The framework owns scheduling, priorities, CPU/GPU budgets and eviction (see
[Server & Eviction](../internals/server.md)). Your loader owns the domain logic:

* **Attribute selection:** load only the attributes you actually need, to avoid paying for unused data.
* **Attribute reconstruction:** compute missing attributes (normals, ambient occlusion, ...) with
  whatever algorithm or spatial structure fits.
* **On-the-fly octree generation:** build the hierarchy at runtime when the source is not already
  streamable.
* **Caching:** for remote data, keep fetched chunks on disk so they reload instantly.

## The `OctreeLoader` trait

| Item | Role |
|---|---|
| `type Source` | What you hand to the server (a path, a URL, a `Mesh`, ...). |
| `type Settings` | Per-load options. Must be `Default + Serialize + Deserialize`; use `()` if none. |
| `type Hierarchy` | Loader-private data attached to every node (see below). |
| `type Error` | Anything convertible into `BevyError`. |
| `from_source` | Async constructor: open the source and parse headers. |
| `load_metadata` | Optional. Returns `OctreeMetadata` (`point_count`, `aabb`, `spacing`, all optional). Always called before the initial hierarchy. |
| `load_initial_hierarchy` | Fills an `OctreeHierarchyBuilder` with the first nodes. |
| `load_sub_hierarchy` | Optional. Expands a `Proxy` node into its subtree (for formats with paged hierarchies). |
| `load_chunk` | Returns a `ChunkLoadResult` holding the node's `Mesh`, point size `offset` and `final_point_count`. |

Nodes are produced with `builder.insert_root(params, data)` and
`builder.insert_child(parent_id, child_index, params, data)`. `InsertNodeParams` carries the
`status` (`PointCloudNodeStatus::Proxy`, `Loading` or `Loaded`), the `point_count` and an optional `aabb`.
Use `Proxy` for a node whose children are not known yet; the framework will call
`load_sub_hierarchy` on it when needed.

### Node data

The `data` argument is stored on the node as `NodeData` and handed back to you as `&Self::Hierarchy`
in `load_chunk` and `load_sub_hierarchy`. Put there whatever lets you load that node later without
re-parsing anything: a byte offset and size, a file name, a page index. The framework never inspects it.

## Loading it

```rust,ignore
let handle = server.load::<MyLoader>(source);
// or, to tweak settings:
let handle = server.load_with_settings::<MyLoader>(source, |s| s.some_option = true);
```

Both take a `PointCloudServer` and return a `Handle<PointCloud>`; loading happens asynchronously
and chunks are streamed according to visibility.

## Reading bytes: `ByteSource`

Most formats need random access. `ByteSource` is an async trait with `read_range(offset, length)`,
`read_to_end(offset)`, `size()` and a batched `read_ranges`. Provided implementations:

* `FileSource::open(path)` (feature `file_source`)
* `HttpSource::open(url)` (feature `http_source`, uses HTTP range requests)
* `Vec<u8>` (in memory, handy for tests)

Make your loader generic over `S: ByteSource` (or `Source = S`) so the same code reads local and remote data.

## Skeleton

Modelled on `PointCloudMeshLoader`, the simplest built-in loader (one root node, one chunk):

```rust,ignore
use bevy::{camera::primitives::MeshAabb, mesh::Mesh};
use bevy_pointcloud::{
    ChunkLoadResult, InsertNodeParams, OctreeError, OctreeHierarchyBuilder, OctreeLoader,
    PointCloudNodeStatus,
};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum MyLoaderError {
    #[error("octree topology error: {0}")]
    Octree(#[from] OctreeError),
}

pub struct MyLoader {
    mesh: Mesh,
}

impl OctreeLoader for MyLoader {
    type Source = Mesh;
    type Settings = ();
    type Hierarchy = (); // per-node data; () when nothing is needed
    type Error = MyLoaderError;

    async fn from_source(source: Mesh, _settings: ()) -> Result<Self, Self::Error> {
        Ok(Self { mesh: source })
    }

    async fn load_initial_hierarchy(
        &self,
        builder: &mut OctreeHierarchyBuilder<Self::Hierarchy>,
    ) -> Result<(), Self::Error> {
        builder.insert_root(
            InsertNodeParams {
                status: PointCloudNodeStatus::Loaded,
                point_count: self.mesh.count_vertices(),
                aabb: self.mesh.get_aabb(),
            },
            (),
        )?;
        Ok(())
    }

    async fn load_chunk(&self, _node: &Self::Hierarchy) -> Result<ChunkLoadResult, Self::Error> {
        Ok(ChunkLoadResult {
            mesh: Some(self.mesh.clone()),
            offset: None,
            final_point_count: self.mesh.count_vertices(),
        })
    }
}
```

For a real octree format, replace `()` with a struct (offset, length, ...), insert children
with `insert_child`, and read each chunk in `load_chunk` through a `ByteSource`.
