//! A lit point cloud under Bevy's physical atmosphere: sky, sun disk, environment reflections
//! and shadows on the ground.
//!
//! Run with: `cargo run --example atmosphere`
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `Space`: animate the sun, `H`: hide the
//! panel.

#![recursion_limit = "256"]

mod common;

use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    light::{atmosphere::ScatteringMedium, Atmosphere, AtmosphereEnvironmentMapLight, SunDisk},
    pbr::AtmosphereSettings,
    post_process::bloom::Bloom,
    prelude::*,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::prelude::*;

use crate::common::prelude::*;

#[derive(Resource)]
struct CloudMaterial(Handle<StandardPointCloudMaterial>);

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
            SunPlugin { active: false },
        ))
        // Low sun: rich scattering and long shadows.
        .insert_resource(DayCycle {
            progress: 0.28,
            ..default()
        })
        .add_systems(Startup, (setup, setup_ui))
        .run();
}

fn setup(
    mut commands: Commands,
    mut scattering_mediums: ResMut<Assets<ScatteringMedium>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard_materials: ResMut<Assets<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardPointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
) -> Result {
    commands.spawn(Atmosphere::earth(
        scattering_mediums.add(ScatteringMedium::earth(256, 256)),
    ));
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        SunDisk::EARTH,
    ));
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 1.8, 6.0).looking_at(Vec3::new(0.0, 0.75, 0.0), Vec3::Y),
        PanOrbitCamera {
            focus: Vec3::new(0.0, 0.6, 0.0),
            ..default()
        },
        AtmosphereSettings::default(),
        AtmosphereEnvironmentMapLight::default(),
        Tonemapping::AcesFitted,
        Bloom::NATURAL,
        PointCloudViewSettings {
            render_modes: RenderModes::MULTIPASS,
            ..default()
        },
    ));

    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(200.0, 200.0))),
        MeshMaterial3d(standard_materials.add(StandardMaterial {
            base_color: Color::srgb(0.35, 0.38, 0.35),
            perceptual_roughness: 0.85,
            reflectance: 0.25,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.5, 0.0),
    ));

    // Shiny material, so that the sky reflections are visible.
    let mut material = StandardPointCloudMaterial::from(Color::srgb(0.9, 0.3, 0.2));
    material.perceptual_roughness = 0.22;
    material.reflectance = 0.85;
    let material = materials.add(material);
    commands.insert_resource(CloudMaterial(material.clone()));

    commands.spawn((
        PointCloud3d(point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(0.8).mesh().ico(8)?)),
        PointCloudMaterial3d(material),
        Transform::from_xyz(0.0, 0.6, 0.0),
        SplatSettings {
            // Each point is drawn as a small sphere.
            splat: Some(meshes.add(Sphere::new(0.8).mesh().ico(8)?)),
            orientation: SplatOrientation::FaceNormal,
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.025,
            ..default()
        },
    ));

    Ok(())
}

fn setup_ui(mut commands: Commands, day_cycle: Res<DayCycle>) {
    commands.spawn_scene(panel(
        "Atmosphere",
        bsn_list! {
            @sun_section(&day_cycle)
            --
            @section("Material", true, bsn_list! {
                @slider("Roughness", 0.0, 1.0, 0.22, 0.01, 2,
                    |change: On<ValueChange<f32>>,
                     material: Res<CloudMaterial>,
                     mut materials: ResMut<Assets<StandardPointCloudMaterial>>| {
                        if let Some(mut material) = materials.get_mut(&material.0) {
                            material.perceptual_roughness = change.value;
                        }
                    }
                )
                --
                @slider("Reflectance", 0.0, 1.0, 0.85, 0.01, 2,
                    |change: On<ValueChange<f32>>,
                     material: Res<CloudMaterial>,
                     mut materials: ResMut<Assets<StandardPointCloudMaterial>>| {
                        if let Some(mut material) = materials.get_mut(&material.0) {
                            material.reflectance = change.value;
                        }
                    }
                )
                --
                @slider("Point size", 0.005, 0.08, 0.025, 0.005, 3,
                    |change: On<ValueChange<f32>>, mut splats: Query<&mut SplatSettings>| {
                        for mut splat in &mut splats {
                            splat.point_size = change.value;
                        }
                    }
                )
            })
            --
            @hint("Space: animate the sun · H: hide panel")
        },
    ));
}
