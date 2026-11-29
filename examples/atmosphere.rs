#![expect(missing_docs, reason = "Not all docs are written yet.")]

use std::f32::consts::PI;

use bevy::{
    camera_controller::free_camera::{FreeCamera, FreeCameraPlugin},
    core_pipeline::tonemapping::Tonemapping,
    light::{atmosphere::ScatteringMedium, Atmosphere, AtmosphereEnvironmentMapLight, SunDisk},
    pbr::AtmosphereSettings,
    post_process::bloom::Bloom,
    prelude::*,
};
use bevy_pointcloud::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins(FreeCameraPlugin)
        .add_plugins(PointCloudPlugin::default())
        .add_systems(Startup, setup)
        .run();
}

fn setup(
    mut commands: Commands,
    mut scattering_mediums: ResMut<Assets<ScatteringMedium>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard_materials: ResMut<Assets<StandardMaterial>>,
    mut pc_materials: ResMut<Assets<StandardPointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
) -> Result<()> {
    // Earth atmosphere and low-angle directional sunlight with shadows enabled
    let earth_medium = scattering_mediums.add(ScatteringMedium::earth(256, 256));
    commands.spawn(Atmosphere::earth(earth_medium));

    commands.spawn((
        DirectionalLight {
            color: Color::WHITE,
            illuminance: light_consts::lux::AMBIENT_DAYLIGHT,
            shadow_maps_enabled: true,
            ..default()
        },
        SunDisk::EARTH,
        // Tilt the sun closer to the horizon for rich atmospheric scattering and long shadows
        Transform::from_rotation(Quat::from_rotation_x(-PI / 10.0)),
    ));

    // Position and aim the camera slightly upward so the horizon, sky, ground, and point cloud are all visible
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 1.8, 6.0).looking_at(Vec3::new(0.0, 0.75, 0.0), Vec3::Y),
        FreeCamera::default(),
        AtmosphereSettings::default(),
        AtmosphereEnvironmentMapLight::default(),
        Tonemapping::AcesFitted,
        Bloom::NATURAL,
        PointCloudViewSettings {
            render_modes: RenderModes::MULTIPASS,
            edl_enabled: false,
            ..default()
        },
    ));

    // Ground plane that receives shadows from the point cloud splats
    let ground_mesh = meshes.add(Plane3d::default().mesh().size(200.0, 200.0));
    let ground_material = standard_materials.add(StandardMaterial {
        base_color: Color::srgb(0.35, 0.38, 0.35),
        perceptual_roughness: 0.85,
        reflectance: 0.25,
        ..default()
    });

    commands.spawn((
        Mesh3d(ground_mesh),
        MeshMaterial3d(ground_material),
        Transform::from_xyz(0.0, -0.5, 0.0),
    ));

    // Point cloud generated from a procedural mesh
    let point_cloud_handle =
        point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(0.8).mesh().ico(8)?);

    // Increase reflectance and lower perceptual roughness so atmospheric environment reflections show clearly
    let mut pc_material: StandardPointCloudMaterial = Color::srgb(0.9, 0.3, 0.2).into();
    pc_material.perceptual_roughness = 0.22;
    pc_material.reflectance = 0.85;

    commands.spawn((
        PointCloud3d(point_cloud_handle),
        PointCloudMaterial3d(pc_materials.add(pc_material)),
        Transform::from_xyz(0.0, 0.6, 0.0),
        SplatSettings {
            // splat: Some(meshes.add(Cuboid::new(1.0, 1.0, 1.0))),
            splat: Some(meshes.add(Sphere::new(0.8).mesh().ico(8)?)),
            orientation: SplatOrientation::FaceNormal,
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.025,
            ..default()
        },
    ));

    Ok(())
}
