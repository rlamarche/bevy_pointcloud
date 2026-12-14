//! Streaming a COPC (Cloud Optimized Point Cloud) file through the point cloud server, with
//! level of detail and memory budgets.
//!
//! Run with: `cargo run --example copc --features copc -- [file.copc.laz]`
//! (defaults to `assets/pointclouds/lion_takanawa.copc.laz`)
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `B`: node bounds, `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use bevy::{camera::primitives::Aabb, prelude::*};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{prelude::*, ColorStop, CopcLoader};

use crate::common::{prelude::*, stats::stats_section};

const DEFAULT_PATH: &str = "assets/pointclouds/lion_takanawa.copc.laz";

/// How points are colored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coloring {
    /// Colors stored in the file.
    File,
    /// Elevation gradient fitted to the cloud bounds.
    Elevation,
}

#[derive(Resource)]
struct CloudMaterial {
    handle: Handle<SimplePointCloudMaterial>,
    /// World-space vertical extent of the cloud, once known.
    elevation: Option<(f32, f32)>,
    coloring: Coloring,
}

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| DEFAULT_PATH.to_owned());

    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .add_choice::<Coloring>()
        .add_systems(
            Startup,
            (
                move |commands: Commands,
                      materials: ResMut<Assets<SimplePointCloudMaterial>>,
                      server: Res<PointCloudServer>| setup(&path, commands, materials, server),
                setup_ui,
            ),
        )
        .add_systems(PostUpdate, store_elevation)
        .add_systems(Update, apply_coloring.run_if(resource_changed::<CloudMaterial>))
        .add_observer(|choice: On<Choice<Coloring>>, mut material: ResMut<CloudMaterial>| {
            material.coloring = choice.0;
        })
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
        PanOrbitCamera::default(),
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(10_000_000),
            ..default()
        },
        PointCloudViewSettings {
            render_modes: RenderModes::MULTIPASS,
            edl_enabled: true,
            ..default()
        },
    ));

    let point_cloud = point_cloud_server
        .load_with_settings::<CopcLoader<_>>(FileSource::open(path)?, |settings| {
            settings.load_normals = true;
        });
    let handle = materials.add(SimplePointCloudMaterial {
        weighted_splats: true,
        ..default()
    });

    commands.spawn((
        Name::new(path.to_owned()),
        PointCloud3d(point_cloud),
        PointCloudMaterial3d(handle.clone()),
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

    commands.insert_resource(CloudMaterial {
        handle,
        elevation: None,
        coloring: Coloring::File,
    });

    Ok(())
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "COPC",
        bsn_list! {
            @section("Rendering", true, bsn_list! {
                @choice(
                    "Colors",
                    vec![("File", Coloring::File), ("Elevation", Coloring::Elevation)],
                    Coloring::File,
                )
                --
                @slider("Point size", 0.1, 4.0, 1.0, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut splats: Query<&mut SplatSettings>| {
                        for mut splat in &mut splats {
                            splat.point_size = change.value;
                        }
                    }
                )
                --
                @checkbox("Eye Dome Lighting", true,
                    |change: On<ValueChange<bool>>, mut views: Query<&mut PointCloudViewSettings>| {
                        for mut view in &mut views {
                            view.edl_enabled = change.value;
                        }
                    }
                )
            })
            --
            @section("Level of detail", true, bsn_list! {
                @slider("Point budget (M)", 0.1, 30.0, 10.0, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudVisibilitySettings>| {
                        if change.is_final {
                            for mut view in &mut views {
                                view.point_budget = Some((change.value * 1e6) as usize);
                            }
                        }
                    }
                )
                --
                @slider("Min node size", 1.0, 300.0, 30.0, 1.0, 0,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudVisibilitySettings>| {
                        if change.is_final {
                            for mut view in &mut views {
                                view.min_radius = Some(change.value);
                            }
                        }
                    }
                )
            })
            --
            @stats_section(false)
            --
            @hint("B: node bounds · H: hide panel")
        },
    ));
}

fn store_elevation(
    clouds: Query<(&Aabb, &GlobalTransform), (With<PointCloud3d>, Added<Aabb>)>,
    mut material: ResMut<CloudMaterial>,
) {
    for (aabb, global_transform) in &clouds {
        let affine = global_transform.affine();
        let a = affine.transform_point3a(aabb.min()).y;
        let b = affine.transform_point3a(aabb.max()).y;
        material.elevation = Some((a.min(b), a.max(b)));
    }
}

fn apply_coloring(
    cloud_material: Res<CloudMaterial>,
    mut materials: ResMut<Assets<SimplePointCloudMaterial>>,
) {
    let Some(mut material) = materials.get_mut(&cloud_material.handle) else {
        return;
    };
    match (cloud_material.coloring, cloud_material.elevation) {
        (Coloring::Elevation, Some((low, high))) => {
            material.base_color = Color::srgb(0.0, 0.2, 0.4);
            material.end_color = Some(Color::WHITE);
            material.gradient_direction = Some(Vec3::Y);
            material.gradient_start = Some(low);
            material.gradient_end = Some(high);
            material.color_stops = [
                (0.15, Color::srgb(0.0, 0.5, 0.7)),
                (0.30, Color::srgb(0.2, 0.6, 0.3)),
                (0.50, Color::srgb(0.8, 0.8, 0.4)),
                (0.70, Color::srgb(0.6, 0.5, 0.3)),
                (0.90, Color::srgb(0.5, 0.5, 0.5)),
            ]
            .into_iter()
            .map(|(point, color)| ColorStop { color, point })
            .collect();
        }
        _ => {
            material.base_color = Color::WHITE;
            material.end_color = None;
            material.gradient_direction = None;
            material.color_stops.clear();
        }
    }
}
