# Your First Point Cloud

This section guides you through a minimal example to render a point cloud using `bevy_pointcloud`. 

To make prototyping and testing seamless, the plugin provides a `PointCloudMeshLoader` capable of converting native Bevy geometric meshes into point clouds. This allows you to quickly verify your setup and experiment with materials using standard shapes (like spheres or cubes) before loading massive external Potree data structures.

## Minimal Working Example

Here is the complete source code required to initialize the engine, setup the camera, and spawn a procedural point cloud sphere:

```rust
use bevy::prelude::*;
use bevy_pointcloud::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        // Initializes the core rendering architecture for point clouds
        .add_plugins(PointCloudPlugin::default())
        .add_systems(Startup, (setup, load_point_cloud))
        .run();
}

fn setup(mut commands: Commands) {
    // Basic 3D camera setup looking towards the origin
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(1.0, 0.0, 0.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

fn load_point_cloud(
    mut materials: ResMut<Assets<SimplePointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
    mut commands: Commands,
) -> Result<()> {
    // 1. Generate a procedural mesh asset from Bevy and load it via the PointCloudServer
    let point_cloud_handle =
        point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(0.5).mesh().ico(16)?);

    // 2. Initialize a default instance of the point cloud material
    let material_handle = materials.add(SimplePointCloudMaterial::default());

    // 3. Spawn the point cloud entity with its spatial and material components
    commands.spawn((
        PointCloud3d(point_cloud_handle),
        PointCloudMaterial3d(material_handle),
    ));

    Ok(())
}
```

## What this does

- **`PointCloudPlugin`** registers the render pipelines, shaders and the `PointCloudServer`.
- **`PointCloudServer::load::<L>(source)`** returns a `Handle<PointCloud>`. Here `PointCloudMeshLoader` turns a Bevy `Mesh` into a point cloud, so the example needs no external file. Real datasets use the Potree, COPC or LAS loaders instead (see [Loading data](../user_guide/loading_data.md)).
- **`PointCloud3d`** holds the `Handle<PointCloud>`: *what* to render.
- **`PointCloudMaterial3d`** holds a material handle: *how* to render it. `SimplePointCloudMaterial` is the built-in default.

Chunk entities are spawned and despawned by the plugin; you only spawn the root entity.
