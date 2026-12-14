//! Orthophoto-like rendering of a Potree octree: orthographic camera, no tonemapping (raw
//! colors), billboard splats facing the camera from any view.
//!
//! Run with: `cargo run --example potree_orthophoto --features potree`
//!
//! Controls: pan (drag), zoom (wheel), `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use std::f32::consts::FRAC_PI_2;

use bevy::{
    camera::ScalingMode,
    camera_controller::pan_camera::{PanCamera, PanCameraPlugin},
    core_pipeline::tonemapping::Tonemapping,
    prelude::*,
};
use bevy_pointcloud::{
    potree::{PotreeAssetSource, PotreeLoader},
    prelude::*,
    render::SplatMeshes,
};

use crate::common::prelude::*;

/// Direction the orthographic camera looks from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Top,
    Front,
    Side,
}


fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .add_choice::<View>()
        .add_systems(Startup, (setup, setup_ui))
        .add_observer(on_select_view)
        .run();
}

fn setup(
    mut commands: Commands,
    mut materials: ResMut<Assets<SimplePointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
    splat_meshes: Res<SplatMeshes>,
) -> Result {
    commands.spawn((
        Camera3d::default(),
        Projection::Orthographic(OrthographicProjection {
            near: -10_000.0,
            far: 10_000.0,
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 30.0,
            },
            ..OrthographicProjection::default_3d()
        }),
        view_transform(View::Top),
        // No tonemapping: keep the raw colors of the points.
        Tonemapping::None,
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(10_000_000),
            ..default()
        },
        PanCamera::default(),
    ));

    // Potree data is Z-up.
    commands.spawn((
        Transform::from_rotation(Quat::from_rotation_x(-FRAC_PI_2)),
        Visibility::default(),
        children![(
            PointCloud3d(point_cloud_server.load::<PotreeLoader<_>>(
                PotreeAssetSource::<FileSource>::from_path("assets/potree/heidentor")?,
            )),
            // No culling: splats are seen from any side.
            PointCloudMaterial3d(materials.add(SimplePointCloudMaterial {
                cull_mode: None,
                ..default()
            })),
            // Quads always facing the camera, whatever the view.
            SplatSettings {
                splat: Some(splat_meshes.quad_mesh.clone()),
                point_size_mode: PointSizeMode::LocalSpace,
                point_size: 1.0,
                orientation: SplatOrientation::Billboard,
                ..default()
            },
            FrameOnLoad::CENTERED,
        )],
    ));

    Ok(())
}

fn view_transform(view: View) -> Transform {
    match view {
        View::Top => Transform::from_xyz(0.0, 100.0, 0.0).looking_at(Vec3::ZERO, Vec3::NEG_Z),
        View::Front => Transform::from_xyz(0.0, 0.0, 100.0).looking_at(Vec3::ZERO, Vec3::Y),
        View::Side => Transform::from_xyz(100.0, 0.0, 0.0).looking_at(Vec3::ZERO, Vec3::Y),
    }
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "Orthophoto",
        bsn_list! {
            @choice(
                "View",
                vec![("Top", View::Top), ("Front", View::Front), ("Side", View::Side)],
                View::Top,
            )
            --
            @checkbox("Round splats", false,
                |change: On<ValueChange<bool>>, mut splats: Query<&mut SplatSettings>| {
                    for mut splat in &mut splats {
                        splat.radius = change.value.then_some(0.5);
                    }
                }
            )
            --
            @slider("Point size", 0.2, 4.0, 1.0, 0.1, 1,
                |change: On<ValueChange<f32>>, mut splats: Query<&mut SplatSettings>| {
                    for mut splat in &mut splats {
                        splat.point_size = change.value;
                    }
                }
            )
        },
    ));
}

fn on_select_view(choice: On<Choice<View>>, mut cameras: Query<&mut Transform, With<PanCamera>>) {
    for mut transform in &mut cameras {
        *transform = view_transform(choice.0);
    }
}
