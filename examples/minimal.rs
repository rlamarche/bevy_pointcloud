//! The smallest point cloud app: a sphere mesh converted to a point cloud, rendered with a lit
//! material.
//!
//! Run with: `cargo run --example minimal`
//!
//! Controls: orbit (left), pan (right), zoom (wheel).

use bevy::{color::palettes::css::ORANGE_RED, prelude::*};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::prelude::*;

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
        ))
        .add_systems(Startup, setup)
        .run();
}

fn setup(
    mut commands: Commands,
    point_cloud_server: Res<PointCloudServer>,
    mut materials: ResMut<Assets<StandardPointCloudMaterial>>,
) -> Result {
    // Any Bevy mesh can be turned into a point cloud: each vertex becomes a point.
    let point_cloud =
        point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(0.5).mesh().ico(8)?);

    commands.spawn((
        PointCloud3d(point_cloud),
        // A `StandardMaterial` lit by Bevy's PBR lights.
        PointCloudMaterial3d(materials.add(StandardMaterial::from(Color::from(ORANGE_RED)))),
        // Splats are oriented along the vertex normals, sized in local units.
        SplatSettings {
            orientation: SplatOrientation::FaceNormal,
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.04,
            ..default()
        },
    ));

    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(1.0, 2.0, 1.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(1.5, 1.0, 1.5).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera::default(),
    ));

    Ok(())
}
