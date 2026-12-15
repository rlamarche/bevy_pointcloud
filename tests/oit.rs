//! Order independent transparency (OIT) of point clouds, checked on a rendered image.
//!
//! Seen from straight above (orthographic camera, black background), three translucent disks
//! (`alpha = 0.5`, one big point each, unlit) overlap at the center of the image:
//! - a red point cloud with **two** disks, at `y = 1.0` and `y = 0.2`;
//! - a blue point cloud with one disk at `y = 0.7`, between the two red ones.
//!
//! Sorting per object cannot order these layers: the blue cloud is closer than the red one's
//! center, so it is drawn last, giving `0.375 R + 0.5 B`. OIT sorts per fragment
//! (red, blue, red from back to front) and gives `0.625 R + 0.25 B`.

mod common;

use bevy::{
    camera::{ClearColorConfig, OrthographicProjection, Projection, ScalingMode},
    core_pipeline::{oit::OrderIndependentTransparencySettings, tonemapping::Tonemapping},
    prelude::*,
};
use bevy_pointcloud::{
    PointCloud3d, PointCloudMaterial3d, PointCloudPlugin, PointCloudViewSettings, PointSizeMode,
    RenderModes, SimplePointCloudMaterial, SplatOrientation, SplatSettings,
    StandardPointCloudMaterial,
};
use common::{flat_point_cloud, pixel, save, HeadlessRender, TestRenderTarget};

const SIZE: u32 = 64;

#[derive(Resource, Clone, Copy)]
struct UseOit(bool);

#[derive(Resource, Clone, Copy, PartialEq)]
enum MaterialKind {
    Simple,
    /// `StandardPointCloudMaterial`, unlit.
    Standard,
}

fn setup_scene(world: &mut World) {
    let target = world.resource::<TestRenderTarget>().render_target();
    let use_oit = world.resource::<UseOit>().0;
    let kind = *world.resource::<MaterialKind>();

    let splats = SplatSettings {
        point_size_mode: PointSizeMode::LocalSpace,
        point_size: 2.0,
        orientation: SplatOrientation::FaceNormal,
        ..default()
    };
    for (color, heights) in [
        (Color::srgba(1.0, 0.0, 0.0, 0.5), vec![1.0, 0.2]),
        (Color::srgba(0.0, 0.0, 1.0, 0.5), vec![0.7]),
    ] {
        let positions = heights
            .into_iter()
            .map(|y| Vec3::new(0.0, y, 0.0))
            .collect();
        let cloud = flat_point_cloud(world, positions);
        let mut entity = world.spawn((PointCloud3d(cloud), splats.clone()));
        match kind {
            MaterialKind::Simple => {
                let material = entity
                    .resource_mut::<Assets<SimplePointCloudMaterial>>()
                    .add(SimplePointCloudMaterial {
                        base_color: color,
                        alpha_mode: AlphaMode::Blend,
                        ..default()
                    });
                entity.insert(PointCloudMaterial3d(material));
            }
            MaterialKind::Standard => {
                let mut material = StandardPointCloudMaterial::from(color);
                material.alpha_mode = AlphaMode::Blend;
                material.unlit = true;
                let material = entity
                    .resource_mut::<Assets<StandardPointCloudMaterial>>()
                    .add(material);
                entity.insert(PointCloudMaterial3d(material));
            }
        }
    }

    let mut camera = world.spawn((
        Camera3d::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
        target,
        Tonemapping::None,
        Msaa::Off,
        // Single pass rendering: OIT only applies outside of multipass materials.
        PointCloudViewSettings {
            render_modes: RenderModes::empty(),
            ..default()
        },
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: 4.0,
                height: 4.0,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_xyz(0.0, 5.0, 0.0).looking_at(Vec3::ZERO, Vec3::NEG_Z),
    ));
    if use_oit {
        camera.insert(OrderIndependentTransparencySettings::default());
    }
}

/// Renders the scene and returns the linear color at the center of the image.
fn render(kind: MaterialKind, use_oit: bool, name: &str) -> LinearRgba {
    let mut app = HeadlessRender::new(UVec2::splat(SIZE), |app| {
        app.insert_resource(UseOit(use_oit))
            .insert_resource(kind)
            .add_plugins(PointCloudPlugin::default())
            .add_systems(Startup, setup_scene);
    });
    let image = app.capture_when(60, |image| {
        let c = pixel(image, SIZE / 2, SIZE / 2);
        c.red > 0.05 || c.blue > 0.05
    });
    save(&image, name);
    pixel(&image, SIZE / 2, SIZE / 2)
}

fn assert_color(actual: LinearRgba, red: f32, blue: f32, what: &str) {
    let tolerance = 0.06;
    assert!(
        (actual.red - red).abs() < tolerance && (actual.blue - blue).abs() < tolerance,
        "{what}: expected red {red:.3} / blue {blue:.3}, got red {:.3} / blue {:.3}",
        actual.red,
        actual.blue
    );
}

/// Control: without OIT, translucent point clouds are sorted per object.
#[test]
fn without_oit_point_clouds_are_sorted_per_object() {
    let color = render(MaterialKind::Simple, false, "oit_disabled_simple");
    assert_color(color, 0.375, 0.5, "per object sorting, simple material");
    let color = render(MaterialKind::Standard, false, "oit_disabled_standard");
    assert_color(color, 0.375, 0.5, "per object sorting, standard material");
}

/// Roadmap B7: with `OrderIndependentTransparencySettings` on the camera, translucent point
/// clouds are composited per fragment.
#[test]
fn oit_composites_point_clouds_per_fragment() {
    let color = render(MaterialKind::Simple, true, "oit_enabled_simple");
    assert_color(color, 0.625, 0.25, "OIT, simple material");
    let color = render(MaterialKind::Standard, true, "oit_enabled_standard");
    assert_color(color, 0.625, 0.25, "OIT, standard material");
}
