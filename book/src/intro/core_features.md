# Core Features

`bevy_pointcloud` handles data streaming and memory management, and leaves the look and behavior to you. Each feature below links to the page with the details.

- **Streamed octrees:** Implement the `OctreeLoader` trait to add a new format. See [Writing a Custom Loader](../user_guide/custom_loader.md).
- **Built-in formats:** Potree, COPC, LAS/LAZ and regular Bevy meshes. See [Loading Data](../user_guide/loading_data.md).
- **Local and remote sources:** Read from files or stream over HTTP range requests. See [Loading Data](../user_guide/loading_data.md).
- **Automatic node lifecycle:** Octree nodes are loaded and unloaded from camera visibility and your point budget. See [LOD, Culling & Budgets](../user_guide/lod_culling.md).
- **Memory budgets:** GPU and CPU budgets are configurable, and the least useful chunks are evicted when a budget is exceeded. See [Memory & Streaming](../user_guide/memory.md) and [Server & Eviction](../internals/server.md).
- **Two built-in materials:** A simple unlit one and a standard PBR-style one. See [Materials](../user_guide/materials.md).
- **Custom materials:** Override the vertex and fragment shaders, add your own uniforms and pipeline keys. See [Custom Materials](../user_guide/custom_materials.md).
- **Standard Bevy assets:** A point cloud is an asset, and its chunks are sub-assets. See [Concepts](../architecture_overview.md).
- **Shared instances:** Spawn the same point cloud many times with `Transform`. All instances share the same loaded chunks.
- **Bevy relations:** Chunk entities are spawned and despawned automatically. They are linked with `ChildOf` for the world hierarchy and `ChildChunkOf` between chunks.
- **Screen space error LOD:** Culling and LOD use screen space error, ranked globally across all instances. See [Visibility Systems](../internals/visibility_systems.md).
- **Adaptive point size:** The shader adapts point size to the LOD of neighboring chunks, for smooth transitions. See [Render Pipeline & Passes](../internals/render_pipeline.md).
- **Current limit:** At most 2048 visible nodes per point cloud instance. See [Performance Tuning](../user_guide/performance.md).
