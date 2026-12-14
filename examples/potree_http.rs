//! Streaming a Potree 2 octree over HTTP (range requests), under a physical atmosphere with a
//! day/night cycle.
//!
//! Serve the repository root with a static server supporting HTTP range requests (for example
//! `npx http-server -p 8080` or `miniserve -p 8080 .`), then run:
//! `cargo run --example potree_http --features potree -- [url]`
//! (defaults to `http://localhost:8080/assets/potree/heidentor`)
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `Space`: animate the sun, `B`: node bounds,
//! `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    light::{atmosphere::ScatteringMedium, Atmosphere, AtmosphereEnvironmentMapLight, SunDisk},
    pbr::AtmosphereSettings,
    post_process::bloom::Bloom,
    prelude::*,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{
    potree::{PotreeAssetSource, PotreeLoader},
    prelude::*,
    HttpSource,
};

use crate::common::{prelude::*, stats::stats_section};

const DEFAULT_URL: &str = "http://localhost:8080/assets/potree/heidentor";

fn main() {
    let url = std::env::args().nth(1).unwrap_or_else(|| DEFAULT_URL.to_owned());

    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
            SunPlugin { active: false },
        ))
        .add_systems(
            Startup,
            (
                setup,
                move |commands: Commands,
                      meshes: ResMut<Assets<Mesh>>,
                      standard_materials: ResMut<Assets<StandardMaterial>>,
                      materials: ResMut<Assets<StandardPointCloudMaterial>>,
                      server: Res<PointCloudServer>| {
                    load_point_cloud(&url, commands, meshes, standard_materials, materials, server)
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
        Transform::from_xyz(20.0, 10.0, 20.0).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera::default(),
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(2_000_000),
            ..default()
        },
        AtmosphereSettings::default(),
        AtmosphereEnvironmentMapLight::default(),
        Tonemapping::AcesFitted,
        Bloom::NATURAL,
        Msaa::Off,
    ));
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        SunDisk::EARTH,
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(500_000),
            ..default()
        },
    ));
}

fn load_point_cloud(
    url: &str,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard_materials: ResMut<Assets<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardPointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
) -> Result {
    let point_cloud =
        point_cloud_server.load::<PotreeLoader<_>>(PotreeAssetSource::<HttpSource>::from_url(url)?);

    // Potree data is Z-up.
    commands.spawn((
        Transform::from_rotation(Quat::from_rotation_y(FRAC_PI_4)),
        Visibility::default(),
        children![(
            Transform::from_rotation(Quat::from_rotation_x(-FRAC_PI_2)),
            Visibility::default(),
            children![(
                PointCloud3d(point_cloud),
                PointCloudMaterial3d(materials.add(StandardMaterial::default())),
                SplatSettings {
                    point_size_mode: PointSizeMode::LocalSpace,
                    orientation: SplatOrientation::Billboard,
                    default_normal: Vec3::Z,
                    ..default()
                },
                FrameOnLoad {
                    recenter: Recenter::KeepAltitude,
                },
            )],
        )],
    ));

    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(150.0, 150.0))),
        MeshMaterial3d(standard_materials.add(StandardMaterial {
            perceptual_roughness: 0.8,
            ..default()
        })),
    ));

    Ok(())
}

fn setup_ui(mut commands: Commands, day_cycle: Res<DayCycle>) {
    commands.spawn_scene(panel(
        "Potree over HTTP",
        bsn_list! {
            @sun_section(&day_cycle)
            --
            @section("Level of detail", true, bsn_list! {
                @slider("Point budget (M)", 0.1, 10.0, 2.0, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudVisibilitySettings, With<Camera>>| {
                        if change.is_final {
                            for mut view in &mut views {
                                view.point_budget = Some((change.value * 1e6) as usize);
                            }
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
            @stats_section(true)
            --
            @hint("Space: animate the sun · B: node bounds · H: hide panel")
        },
    ));
}
