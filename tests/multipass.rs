//! Multipass render modes (X-ray, EDL) of the built-in materials, rendered headless.
//!
//! Seen from straight above (orthographic camera, black background): one unlit red disk point
//! at the center of the image.

mod common;

use bevy::{
    camera::{ClearColorConfig, OrthographicProjection, Projection, ScalingMode},
    core_pipeline::tonemapping::Tonemapping,
    prelude::*,
};
use bevy_pointcloud::{
    PointCloud3d, PointCloudMaterial3d, PointCloudPlugin, PointCloudViewSettings, PointSizeMode,
    RenderModes, SimplePointCloudMaterial, SplatOrientation, SplatSettings,
    StandardPointCloudMaterial,
};
use common::{flat_point_cloud, pixel, save, HeadlessRender, TestRenderTarget};

const SIZE: u32 = 32;

#[derive(Resource, Clone, Copy, PartialEq, Debug)]
enum MaterialKind {
    Simple,
    /// `StandardPointCloudMaterial`, unlit.
    Standard,
}

#[derive(Resource, Clone, Copy)]
struct Modes(RenderModes);

fn setup_scene(world: &mut World) {
    let target = world.resource::<TestRenderTarget>().render_target();
    let kind = *world.resource::<MaterialKind>();
    let modes = world.resource::<Modes>().0;

    let cloud = flat_point_cloud(world, vec![Vec3::ZERO]);
    let red = Color::srgb(1.0, 0.0, 0.0);
    let mut entity = world.spawn((
        PointCloud3d(cloud),
        SplatSettings {
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 2.0,
            orientation: SplatOrientation::FaceNormal,
            ..default()
        },
    ));
    match kind {
        MaterialKind::Simple => {
            let material = entity
                .resource_mut::<Assets<SimplePointCloudMaterial>>()
                .add(SimplePointCloudMaterial {
                    base_color: red,
                    ..default()
                });
            entity.insert(PointCloudMaterial3d(material));
        }
        MaterialKind::Standard => {
            let mut material = StandardPointCloudMaterial::from(red);
            material.unlit = true;
            let material = entity
                .resource_mut::<Assets<StandardPointCloudMaterial>>()
                .add(material);
            entity.insert(PointCloudMaterial3d(material));
        }
    }

    world.spawn((
        Camera3d::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
        target,
        Tonemapping::None,
        Msaa::Off,
        PointCloudViewSettings {
            render_modes: modes,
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
}

/// Renders the scene until the point cloud shows up and returns the color at the center.
fn render(kind: MaterialKind, modes: RenderModes, name: &str) -> LinearRgba {
    let mut app = HeadlessRender::new(UVec2::splat(SIZE), |app| {
        app.insert_resource(kind)
            .insert_resource(Modes(modes))
            .add_plugins(PointCloudPlugin::default())
            .add_systems(Startup, setup_scene);
    });
    let image = app.capture_when(60, |image| pixel(image, SIZE / 2, SIZE / 2).red > 0.05);
    save(&image, name);
    pixel(&image, SIZE / 2, SIZE / 2)
}

/// Roadmap B10a: X-ray without the multipass mode used to panic, because the X-ray normalize pass
/// reads the depth pass, which is only prepared in multipass mode.
#[test]
fn xray_without_multipass_renders() {
    for kind in [MaterialKind::Simple, MaterialKind::Standard] {
        let color = render(kind, RenderModes::XRAY, &format!("xray_only_{kind:?}"));
        assert!(color.red > 0.05, "{kind:?}: nothing drawn");
    }
}

/// Every render mode combination draws the point cloud.
#[test]
fn every_render_mode_combination_renders() {
    for kind in [MaterialKind::Simple, MaterialKind::Standard] {
        for modes in [
            RenderModes::empty(),
            RenderModes::MULTIPASS,
            RenderModes::all(),
        ] {
            let color = render(kind, modes, &format!("modes_{}_{kind:?}", modes.bits()));
            assert!(color.red > 0.05, "{kind:?} with {modes:?}: nothing drawn");
        }
    }
}
