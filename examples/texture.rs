//! Textured splats: the UV mapping modes on spheres, planes and a LAS/COPC point cloud, with an
//! animated UV transform.
//!
//! Run with: `cargo run --example texture` (needs `assets/pointclouds/lion_takanawa.copc.laz`)
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::{
    image::{ImageAddressMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor},
    math::Affine2,
    prelude::*,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::prelude::*;

use crate::common::prelude::*;

/// UV animation parameters.
#[derive(Resource)]
struct UvAnimation {
    enabled: bool,
    scale: f32,
}

/// Point clouds affected by the UV mapping choice (the spheres keep their own mapping).
#[derive(Component)]
struct Mappable;

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .add_choice::<UVMapping>()
        .insert_resource(UvAnimation {
            enabled: true,
            scale: 2.0,
        })
        .insert_resource(bevy::light::DirectionalLightShadowMap { size: 4096 })
        .add_systems(Startup, (setup, setup_ui))
        .add_systems(Update, animate_uv)
        .add_observer(
            |choice: On<Choice<UVMapping>>,
             mut splats: Query<&mut SplatSettings, With<Mappable>>| {
                for mut splat in &mut splats {
                    splat.uv_mapping = choice.0;
                }
            },
        )
        .run();
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut materials: ResMut<Assets<SimplePointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard_materials: ResMut<Assets<StandardMaterial>>,
) -> Result {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(12.0, 5.0, 12.0).looking_at(Vec3::new(0.0, 2.0, 0.0), Vec3::Y),
        PanOrbitCamera {
            focus: Vec3::new(0.0, 2.0, 0.0),
            ..default()
        },
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: light_consts::lux::OVERCAST_DAY,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(10.0, 20.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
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

    // A repeating texture, so that UV transforms can tile it.
    let texture = asset_server
        .load_builder()
        .with_settings(|settings: &mut ImageLoaderSettings| {
            settings.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                address_mode_u: ImageAddressMode::Repeat,
                address_mode_v: ImageAddressMode::Repeat,
                ..default()
            });
        })
        .load("branding/bevy_icon.png");
    let material = materials.add(SimplePointCloudMaterial {
        base_color_texture: Some(texture),
        cull_mode: None,
        ..default()
    });
    let uv_transform =
        Affine2::from_scale_angle_translation(Vec2::splat(2.0), 0.0, Vec2::splat(-0.5));

    // Spheres: one per orientation/mapping combination, labelled by their position.
    let sphere = point_cloud_server.load::<PointCloudMeshLoader>(Sphere::new(0.5).mesh().ico(4)?);
    let spheres = [
        (
            SplatOrientation::FaceNormal,
            UVMapping::SplatOnly,
            PointSizeMode::ScreenPixelsLocal,
            80.0,
            Vec3::ZERO,
        ),
        (
            SplatOrientation::Billboard,
            UVMapping::Planar,
            PointSizeMode::LocalSpace,
            0.1,
            Vec3::new(0.0, 5.0, -5.0),
        ),
        (
            SplatOrientation::FaceNormal,
            UVMapping::Planar,
            PointSizeMode::LocalSpace,
            0.1,
            Vec3::new(0.0, 5.0, 0.0),
        ),
        (
            SplatOrientation::FaceNormal,
            UVMapping::Combined,
            PointSizeMode::LocalSpace,
            0.1,
            Vec3::new(0.0, 5.0, 5.0),
        ),
    ];
    for (orientation, uv_mapping, point_size_mode, point_size, position) in spheres {
        commands.spawn((
            PointCloud3d(sphere.clone()),
            PointCloudMaterial3d(material.clone()),
            SplatSettings {
                orientation,
                radius: Some(0.5),
                point_size_mode,
                point_size,
                adaptive_point_size: false,
                uv_mapping,
                uv_u: Vec3::NEG_Z,
                uv_v: Vec3::NEG_Y,
                uv_transform,
                ..default()
            },
            Transform::from_translation(position).with_scale(Vec3::splat(5.0)),
        ));
    }

    // Planes and the lion follow the UV mapping chosen in the panel.
    let plane = point_cloud_server.load::<PointCloudMeshLoader>(
        Plane3d::new(Vec3::Z, Vec2::ONE)
            .mesh()
            .subdivisions(49)
            .build(),
    );
    for (orientation, y) in [
        (SplatOrientation::FaceNormal, 0.0),
        (SplatOrientation::Billboard, -2.0),
    ] {
        commands.spawn((
            Mappable,
            PointCloud3d(plane.clone()),
            PointCloudMaterial3d(material.clone()),
            mappable_splat(orientation, uv_transform),
            Transform::from_xyz(0.0, y, 4.0).with_rotation(Quat::from_rotation_y(FRAC_PI_2)),
        ));
    }
    commands.spawn((
        Mappable,
        PointCloud3d(asset_server.load("pointclouds/lion_takanawa.copc.laz")),
        PointCloudMaterial3d(material),
        mappable_splat(SplatOrientation::Billboard, uv_transform),
        // LAS data is Z-up.
        Transform::from_xyz(-15.0, 0.0, -2.0).with_rotation(Quat::from_rotation_x(-FRAC_PI_2)),
    ));

    Ok(())
}

fn mappable_splat(orientation: SplatOrientation, uv_transform: Affine2) -> SplatSettings {
    SplatSettings {
        orientation,
        radius: Some(0.5),
        point_size_mode: PointSizeMode::LocalSpace,
        point_size: 0.04,
        adaptive_point_size: false,
        uv_mapping: UVMapping::Combined,
        uv_u: Vec3::X,
        uv_v: Vec3::Y,
        uv_transform,
        ..default()
    }
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "Textures",
        bsn_list! {
            @choice(
                "UV mapping (planes & lion)",
                vec![
                    ("Combined", UVMapping::Combined),
                    ("Point cloud", UVMapping::PointCloudOnly),
                    ("Splat", UVMapping::SplatOnly),
                    ("Planar", UVMapping::Planar),
                ],
                UVMapping::Combined,
            )
            --
            @checkbox("Animate UV transform", true,
                |change: On<ValueChange<bool>>, mut animation: ResMut<UvAnimation>| {
                    animation.enabled = change.value;
                }
            )
            --
            @slider("UV scale", 0.25, 8.0, 2.0, 0.25, 2,
                |change: On<ValueChange<f32>>, mut animation: ResMut<UvAnimation>| {
                    animation.scale = change.value;
                }
            )
            --
            @hint("Spheres, top row: billboard/planar, face normal/planar, face normal/combined. \
                   Center: screen pixels, splat-only UVs.")
        },
    ));
}

fn animate_uv(
    animation: Res<UvAnimation>,
    time: Res<Time>,
    mut splats: Query<&mut SplatSettings, With<Mappable>>,
) {
    if !animation.enabled && !animation.is_changed() {
        return;
    }
    let (scale, angle) = if animation.enabled {
        let t = time.elapsed_secs() * TAU;
        (
            animation.scale * Vec2::new(1.0 + (t / 20.0).sin() / 2.0, 1.0 + (t / 40.0).cos() / 2.0),
            t / 20.0,
        )
    } else {
        (Vec2::splat(animation.scale), 0.0)
    };
    for mut splat in &mut splats {
        splat.uv_transform = Affine2::from_scale_angle_translation(scale, angle, Vec2::splat(-0.5));
    }
}
