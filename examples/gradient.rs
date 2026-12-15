//! A color gradient (with intermediate color stops) applied along an axis of a LAS/COPC point
//! cloud, fitted to its bounds once they are known.
//!
//! Run with: `cargo run --example gradient` (needs `assets/pointclouds/lion_takanawa.copc.laz`)
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use bevy::{camera::primitives::Aabb, prelude::*};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{las::LasLoader, prelude::*, ColorStop};

use crate::common::prelude::*;

/// World-space axis of the gradient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn direction(self) -> Vec3 {
        match self {
            Self::X => Vec3::X,
            Self::Y => Vec3::Y,
            Self::Z => Vec3::Z,
        }
    }
}

/// Gradient parameters, as fractions of the cloud extent along the axis.
#[derive(Resource)]
struct Gradient {
    material: Handle<SimplePointCloudMaterial>,
    axis: Axis,
    start: f32,
    end: f32,
    terrain_stops: bool,
    /// World-space bounds of the cloud, once known.
    bounds: Option<(Vec3, Vec3)>,
}

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .add_choice::<Axis>()
        .add_systems(Startup, (setup, setup_ui))
        .add_systems(PostUpdate, store_bounds)
        .add_systems(Update, apply_gradient.run_if(resource_changed::<Gradient>))
        .add_observer(|choice: On<Choice<Axis>>, mut gradient: ResMut<Gradient>| {
            gradient.axis = choice.0;
        })
        .run();
}

fn setup(
    mut commands: Commands,
    mut materials: ResMut<Assets<SimplePointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
) -> Result {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(2.0, 0.5, 0.0).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera::default(),
    ));

    let material = materials.add(SimplePointCloudMaterial {
        base_color: Color::srgb(0.0, 0.2, 0.4),
        end_color: Some(Color::WHITE),
        ..default()
    });

    commands.spawn((
        PointCloud3d(point_cloud_server.load::<LasLoader<_>>(FileSource::open(
            "assets/pointclouds/lion_takanawa.copc.laz",
        )?)),
        PointCloudMaterial3d(material.clone()),
        SplatSettings {
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.025,
            radius: Some(0.5),
            ..default()
        },
        // LAS data is Z-up.
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
        FrameOnLoad::default(),
    ));

    commands.insert_resource(Gradient {
        material,
        axis: Axis::Y,
        start: 0.0,
        end: 1.0,
        terrain_stops: true,
        bounds: None,
    });

    Ok(())
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "Gradient",
        bsn_list! {
            @choice(
                "Axis",
                vec![("X", Axis::X), ("Y", Axis::Y), ("Z", Axis::Z)],
                Axis::Y,
            )
            --
            @slider("Start", 0.0, 1.0, 0.0, 0.01, 2,
                |change: On<ValueChange<f32>>, mut gradient: ResMut<Gradient>| {
                    gradient.start = change.value;
                }
            )
            --
            @slider("End", 0.0, 1.0, 1.0, 0.01, 2,
                |change: On<ValueChange<f32>>, mut gradient: ResMut<Gradient>| {
                    gradient.end = change.value;
                }
            )
            --
            @checkbox("Terrain color stops", true,
                |change: On<ValueChange<bool>>, mut gradient: ResMut<Gradient>| {
                    gradient.terrain_stops = change.value;
                }
            )
            --
            @hint("Start and end are fractions of the cloud extent along the axis.")
        },
    ));
}

fn store_bounds(
    clouds: Query<(&Aabb, &GlobalTransform), (With<PointCloud3d>, Added<Aabb>)>,
    mut gradient: ResMut<Gradient>,
) {
    for (aabb, global_transform) in &clouds {
        let affine = global_transform.affine();
        let a = Vec3::from(affine.transform_point3a(aabb.min()));
        let b = Vec3::from(affine.transform_point3a(aabb.max()));
        gradient.bounds = Some((a.min(b), a.max(b)));
    }
}

fn apply_gradient(
    gradient: Res<Gradient>,
    mut materials: ResMut<Assets<SimplePointCloudMaterial>>,
) {
    let Some((min, max)) = gradient.bounds else {
        return;
    };
    let Some(mut material) = materials.get_mut(&gradient.material) else {
        return;
    };
    let direction = gradient.axis.direction();
    let (low, high) = (min.dot(direction), max.dot(direction));
    material.gradient_direction = Some(direction);
    material.gradient_start = Some(low + (high - low) * gradient.start);
    material.gradient_end = Some(low + (high - low) * gradient.end);
    material.color_stops = if gradient.terrain_stops {
        terrain_color_stops()
    } else {
        Vec::new()
    };
}

/// Deep blue (`base_color`) to snow white (`end_color`) through a terrain palette.
fn terrain_color_stops() -> Vec<ColorStop> {
    [
        (0.15, Color::srgb(0.0, 0.5, 0.7)), // shallow water
        (0.30, Color::srgb(0.2, 0.6, 0.3)), // lowlands
        (0.45, Color::srgb(0.4, 0.7, 0.3)), // hills
        (0.60, Color::srgb(0.8, 0.8, 0.4)), // plateau
        (0.72, Color::srgb(0.6, 0.5, 0.3)), // mountain base
        (0.82, Color::srgb(0.4, 0.3, 0.2)), // high rock
        (0.90, Color::srgb(0.5, 0.5, 0.5)), // sub-alpine
        (0.95, Color::srgb(0.8, 0.8, 0.8)), // ice limits
    ]
    .into_iter()
    .map(|(point, color)| ColorStop { color, point })
    .collect()
}
