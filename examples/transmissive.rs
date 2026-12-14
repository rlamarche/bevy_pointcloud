//! Transmission (glass-like splats) and screen-space reflections with deferred rendering, next to
//! regular meshes for comparison.
//!
//! Run with: `cargo run --example transmissive` (needs `assets/pointclouds/lion_takanawa.copc.laz`)
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use std::f32::consts::PI;

use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    light::{atmosphere::ScatteringMedium, Atmosphere, AtmosphereEnvironmentMapLight, SunDisk},
    pbr::{
        AtmosphereSettings, DefaultOpaqueRendererMethod, ScreenSpaceReflections,
        ScreenSpaceTransmission,
    },
    post_process::bloom::Bloom,
    prelude::*,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::prelude::*;

use crate::common::prelude::*;

/// The transmissive point cloud material, edited from the panel.
#[derive(Resource)]
struct GlassMaterial(Handle<StandardPointCloudMaterial>);

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        // Screen-space reflections require deferred rendering
        .insert_resource(DefaultOpaqueRendererMethod::deferred())
        .add_systems(Startup, (setup, setup_ui))
        .run();
}

/// Edits the glass material from a slider.
fn edit_glass(
    edit: fn(&mut StandardPointCloudMaterial, f32),
) -> impl Fn(On<ValueChange<f32>>, Res<GlassMaterial>, ResMut<Assets<StandardPointCloudMaterial>>)
       + Clone
       + Send
       + Sync {
    move |change, glass, mut materials| {
        if let Some(mut material) = materials.get_mut(&glass.0) {
            edit(&mut material, change.value);
        }
    }
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "Transmission",
        bsn_list! {
            @section("Glass splats", true, bsn_list! {
                @slider("Transmission", 0.0, 1.0, 0.95, 0.01, 2,
                    edit_glass(|material, value| material.specular_transmission = value))
                --
                @slider("Thickness", 0.0, 2.0, 0.45, 0.01, 2,
                    edit_glass(|material, value| material.thickness = value))
                --
                @slider("IOR", 1.0, 2.5, 1.5, 0.01, 2,
                    edit_glass(|material, value| material.ior = value))
                --
                @slider("Roughness", 0.0, 1.0, 0.05, 0.01, 2,
                    edit_glass(|material, value| material.perceptual_roughness = value))
            })
            --
            @checkbox("Screen-space reflections", true,
                |change: On<ValueChange<bool>>,
                 cameras: Query<Entity, With<Camera3d>>,
                 mut commands: Commands| {
                    for camera in &cameras {
                        if change.value {
                            commands.entity(camera).insert(ScreenSpaceReflections {
                                min_perceptual_roughness: 0.0..0.0,
                                ..default()
                            });
                        } else {
                            commands.entity(camera).remove::<ScreenSpaceReflections>();
                        }
                    }
                }
            )
        },
    ));
}

fn setup(
    mut commands: Commands,
    mut scattering_mediums: ResMut<Assets<ScatteringMedium>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut std_materials: ResMut<Assets<StandardMaterial>>,
    mut pc_materials: ResMut<Assets<StandardPointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
    asset_server: Res<AssetServer>,
) -> Result<()> {
    // Physical atmosphere and directional sunlight for reflections, transmission, and shadows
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

    // Camera with screen-space transmission and screen-space reflections enabled
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 0.9, 2.8).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera::default(),
        Msaa::Off,
        AtmosphereSettings::default(),
        AtmosphereEnvironmentMapLight::default(),
        ScreenSpaceTransmission {
            steps: 3,
            ..default()
        },
        ScreenSpaceReflections {
            min_perceptual_roughness: 0.0..0.0,
            ..default()
        },
        Tonemapping::AcesFitted,
        Bloom::NATURAL,
        PointCloudViewSettings {
            render_modes: RenderModes::MULTIPASS,
            edl_enabled: true,
            ..default()
        },
    ));

    // Ground plane to receive shadows from the scene
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(12.0, 12.0))),
        MeshMaterial3d(std_materials.add(StandardMaterial {
            base_color: Color::srgb(0.45, 0.48, 0.52),
            perceptual_roughness: 0.75,
            metallic: 0.0,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.95, 0.0),
    ));

    // Main point cloud dataset
    let mut lion_material: StandardPointCloudMaterial = Color::srgba(0.95, 0.45, 0.25, 1.0).into();
    lion_material.perceptual_roughness = 0.08;
    lion_material.weighted_splats = true;

    let lion_handle = asset_server.load("pointclouds/lion_takanawa.copc.laz");

    commands
        .spawn((
            Transform::from_xyz(-1.0, 2.5, -1.0).with_rotation(Quat::from_rotation_y(PI)),
            Visibility::default(),
        ))
        .with_child((
            PointCloud3d(lion_handle),
            PointCloudMaterial3d(pc_materials.add(lion_material)),
            Transform::from_rotation(Quat::from_rotation_x(-PI / 2.0)),
            SplatSettings {
                orientation: SplatOrientation::Billboard,
                point_size_mode: PointSizeMode::LocalSpace,
                point_size: 0.025,
                radius: Some(0.5),
                ..default()
            },
        ));

    // Point cloud with spherical splats and a transmissive glass-like material
    let transmissive_pc_handle =
        point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(0.65).mesh().ico(5)?);

    let mut transmissive_pc_material: StandardPointCloudMaterial =
        Color::srgba(0.75, 0.92, 1.0, 1.0).into();
    transmissive_pc_material.cull_mode = None;
    transmissive_pc_material.double_sided = true;
    transmissive_pc_material.specular_transmission = 0.95;
    transmissive_pc_material.thickness = 0.45;
    transmissive_pc_material.ior = 1.5;
    transmissive_pc_material.perceptual_roughness = 0.05;

    let glass = pc_materials.add(transmissive_pc_material);
    commands.insert_resource(GlassMaterial(glass.clone()));
    commands.spawn((
        PointCloud3d(transmissive_pc_handle),
        PointCloudMaterial3d(glass),
        Transform::from_xyz(-0.9, -0.25, 0.95),
        SplatSettings {
            splat: Some(meshes.add(Sphere::new(1.0).mesh().uv(16, 10))),
            orientation: SplatOrientation::FaceNormal,
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.03,
            ..default()
        },
    ));

    // Transmissive glass sphere positioned in front for clear refraction comparison
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.42).mesh().uv(36, 20))),
        MeshMaterial3d(std_materials.add(StandardMaterial {
            base_color: Color::srgba(0.82, 0.95, 1.0, 1.0),
            specular_transmission: 0.98,
            thickness: 0.75,
            ior: 1.52,
            perceptual_roughness: 0.03,
            ..default()
        })),
        Transform::from_xyz(0.15, -0.45, 0.75),
    ));

    // Smooth metallic sphere to capture screen-space and environment reflections
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(1.0).mesh().uv(36, 20))),
        MeshMaterial3d(std_materials.add(StandardMaterial {
            base_color: Color::srgb(0.95, 0.96, 0.98),
            metallic: 1.0,
            perceptual_roughness: 0.02,
            reflectance: 1.0,
            ..default()
        })),
        Transform::from_xyz(2.0, 0.5, 0.15),
    ));

    Ok(())
}
