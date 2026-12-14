# Concepts

## Data model

```mermaid
flowchart LR
    PC[PointCloud] --> Oct[OctreeTopology]
    Oct --> N1[PointCloudNode]
    N1 -->|children| N1
    N1 -->|chunk_handle| Chunk[PointCloudChunk]
    Chunk --> Pts[(Points as Mesh vertices)]
```

### PointCloud

The `PointCloud` asset is the whole dataset. It holds:

- **`topology`**: a `PointCloudTopology`, either `Octree` (hierarchical, streamed) or `Flat` (a single chunk).
- **`spacing`**: `Option<f32>`, the point spacing.
- **`aabb`**: `Option<Aabb>`, the bounds of the whole cloud.

### Octree and nodes

An `OctreeTopology` is a **sparse octree**: a node only exists if its volume contains points. Nodes live in a `SlotMap` and are addressed by `NodeId`. Each node splits its volume into up to 8 equal cubic children.

The most important fields of a `PointCloudNode`:

- **`id`, `name`, `status`**: identity and load status (`PointCloudNodeStatus`).
- **`point_count`**: number of points in the node.
- **`parent_id`, `children: [NodeId; 8]`, `children_mask`**: tree links. The mask tells which of the 8 slots are populated.
- **`child_index`**: the node's slot in its parent, encoded as `(x * 4) + (y * 2) + z`.
- **`aabb`, `depth`**: bounds and depth (the root is at depth `0`).
- **`chunk_handle: Option<Handle<PointCloudChunk>>`**: the node's data, or `None` if it is not resident in CPU memory (see [Server & Eviction](./internals/server.md)).

Loader-specific data is kept in `data` (`NodeData`) and `offset`.

### PointCloudChunk

A chunk is the data payload of one node, stored as an asset:

- **`topology`, `point_count`**: where the chunk sits in the cloud and how many points it holds.
- **`mesh: Option<Mesh>`**: the CPU copy of the points, used to upload to the GPU.
- **`mesh_handle: Option<Handle<Mesh>>`**: the Bevy `Mesh` asset once uploaded.
- **`aabb`**, **`vertex_buffer_size`** (bytes): used for culling and for memory budgets.

### Points

Each point is one **vertex** of a Bevy `Mesh`. Position is required. Other attributes are optional: color, normal, or format-specific data such as LIDAR intensity and classification.

## Built on Bevy meshes and instancing

There is no separate rendering backend: the plugin adapts Bevy's mesh pipeline.

- **A chunk's GPU data is a standard Bevy `Mesh`**, so it benefits from Bevy's allocation and slab management.
- **Each point is drawn as an instance of a small splat mesh** (a camera-facing quad or triangle by default, or any mesh you provide). Because chunks are normal meshes, you can add normals and tangents per point and use them in shading.
- Bevy already batches identical meshes with identical materials. What this crate adds is control over **millions or billions of instances organized in chunks**, streamed through an octree, which plain mesh batching cannot handle.

## Components and assets

```mermaid
flowchart LR
    subgraph Assets
        PointCloud -->|nodes reference| PointCloudChunk
    end
    subgraph Components
        PointCloud3d -.->|requires| Transform
        PointCloudChunk3d -->|ChildOf| PointCloud3d
        PointCloudChunk3d -->|ChildChunkOf| PointCloudChunk3d
    end
    PointCloud3d -->|handle| PointCloud
    PointCloudChunk3d -->|handle| PointCloudChunk
```

- **`PointCloud3d(Handle<PointCloud>)`**: put it on one entity to spawn a point cloud. It requires `Transform` and `SplatSettings` (point size, splat shape, orientation, UV mapping).
- **`PointCloudMaterial3d<M>(Handle<M>)`**: selects the material, see [Materials](./user_guide/materials.md).
- **`PointCloudChunk3d(Handle<PointCloudChunk>)`**: marks an entity as a spawned chunk. You never add it yourself.

```rust
commands.spawn((
    PointCloud3d(point_cloud_handle),
    PointCloudMaterial3d(material_handle),
    Transform::default(),
));
```

### Entity hierarchy

Once the `PointCloud` asset is available, `spawn_point_cloud_chunks` walks the octree and spawns one entity per chunk that is already loaded. Further chunks are added as they stream in.

- The **root chunk is the `PointCloud3d` entity itself**: it receives `PointCloudChunk3d`, plus the `Aabb` and `Mesh3d` of the root.
- Every other chunk is a separate entity with **`ChildOf(point_cloud_entity)`**, so all chunks are direct children of the root and share its transform without deep nesting.
- Each non-root chunk also has **`ChildChunkOf(parent_chunk_entity)`**, a logical link to its parent chunk. Its target, `ChildrenChunks`, is declared with `linked_spawn`: despawning a chunk despawns its child chunks. This is why CPU eviction is leaf-first.

## Materials

Materials are regular Bevy assets, built on Bevy's material system and shareable between several point clouds. The built-in `SimplePointCloudMaterial` covers base color, textures and gradients. For the full list of options see [Materials](./user_guide/materials.md), and for your own shaders see [Custom Materials](./user_guide/custom_materials.md).

```mermaid
flowchart LR
    subgraph Assets
        PC1[Point Cloud 1]
        PC2[Point Cloud 2]
        Mat[Material]
    end
    subgraph Entities
        E1["PointCloud3d + PointCloudMaterial3d"]
        E2["PointCloud3d + PointCloudMaterial3d"]
    end
    E1 --> PC1
    E2 --> PC2
    E1 --> Mat
    E2 --> Mat
```

To load data see [Loading Data](./user_guide/loading_data.md). For how nodes get selected each frame see [Visibility Systems](./internals/visibility_systems.md).
