//! Physically based rendering of a streamed COPC file: lit material using the file normals,
//! atmosphere, day/night cycle, volumetric fog and SSAO. Vegetation is filtered out at load
//! time by classification.
//!
//! Run with: `cargo run --example pbr --features copc -- [file.copc.laz]`
//! (defaults to `assets/pointclouds/lion_takanawa_normals.copc.laz`)
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `Space`: animate the sun, `B`: node bounds,
//! `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    light::{
        atmosphere::ScatteringMedium, Atmosphere, AtmosphereEnvironmentMapLight,
        CascadeShadowConfigBuilder, SunDisk, VolumetricFog,
    },
    pbr::{AtmosphereSettings, ScreenSpaceAmbientOcclusion},
    platform::collections::HashSet,
    post_process::bloom::Bloom,
    prelude::*,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{prelude::*, ClassificationExt, CopcLoader, FilterClassification};
use las::point::Classification;

use crate::common::{prelude::*, stats::stats_section};

const DEFAULT_PATH: &str = "assets/pointclouds/lion_takanawa_normals.copc.laz";

#[derive(Resource)]
struct CloudMaterial(Handle<StandardPointCloudMaterial>);

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| DEFAULT_PATH.to_owned());

    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
            SunPlugin { active: true },
        ))
        .add_systems(
            Startup,
            (
                setup,
                move |commands: Commands,
                      materials: ResMut<Assets<StandardPointCloudMaterial>>,
                      server: Res<PointCloudServer>| {
                    load_point_cloud(&path, commands, materials, server)
                },
                setup_ui,
            ),
        )
        .run();
}

fn setup(mut commands: Commands, mut scattering_mediums: ResMut<Assets<ScatteringMedium>>) {
    commands.spawn(Atmosphere::earth(
        scattering_mediums.add(ScatteringMedium::earth(256, 256)),
    ));

    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(1.0, 1.0, 0.0).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera::default(),
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(10_000_000),
            ..default()
        },
        AtmosphereSettings::default(),
        Tonemapping::AcesFitted,
        Bloom::NATURAL,
        // The atmosphere drives reflections and ambient lighting.
        AtmosphereEnvironmentMapLight::default(),
        VolumetricFog {
            ambient_intensity: 0.0,
            ..default()
        },
        Msaa::Off,
        ScreenSpaceAmbientOcclusion::default(),
    ));

    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        SunDisk::EARTH,
        CascadeShadowConfigBuilder {
            num_cascades: 1,
            maximum_distance: 1000.0,
            first_cascade_far_bound: 10.0,
            ..default()
        }
        .build(),
        // Shadow casters use their own, smaller budget.
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(1_000_000),
            ..default()
        },
    ));
}

fn load_point_cloud(
    path: &str,
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardPointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
) -> Result {
    let point_cloud = point_cloud_server
        .load_with_settings::<CopcLoader<_>>(FileSource::open(path)?, |settings| {
            settings.load_normals = true;
            settings.filter_classification = FilterClassification::Exclude(HashSet::from([
                Classification::HighVegetation.as_u8(),
                Classification::LowVegetation.as_u8(),
            ]));
        });
    let material = materials.add(StandardMaterial {
        cull_mode: None,
        ..default()
    });
    commands.insert_resource(CloudMaterial(material.clone()));

    // LAS/COPC data is Z-up.
    commands.spawn((
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
        Visibility::default(),
        children![(
            PointCloud3d(point_cloud),
            PointCloudMaterial3d(material),
            SplatSettings {
                point_size_mode: PointSizeMode::LocalSpace,
                point_size: 1.0,
                orientation: SplatOrientation::FaceNormal,
                default_normal: Vec3::Z,
                ..default()
            },
            FrameOnLoad {
                recenter: Recenter::KeepAltitude,
            },
        )],
    ));

    Ok(())
}

fn setup_ui(mut commands: Commands, day_cycle: Res<DayCycle>) {
    commands.spawn_scene(panel(
        "PBR",
        bsn_list! {
            @sun_section(&day_cycle)
            --
            @section("Material", true, bsn_list! {
                @slider("Roughness", 0.0, 1.0, 0.5, 0.01, 2,
                    |change: On<ValueChange<f32>>,
                     material: Res<CloudMaterial>,
                     mut materials: ResMut<Assets<StandardPointCloudMaterial>>| {
                        if let Some(mut material) = materials.get_mut(&material.0) {
                            material.perceptual_roughness = change.value;
                        }
                    }
                )
                --
                @slider("Point size", 0.1, 4.0, 1.0, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut splats: Query<&mut SplatSettings>| {
                        for mut splat in &mut splats {
                            splat.point_size = change.value;
                        }
                    }
                )
            })
            --
            @section("Effects", true, bsn_list! {
                @checkbox("SSAO", true,
                    |change: On<ValueChange<bool>>, cameras: Query<Entity, With<Camera3d>>, mut commands: Commands| {
                        for camera in &cameras {
                            if change.value {
                                commands.entity(camera).insert(ScreenSpaceAmbientOcclusion::default());
                            } else {
                                commands.entity(camera).remove::<ScreenSpaceAmbientOcclusion>();
                            }
                        }
                    }
                )
                --
                @checkbox("Volumetric fog", true,
                    |change: On<ValueChange<bool>>, cameras: Query<Entity, With<Camera3d>>, mut commands: Commands| {
                        for camera in &cameras {
                            if change.value {
                                commands.entity(camera).insert(VolumetricFog {
                                    ambient_intensity: 0.0,
                                    ..default()
                                });
                            } else {
                                commands.entity(camera).remove::<VolumetricFog>();
                            }
                        }
                    }
                )
            })
            --
            @stats_section(false)
            --
            @hint("Space: animate the sun · B: node bounds · H: hide panel")
        },
    ));
}
