//! Screen-space ambient occlusion on point clouds: cuboid splats next to a regular cube, and a
//! COPC file split in two clouds by classification (vegetation in green, the rest in red).
//!
//! Run with: `cargo run --example ssao --features copc -- [file.copc.laz]`
//! (defaults to `assets/pointclouds/lion_takanawa.copc.laz`, which has no vegetation class: use a
//! classified LiDAR file to see both clouds)
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use std::f32::consts::{FRAC_PI_2, PI};

use bevy::{
    color::palettes::css::{GREEN, RED},
    dev_tools::render_debug::{RenderDebugMode, RenderDebugOverlay},
    light::CascadeShadowConfigBuilder,
    pbr::{ScreenSpaceAmbientOcclusion, ScreenSpaceAmbientOcclusionQualityLevel},
    platform::collections::HashSet,
    prelude::*,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{prelude::*, ClassificationExt, CopcLoader, FilterClassification};
use las::point::Classification;

use crate::common::prelude::*;

const DEFAULT_PATH: &str = "assets/pointclouds/lion_takanawa.copc.laz";

/// SSAO quality (`Off` removes the component).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ssao {
    Off,
    Low,
    High,
    Ultra,
}

/// Render debug overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Overlay {
    Off,
    Depth,
    Normal,
}

/// The cloud recentered on load; the other one copies its transform.
#[derive(Component)]
struct Ground;

/// Follows the [`Ground`] cloud transform (both clouds come from the same file).
#[derive(Component)]
struct Vegetation;

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| DEFAULT_PATH.to_owned());

    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .add_choice::<Ssao>()
        .add_choice::<Overlay>()
        .insert_resource(GlobalAmbientLight {
            brightness: 1000.0,
            ..default()
        })
        .add_systems(
            Startup,
            (
                setup,
                move |commands: Commands,
                      materials: ResMut<Assets<StandardPointCloudMaterial>>,
                      server: Res<PointCloudServer>| {
                    load_copc(&path, commands, materials, server)
                },
                setup_ui,
            ),
        )
        .add_systems(Update, follow_ground)
        .add_observer(on_select_ssao)
        .add_observer(on_select_overlay)
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard_materials: ResMut<Assets<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardPointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
) -> Result {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(3.0, 2.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera::default(),
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(10_000_000),
            ..default()
        },
        Msaa::Off,
        ScreenSpaceAmbientOcclusion {
            quality_level: ScreenSpaceAmbientOcclusionQualityLevel::High,
            constant_object_thickness: 1000.0,
            ..default()
        },
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: light_consts::lux::OVERCAST_DAY,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_rotation(Quat::from_rotation_x(-PI / 4.0)),
        CascadeShadowConfigBuilder {
            first_cascade_far_bound: 1.0,
            maximum_distance: 1000.0,
            ..default()
        }
        .build(),
    ));

    let red = StandardMaterial {
        base_color: RED.into(),
        perceptual_roughness: 0.8,
        reflectance: 0.2,
        cull_mode: None,
        ..default()
    };
    // A sphere drawn with one cuboid per point, inside a regular cube mesh.
    commands.spawn((
        PointCloud3d(point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(1.0).mesh().ico(8)?)),
        PointCloudMaterial3d(materials.add(StandardPointCloudMaterial {
            material: red.clone(),
            weighted_splats: false,
            ..default()
        })),
        SplatSettings {
            splat: Some(meshes.add(Cuboid::new(1.0, 1.0, 1.0))),
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.05,
            orientation: SplatOrientation::FaceNormal,
            default_normal: Vec3::Z,
            ..default()
        },
    ));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(1.0, 1.0, 1.0))),
        MeshMaterial3d(standard_materials.add(red)),
    ));

    Ok(())
}

fn load_copc(
    path: &str,
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardPointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
) -> Result {
    let vegetation = HashSet::from([
        Classification::HighVegetation.as_u8(),
        Classification::LowVegetation.as_u8(),
    ]);
    let filtered = |filter: FilterClassification| -> Result<Handle<PointCloud>> {
        Ok(point_cloud_server
            .load_with_settings::<CopcLoader<_>>(FileSource::open(path)?, move |settings| {
                settings.filter_classification = filter.clone();
            }))
    };
    let material = |color: Srgba| StandardPointCloudMaterial {
        material: StandardMaterial {
            base_color: color.into(),
            perceptual_roughness: 0.8,
            reflectance: 0.2,
            ..default()
        },
        weighted_splats: false,
        ..default()
    };
    let splat = SplatSettings {
        point_size_mode: PointSizeMode::LocalSpace,
        point_size: 1.0,
        radius: Some(0.5),
        orientation: SplatOrientation::Billboard,
        ..default()
    };

    // LAS/COPC data is Z-up.
    commands.spawn((
        Transform::from_rotation(Quat::from_rotation_x(-FRAC_PI_2)),
        Visibility::default(),
        children![
            (
                Ground,
                PointCloud3d(filtered(FilterClassification::Exclude(vegetation.clone()))?),
                PointCloudMaterial3d(materials.add(material(RED))),
                splat.clone(),
                FrameOnLoad {
                    recenter: Recenter::KeepAltitude,
                },
            ),
            (
                Vegetation,
                PointCloud3d(filtered(FilterClassification::Include(vegetation))?),
                PointCloudMaterial3d(materials.add(material(GREEN))),
                splat,
            ),
        ],
    ));

    Ok(())
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "SSAO",
        bsn_list! {
            @choice(
                "Ambient occlusion",
                vec![("Off", Ssao::Off), ("Low", Ssao::Low), ("High", Ssao::High), ("Ultra", Ssao::Ultra)],
                Ssao::High,
            )
            --
            @choice(
                "Debug overlay",
                vec![("Off", Overlay::Off), ("Depth", Overlay::Depth), ("Normals", Overlay::Normal)],
                Overlay::Off,
            )
            --
            @slider("Point size", 0.1, 4.0, 1.0, 0.1, 1,
                |change: On<ValueChange<f32>>, mut splats: Query<&mut SplatSettings, Or<(With<Ground>, With<Vegetation>)>>| {
                    for mut splat in &mut splats {
                        splat.point_size = change.value;
                    }
                }
            )
            --
            @hint("Ground (red) and vegetation (green) are two clouds loaded from the same file \
                   with a classification filter.")
        },
    ));
}

fn follow_ground(
    ground: Query<&Transform, (With<Ground>, Changed<Transform>)>,
    mut vegetation: Query<&mut Transform, (With<Vegetation>, Without<Ground>)>,
) {
    if let Ok(ground) = ground.single() {
        for mut transform in &mut vegetation {
            *transform = *ground;
        }
    }
}

fn on_select_ssao(choice: On<Choice<Ssao>>, cameras: Query<Entity, With<Camera3d>>, mut commands: Commands) {
    let quality_level = match choice.0 {
        Ssao::Off => None,
        Ssao::Low => Some(ScreenSpaceAmbientOcclusionQualityLevel::Low),
        Ssao::High => Some(ScreenSpaceAmbientOcclusionQualityLevel::High),
        Ssao::Ultra => Some(ScreenSpaceAmbientOcclusionQualityLevel::Ultra),
    };
    for camera in &cameras {
        match quality_level {
            Some(quality_level) => commands.entity(camera).insert(ScreenSpaceAmbientOcclusion {
                quality_level,
                constant_object_thickness: 1000.0,
                ..default()
            }),
            None => commands.entity(camera).remove::<ScreenSpaceAmbientOcclusion>(),
        };
    }
}

fn on_select_overlay(
    choice: On<Choice<Overlay>>,
    cameras: Query<Entity, With<Camera3d>>,
    mut commands: Commands,
) {
    for camera in &cameras {
        let (enabled, mode) = match choice.0 {
            Overlay::Off => (false, RenderDebugMode::Depth),
            Overlay::Depth => (true, RenderDebugMode::Depth),
            Overlay::Normal => (true, RenderDebugMode::Normal),
        };
        commands.entity(camera).insert(RenderDebugOverlay {
            enabled,
            mode,
            opacity: 1.0,
        });
    }
}
