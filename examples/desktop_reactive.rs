//! Streaming a COPC file or a Potree octree in an app that only renders on demand, like a desktop tool.
//!
//! With `WinitSettings::desktop_app()`, Bevy runs a frame only on input (or every 5 s). The point
//! cloud server wakes the app when a chunk is loaded and requests the frames it needs, so the cloud
//! refines completely without touching the mouse; then the frame counter stops.
//!
//! Run with: `cargo run --example desktop_reactive --features copc -- [file.copc.laz]`
//! (defaults to `assets/pointclouds/lion_takanawa.copc.laz`, which only has 9 nodes)
//!
//! With a deeper octree, from a Potree 2 directory:
//! `cargo run --example desktop_reactive --features copc,potree -- assets/potree/heidentor`
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `B`: node bounds, `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use bevy::{diagnostic::FrameCount, prelude::*, winit::WinitSettings};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{prelude::*, CopcLoader, PointCloudStreamingState};

use crate::common::prelude::*;

const DEFAULT_PATH: &str = "assets/pointclouds/lion_takanawa.copc.laz";

#[derive(Component, Default, Clone)]
struct StateText;

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_PATH.to_owned());

    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .insert_resource(WinitSettings::desktop_app())
        .add_systems(
            Startup,
            (
                move |commands: Commands,
                      materials: ResMut<Assets<SimplePointCloudMaterial>>,
                      server: Res<PointCloudServer>| {
                    setup(&path, commands, materials, server)
                },
                setup_ui,
            ),
        )
        .add_systems(Update, show_state)
        .add_systems(
            Update,
            log_state.run_if(resource_changed::<PointCloudStreamingState>),
        )
        .run();
}

fn setup(
    path: &str,
    mut commands: Commands,
    mut materials: ResMut<Assets<SimplePointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
) -> Result {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(1.0, 0.0, 0.0).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera {
            // Smoothing needs frames after the last input, which a reactive app doesn't run.
            orbit_smoothness: 0.0,
            pan_smoothness: 0.0,
            zoom_smoothness: 0.0,
            ..default()
        },
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            ..default()
        },
    ));

    commands.spawn((
        Name::new(path.to_owned()),
        PointCloud3d(load(path, &point_cloud_server)?),
        PointCloudMaterial3d(materials.add(SimplePointCloudMaterial::default())),
        SplatSettings {
            radius: Some(0.5),
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 1.0,
            ..default()
        },
        // LAS/COPC data is Z-up.
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
        FrameOnLoad {
            recenter: Recenter::KeepAltitude,
        },
    ));

    Ok(())
}

fn load(path: &str, server: &PointCloudServer) -> Result<Handle<PointCloud>> {
    #[cfg(feature = "potree")]
    if std::path::Path::new(path).is_dir() {
        use bevy_pointcloud::potree::{PotreeAssetSource, PotreeLoader};

        let source = PotreeAssetSource::<FileSource>::from_path(path)?;
        return Ok(server.load::<PotreeLoader<_>>(source));
    }
    Ok(server.load::<CopcLoader<_>>(FileSource::open(path)?))
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "Reactive app",
        bsn_list! {
            @section("Frames on demand", true, bsn_list! {
                @dynamic_text() StateText
                --
                @hint("The frame counter only moves on input, while streaming, and every 5 s.")
            })
            --
            @stats_section(true)
            --
            @hint("B: node bounds · H: hide panel")
        },
    ));
}

fn show_state(
    frame: Res<FrameCount>,
    state: Res<PointCloudStreamingState>,
    mut texts: Query<&mut Text, With<StateText>>,
) {
    for mut text in &mut texts {
        text.0 = format!(
            "Frame {} · {}",
            frame.0,
            if state.is_idle() { "idle" } else { "streaming" }
        );
    }
}

/// In the terminal, since the panel shows the state of the previous frame.
fn log_state(frame: Res<FrameCount>, state: Res<PointCloudStreamingState>) {
    info!("frame {}: {:?}", frame.0, *state);
}
