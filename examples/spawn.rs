//! Spawning and despawning point cloud instances at runtime. All instances share the same point
//! cloud asset and material.
//!
//! Run with: `cargo run --example spawn`
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `Space`: spawn, `Backspace`: despawn,
//! `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use bevy::{color::palettes::css::RED, prelude::*};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::prelude::*;

use crate::common::prelude::*;

/// Handles shared by every spawned instance.
#[derive(Resource)]
struct SpawnConfiguration {
    material: Handle<SimplePointCloudMaterial>,
    point_cloud: Handle<PointCloud>,
}

/// Number of instances, displayed in the panel.
#[derive(Component, Default, Clone)]
struct CountText;

/// Spawn or despawn one instance.
#[derive(Event, Clone, Copy)]
enum Instances {
    Spawn,
    Despawn,
}

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .add_systems(Startup, (setup, setup_ui))
        .add_systems(Update, (keyboard_input, update_count))
        .add_observer(on_instances)
        .run();
}

fn setup(
    mut commands: Commands,
    mut materials: ResMut<Assets<SimplePointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
    asset_server: Res<AssetServer>,
) -> Result {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(-6.0, 3.0, 4.0).looking_at(Vec3::new(0.0, 0.0, 3.0), Vec3::Y),
        PanOrbitCamera {
            focus: Vec3::new(0.0, 0.0, 3.0),
            ..default()
        },
    ));

    commands.insert_resource(SpawnConfiguration {
        material: materials.add(SimplePointCloudMaterial {
            base_color: RED.into(),
            base_color_texture: Some(asset_server.load("branding/bevy_icon.png")),
            ..default()
        }),
        point_cloud: point_cloud_server
            .load::<PointCloudMeshLoader>(Sphere::new(0.5).mesh().ico(16)?),
    });
    commands.trigger(Instances::Spawn);

    Ok(())
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "Spawn",
        bsn_list! {
            @dynamic_text() CountText
            --
            @row(bsn_list! {
                @button("Spawn", |_: On<Activate>, mut commands: Commands| {
                    commands.trigger(Instances::Spawn);
                })
                --
                @button("Despawn", |_: On<Activate>, mut commands: Commands| {
                    commands.trigger(Instances::Despawn);
                })
            })
            --
            @hint("Space: spawn · Backspace: despawn · H: hide panel")
        },
    ));
}

fn keyboard_input(keyboard: Res<ButtonInput<KeyCode>>, mut commands: Commands) {
    if keyboard.just_pressed(KeyCode::Space) {
        commands.trigger(Instances::Spawn);
    }
    if keyboard.just_pressed(KeyCode::Backspace) {
        commands.trigger(Instances::Despawn);
    }
}

fn on_instances(
    event: On<Instances>,
    configuration: Res<SpawnConfiguration>,
    instances: Query<Entity, With<PointCloud3d>>,
    mut commands: Commands,
) {
    let count = instances.iter().len();
    match *event {
        Instances::Spawn => {
            // Line them up along +Z.
            commands.spawn((
                PointCloud3d(configuration.point_cloud.clone()),
                PointCloudMaterial3d(configuration.material.clone()),
                SplatSettings {
                    point_size_mode: PointSizeMode::LocalSpace,
                    point_size: 0.02,
                    ..default()
                },
                Transform::from_xyz(0.0, 0.0, count as f32 * 1.2),
            ));
        }
        Instances::Despawn => {
            // Despawn the most recently spawned one.
            if let Some(entity) = instances.iter().max_by_key(|entity| entity.index()) {
                commands.entity(entity).despawn();
            }
        }
    }
}

fn update_count(
    instances: Query<(), With<PointCloud3d>>,
    mut texts: Query<&mut Text, With<CountText>>,
) {
    let value = format!("Instances: {}", instances.iter().len());
    for mut text in &mut texts {
        if text.0 != value {
            text.0 = value.clone();
        }
    }
}
