//! Point size modes under perspective and orthographic projections, and with a non-uniform,
//! animated entity scale.
//!
//! Four spheres use the four [`PointSizeMode`]s. Switch the projection and enable the scale
//! animation to see which sizes follow the camera, the projection or the entity scale.
//!
//! Run with: `cargo run --example camera`
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `P`: projection, `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use std::f32::consts::TAU;

use bevy::{camera::ScalingMode, prelude::*};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::prelude::*;

use crate::common::prelude::*;

/// Projection of the camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProjectionKind {
    Perspective,
    Orthographic,
}

/// Whether the entity scale is animated.
#[derive(Resource, Default)]
struct AnimateScale(bool);

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .add_choice::<ProjectionKind>()
        .init_resource::<AnimateScale>()
        .add_systems(Startup, (setup, setup_ui))
        .add_systems(Update, (animate_scale, cycle_projection))
        .add_observer(on_select_projection)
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
        Transform::from_xyz(-5.0, 1.0, 0.0).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera::default(),
    ));

    let texture = asset_server.load("branding/bevy_icon.png");
    let point_cloud =
        point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(0.5).mesh().ico(16)?);

    let spheres = [
        (
            PointSizeMode::WorldSpace,
            0.02,
            Color::srgb(1.0, 0.3, 0.3),
            Vec3::new(0.0, -0.8, -0.8),
            "World space (m)",
        ),
        (
            PointSizeMode::LocalSpace,
            0.02,
            Color::srgb(0.3, 1.0, 0.3),
            Vec3::new(0.0, -0.8, 0.8),
            "Local space",
        ),
        (
            PointSizeMode::ScreenPixels,
            6.0,
            Color::srgb(0.3, 0.5, 1.0),
            Vec3::new(0.0, 0.8, -0.8),
            "Screen pixels",
        ),
        (
            PointSizeMode::ScreenPixelsLocal,
            6.0,
            Color::srgb(1.0, 1.0, 0.3),
            Vec3::new(0.0, 0.8, 0.8),
            "Screen pixels × scale",
        ),
    ];
    for (mode, size, color, position, name) in spheres {
        commands.spawn((
            Name::new(name),
            PointCloud3d(point_cloud.clone()),
            PointCloudMaterial3d(materials.add(SimplePointCloudMaterial {
                base_color: color,
                base_color_texture: Some(texture.clone()),
                ..default()
            })),
            SplatSettings {
                point_size_mode: mode,
                point_size: size,
                ..default()
            },
            Transform::from_translation(position),
        ));
    }

    Ok(())
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "Point size modes",
        bsn_list! {
            @hint("Bottom: world space (red), local space (green). \
                   Top: screen pixels (blue), screen pixels × scale (yellow).")
            --
            @choice(
                "Projection (P)",
                vec![
                    ("Perspective", ProjectionKind::Perspective),
                    ("Orthographic", ProjectionKind::Orthographic),
                ],
                ProjectionKind::Perspective,
            )
            --
            @checkbox("Animate entity scale", false,
                |change: On<ValueChange<bool>>, mut animate: ResMut<AnimateScale>| {
                    animate.0 = change.value;
                }
            )
            --
            @round_splats_checkbox::<()>(false)
            --
            @hint("P: projection · H: hide panel")
        },
    ));
}

fn animate_scale(
    animate: Res<AnimateScale>,
    time: Res<Time>,
    mut transforms: Query<&mut Transform, With<PointCloud3d>>,
) {
    let scale = if animate.0 {
        let t = time.elapsed_secs() * TAU;
        Vec3::new(
            1.0 + (t / 2.0).sin() / 2.0,
            1.0 + (t / 4.0).cos() / 2.0,
            1.0 + (t / 2.0).sin() / 2.0 + (t / 2.0).cos() / 4.0,
        )
    } else {
        Vec3::ONE
    };
    for mut transform in &mut transforms {
        if transform.scale != scale {
            transform.scale = scale;
        }
    }
}

fn cycle_projection(
    keyboard: Res<ButtonInput<KeyCode>>,
    cameras: Query<&Projection, With<Camera>>,
    mut commands: Commands,
) {
    if keyboard.just_pressed(KeyCode::KeyP)
        && let Ok(projection) = cameras.single()
    {
        commands.trigger(Choice(match projection {
            Projection::Perspective(_) => ProjectionKind::Orthographic,
            _ => ProjectionKind::Perspective,
        }));
    }
}

fn on_select_projection(
    choice: On<Choice<ProjectionKind>>,
    mut cameras: Query<&mut Projection, With<Camera>>,
) {
    for mut projection in &mut cameras {
        *projection = match choice.0 {
            ProjectionKind::Perspective => Projection::Perspective(default()),
            ProjectionKind::Orthographic => Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: 5.0,
                },
                ..OrthographicProjection::default_3d()
            }),
        };
    }
}
