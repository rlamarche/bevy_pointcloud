#![expect(missing_docs, reason = "Not all docs are written yet.")]

use std::f32::consts::PI;

use bevy::{
    camera_controller::free_camera::{FreeCamera, FreeCameraPlugin},
    core_pipeline::tonemapping::Tonemapping,
    light::{atmosphere::ScatteringMedium, Atmosphere, AtmosphereEnvironmentMapLight, SunDisk},
    pbr::{AtmosphereSettings, ScreenSpaceTransmission},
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
    mut std_materials: ResMut<Assets<StandardMaterial>>,
    mut pc_materials: ResMut<Assets<StandardPointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
) -> Result<()> {
    // Earth atmosphere and directional sunlight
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
        Transform::from_rotation(Quat::from_rotation_x(-PI / 4.0)),
    ));

    // Camera with atmosphere, bloom, and screen-space transmission enabled
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(2.5, 1.5, 2.5).looking_at(Vec3::ZERO, Vec3::Y),
        FreeCamera::default(),
        AtmosphereSettings::default(),
        AtmosphereEnvironmentMapLight::default(),
        ScreenSpaceTransmission::default(),
        Tonemapping::AcesFitted,
        Bloom::NATURAL,
        PointCloudViewSettings {
            render_modes: RenderModes::MULTIPASS,
            edl_enabled: true,
            ..default()
        },
    ));

    // Point cloud generated from a procedural mesh
    let point_cloud_handle =
        point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(0.8).mesh().ico(8)?);

    let mut pc_material: StandardPointCloudMaterial = Color::srgb(0.9, 0.3, 0.2).into();
    pc_material.cull_mode = None;
    pc_material.double_sided = true;

    commands.spawn((
        PointCloud3d(point_cloud_handle),
        PointCloudMaterial3d(pc_materials.add(pc_material)),
        SplatSettings {
            splat: Some(meshes.add(Cuboid::new(1.0, 1.0, 1.0))),
            orientation: SplatOrientation::FaceNormal,
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.025,
            ..default()
        },
    ));

    // Transmissive glass sphere to observe screen-space refraction against the point cloud
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.35).mesh().uv(32, 18))),
        MeshMaterial3d(std_materials.add(StandardMaterial {
            base_color: Color::srgba(0.85, 0.95, 1.0, 1.0),
            specular_transmission: 0.95,
            thickness: 0.5,
            ior: 1.5,
            perceptual_roughness: 0.05,
            ..default()
        })),
    ));

    Ok(())
}
