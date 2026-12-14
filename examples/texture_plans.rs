//! Textured planes with lit materials and custom splat meshes (a cuboid per point).
//!
//! Run with: `cargo run --example texture_plans`
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::{
    image::{ImageAddressMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor},
    light::CascadeShadowConfigBuilder,
    math::Affine2,
    prelude::*,
    render::render_resource::Face,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{prelude::*, render::SplatMeshes};

use crate::common::prelude::*;

/// Shape of each splat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplatShape {
    /// Default quad.
    Square,
    /// Quad with a round mask.
    Round,
    /// One cuboid mesh per point.
    Cuboid,
}

#[derive(Resource)]
struct Shapes {
    cuboid: Handle<Mesh>,
    quad: Handle<Mesh>,
}

/// Whether the UV transform is animated.
#[derive(Resource)]
struct AnimateUv(bool);

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .add_choice::<SplatShape>()
        .insert_resource(AnimateUv(true))
        .insert_resource(bevy::light::DirectionalLightShadowMap { size: 4096 })
        .add_systems(Startup, (setup, setup_ui))
        .add_systems(
            Update,
            animate_uv.run_if(|animate: Res<AnimateUv>| animate.0),
        )
        .add_observer(on_select_shape)
        .run();
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut materials: ResMut<Assets<StandardPointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard_materials: ResMut<Assets<StandardMaterial>>,
    splat_meshes: Res<SplatMeshes>,
) {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(5.0, 2.0, 5.0).looking_at(Vec3::new(0.0, -0.5, 0.0), Vec3::Y),
        PanOrbitCamera {
            focus: Vec3::new(0.0, -0.5, 0.0),
            ..default()
        },
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: light_consts::lux::OVERCAST_DAY,
            shadow_maps_enabled: true,
            shadow_depth_bias: 0.05,
            shadow_normal_bias: 1.2,
            ..default()
        },
        CascadeShadowConfigBuilder {
            maximum_distance: 100.0,
            ..default()
        }
        .build(),
        Transform::from_xyz(10.0, 20.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(150.0, 150.0))),
        MeshMaterial3d(standard_materials.add(StandardMaterial {
            perceptual_roughness: 0.8,
            ..default()
        })),
        Transform::from_xyz(0.0, -2.5, 0.0),
    ));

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

    let shapes = Shapes {
        cuboid: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        quad: splat_meshes.quad_mesh.clone(),
    };
    let plane = point_cloud_server.load::<PointCloudMeshLoader>(
        Plane3d::new(Vec3::Z, Vec2::ONE)
            .mesh()
            .subdivisions(49)
            .build(),
    );
    let uv_transform =
        Affine2::from_scale_angle_translation(Vec2::splat(2.0), 0.0, Vec2::splat(-0.5));

    // Top: no culling, face normal splats, planar UVs.
    commands.spawn((
        PointCloud3d(plane.clone()),
        PointCloudMaterial3d(materials.add(StandardMaterial {
            base_color_texture: Some(texture.clone()),
            cull_mode: None,
            ..default()
        })),
        SplatSettings {
            splat: Some(shapes.cuboid.clone()),
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.03,
            orientation: SplatOrientation::FaceNormal,
            uv_mapping: UVMapping::Planar,
            uv_u: Vec3::Y,
            uv_v: Vec3::X,
            uv_transform,
            ..default()
        },
        Transform::from_xyz(0.0, 1.0, 0.0).with_rotation(Quat::from_rotation_y(FRAC_PI_2)),
    ));

    // Bottom: back-face culling, billboard splats, combined UVs.
    commands.spawn((
        PointCloud3d(plane),
        PointCloudMaterial3d(materials.add(StandardMaterial {
            base_color_texture: Some(texture),
            cull_mode: Some(Face::Back),
            ..default()
        })),
        SplatSettings {
            splat: Some(shapes.cuboid.clone()),
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.04,
            orientation: SplatOrientation::Billboard,
            uv_mapping: UVMapping::Combined,
            uv_u: Vec3::X,
            uv_v: Vec3::Y,
            uv_transform,
            ..default()
        },
        Transform::from_xyz(0.0, -1.0, 0.0).with_rotation(Quat::from_rotation_y(FRAC_PI_2)),
    ));

    commands.insert_resource(shapes);
}

fn setup_ui(mut commands: Commands) {
    commands.spawn_scene(panel(
        "Textured planes",
        bsn_list! {
            @choice(
                "Splat shape",
                vec![
                    ("Cuboid", SplatShape::Cuboid),
                    ("Square", SplatShape::Square),
                    ("Round", SplatShape::Round),
                ],
                SplatShape::Cuboid,
            )
            --
            @checkbox("Animate UV transform", true,
                |change: On<ValueChange<bool>>, mut animate: ResMut<AnimateUv>| {
                    animate.0 = change.value;
                }
            )
            --
            @hint("Top: no culling, face normal splats. Bottom: back-face culling, billboards.")
        },
    ));
}

fn on_select_shape(
    choice: On<Choice<SplatShape>>,
    shapes: Res<Shapes>,
    mut splats: Query<&mut SplatSettings>,
) {
    for mut splat in &mut splats {
        let (mesh, radius) = match choice.0 {
            SplatShape::Square => (&shapes.quad, None),
            SplatShape::Round => (&shapes.quad, Some(0.5)),
            SplatShape::Cuboid => (&shapes.cuboid, None),
        };
        splat.splat = Some(mesh.clone());
        splat.radius = radius;
    }
}

fn animate_uv(time: Res<Time>, mut splats: Query<&mut SplatSettings>) {
    let t = time.elapsed_secs() * TAU;
    let scale = Vec2::new(1.0 + (t / 20.0).sin() / 2.0, 1.0 + (t / 40.0).cos() / 2.0);
    for mut splat in &mut splats {
        splat.uv_transform =
            Affine2::from_scale_angle_translation(scale, t / 20.0, Vec2::splat(-0.5));
    }
}
