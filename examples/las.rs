//! Loading a LAS/COPC file with normals through the asset server, lit by a directional light
//! and casting shadows on a ground plane.
//!
//! Run with: `cargo run --example las`
//! (needs `assets/pointclouds/lion_takanawa_normals_curvature.copc.laz`)
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `Space`: animate the sun, `H`: hide the
//! panel.

#![recursion_limit = "256"]

mod common;

use bevy::prelude::*;
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{las::LasLoaderSettings, prelude::*};

use crate::common::prelude::*;

/// Materials the cloud can be rendered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaterialKind {
    /// Lit by Bevy's PBR lights, uses the normals.
    Standard,
    /// Unlit, file colors.
    Simple,
}

#[derive(Resource)]
struct Materials {
    standard: Handle<StandardPointCloudMaterial>,
    simple: Handle<SimplePointCloudMaterial>,
}

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
            SunPlugin { active: false },
        ))
        .add_choice::<MaterialKind>()
        .add_choice::<SplatOrientation>()
        .add_systems(Startup, (setup, setup_ui))
        .add_observer(on_select_material)
        .add_observer(
            |choice: On<Choice<SplatOrientation>>, mut splats: Query<&mut SplatSettings>| {
                for mut splat in &mut splats {
                    splat.orientation = choice.0.clone();
                }
            },
        )
        .run();
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard_materials: ResMut<Assets<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardPointCloudMaterial>>,
    mut simple_materials: ResMut<Assets<SimplePointCloudMaterial>>,
) {
    let point_cloud = asset_server
        .load_builder()
        .with_settings::<LasLoaderSettings>(|settings| settings.load_normals = true)
        .load::<PointCloud>("pointclouds/lion_takanawa_normals_curvature.copc.laz");

    let standard = materials.add(StandardPointCloudMaterial::default());
    commands.insert_resource(Materials {
        standard: standard.clone(),
        simple: simple_materials.add(SimplePointCloudMaterial::default()),
    });

    commands.spawn((
        PointCloud3d(point_cloud),
        PointCloudMaterial3d(standard),
        SplatSettings {
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.025,
            radius: Some(0.5),
            orientation: SplatOrientation::FaceNormal,
            default_normal: Vec3::Z,
            ..default()
        },
        // LAS data is Z-up.
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
        FrameOnLoad::default(),
    ));

    // Ground plane receiving the shadows.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(150.0, 150.0))),
        MeshMaterial3d(standard_materials.add(StandardMaterial {
            perceptual_roughness: 0.8,
            ..default()
        })),
        Transform::from_xyz(0.0, -2.5, 0.0),
    ));

    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 0.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera::default(),
    ));

    commands.spawn((
        DirectionalLight {
            illuminance: light_consts::lux::AMBIENT_DAYLIGHT,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_4)),
    ));
}

fn setup_ui(mut commands: Commands, day_cycle: Res<DayCycle>) {
    commands.spawn_scene(panel(
        "LAS",
        bsn_list! {
            @section("Rendering", true, bsn_list! {
                @choice(
                    "Material",
                    vec![("Lit", MaterialKind::Standard), ("Unlit", MaterialKind::Simple)],
                    MaterialKind::Standard,
                )
                --
                @choice(
                    "Orientation",
                    vec![
                        ("Face normal", SplatOrientation::FaceNormal),
                        ("Billboard", SplatOrientation::Billboard),
                    ],
                    SplatOrientation::FaceNormal,
                )
                --
                @slider("Point size", 0.005, 0.1, 0.025, 0.005, 3,
                    |change: On<ValueChange<f32>>, mut splats: Query<&mut SplatSettings>| {
                        for mut splat in &mut splats {
                            splat.point_size = change.value;
                        }
                    }
                )
            })
            --
            @sun_section(&day_cycle)
            --
            @hint("Space: animate the sun · H: hide panel")
        },
    ));
}

fn on_select_material(
    choice: On<Choice<MaterialKind>>,
    materials: Res<Materials>,
    clouds: Query<Entity, With<PointCloud3d>>,
    mut commands: Commands,
) {
    for entity in &clouds {
        let mut entity = commands.entity(entity);
        entity
            .remove::<PointCloudMaterial3d<StandardPointCloudMaterial>>()
            .remove::<PointCloudMaterial3d<SimplePointCloudMaterial>>();
        match choice.0 {
            MaterialKind::Standard => entity.insert(PointCloudMaterial3d(materials.standard.clone())),
            MaterialKind::Simple => entity.insert(PointCloudMaterial3d(materials.simple.clone())),
        };
    }
}
