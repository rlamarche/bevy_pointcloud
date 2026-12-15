//! Transparent point clouds with order-independent transparency: two unlit
//! (`SimplePointCloudMaterial`) and two lit (`StandardPointCloudMaterial`) overlapping spheres.
//!
//! Run with: `cargo run --example transparency`
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use bevy::{
    color::palettes::css::{BLUE, GREEN, RED, YELLOW},
    core_pipeline::oit::OrderIndependentTransparencySettings,
    prelude::*,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::prelude::*;

use crate::common::prelude::*;

/// Blending of the four materials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Blending {
    Blend,
    Add,
    Opaque,
}

impl Blending {
    fn alpha_mode(self) -> AlphaMode {
        match self {
            Self::Blend => AlphaMode::Blend,
            Self::Add => AlphaMode::Add,
            Self::Opaque => AlphaMode::Opaque,
        }
    }
}

#[derive(Resource)]
struct Materials {
    simple: Vec<Handle<SimplePointCloudMaterial>>,
    standard: Vec<Handle<StandardPointCloudMaterial>>,
    alpha: f32,
    blending: Blending,
}

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .add_choice::<Blending>()
        .add_systems(Startup, (setup, setup_ui))
        .add_systems(
            Update,
            apply_materials.run_if(resource_changed::<Materials>),
        )
        .add_observer(
            |choice: On<Choice<Blending>>, mut materials: ResMut<Materials>| {
                materials.blending = choice.0;
            },
        )
        .run();
}

fn setup(
    mut commands: Commands,
    point_cloud_server: Res<PointCloudServer>,
    mut simple_materials: ResMut<Assets<SimplePointCloudMaterial>>,
    mut std_materials: ResMut<Assets<StandardPointCloudMaterial>>,
) -> Result {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 0.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera::default(),
        PointCloudViewSettings {
            render_modes: RenderModes::empty(),
            ..default()
        },
        Msaa::Off,
        OrderIndependentTransparencySettings {
            sorted_fragment_max_count: 16,
            fragments_per_pixel_average: 8.0,
            ..default()
        },
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: light_consts::lux::OVERCAST_DAY,
            ..default()
        },
        Transform::from_xyz(2.0, 4.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    let sphere = point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(0.5).mesh().ico(8)?);
    let splat_settings = SplatSettings {
        point_size_mode: PointSizeMode::LocalSpace,
        point_size: 0.04,
        radius: Some(0.5),
        orientation: SplatOrientation::FaceNormal,
        ..default()
    };

    let mut materials = Materials {
        simple: Vec::new(),
        standard: Vec::new(),
        alpha: 0.6,
        blending: Blending::Blend,
    };
    // Unlit on the left, lit on the right.
    for (color, x) in [(RED, -1.5), (GREEN, -0.5)] {
        let handle = simple_materials.add(SimplePointCloudMaterial {
            base_color: Color::from(color).with_alpha(materials.alpha),
            alpha_mode: AlphaMode::Blend,
            ..default()
        });
        commands.spawn((
            PointCloud3d(sphere.clone()),
            PointCloudMaterial3d(handle.clone()),
            splat_settings.clone(),
            Transform::from_xyz(x, 0.0, 0.0),
        ));
        materials.simple.push(handle);
    }
    for (color, x) in [(BLUE, 0.5), (YELLOW, 1.5)] {
        let mut material =
            StandardPointCloudMaterial::from(Color::from(color).with_alpha(materials.alpha));
        material.alpha_mode = AlphaMode::Blend;
        let handle = std_materials.add(material);
        commands.spawn((
            PointCloud3d(sphere.clone()),
            PointCloudMaterial3d(handle.clone()),
            splat_settings.clone(),
            Transform::from_xyz(x, 0.0, 0.0),
        ));
        materials.standard.push(handle);
    }
    commands.insert_resource(materials);

    Ok(())
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "Transparency",
        bsn_list! {
            @choice(
                "Blending",
                vec![("Blend", Blending::Blend), ("Add", Blending::Add), ("Opaque", Blending::Opaque)],
                Blending::Blend,
            )
            --
            @slider("Alpha", 0.0, 1.0, 0.6, 0.05, 2,
                |change: On<ValueChange<f32>>, mut materials: ResMut<Materials>| {
                    materials.alpha = change.value;
                }
            )
            --
            @hint("Left: unlit materials. Right: lit materials.")
        },
    ));
}

fn apply_materials(
    materials: Res<Materials>,
    mut simple: ResMut<Assets<SimplePointCloudMaterial>>,
    mut standard: ResMut<Assets<StandardPointCloudMaterial>>,
) {
    let alpha_mode = materials.blending.alpha_mode();
    for handle in &materials.simple {
        if let Some(mut material) = simple.get_mut(handle) {
            material.base_color.set_alpha(materials.alpha);
            material.alpha_mode = alpha_mode;
        }
    }
    for handle in &materials.standard {
        if let Some(mut material) = standard.get_mut(handle) {
            material.base_color.set_alpha(materials.alpha);
            material.alpha_mode = alpha_mode;
        }
    }
}
