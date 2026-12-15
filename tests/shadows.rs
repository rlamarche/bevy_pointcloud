//! Point cloud shadows cast by a directional light, checked on a rendered image.
//!
//! Scene, seen from straight above by an orthographic camera (4×4 world units, 128×128 px, so
//! 32 px per unit, +X to the right, +Z down the image):
//! - a white lit plane at `y = 0`;
//! - an unlit red triangle of points at `y = 1`, centered on `x = -1`;
//! - a directional light shining along `(1, -1, 0)`, so the triangle's shadow is the same triangle
//!   shifted by `+1` along X: centered on `x = 0`.

mod common;

use bevy::{
    asset::RenderAssetUsages,
    camera::{primitives::Aabb, OrthographicProjection, Projection, ScalingMode},
    core_pipeline::tonemapping::Tonemapping,
    light::{CascadeShadowConfigBuilder, GlobalAmbientLight},
    mesh::{Mesh, PrimitiveTopology},
    prelude::*,
};
use bevy_pointcloud::{
    PointCloud, PointCloud3d, PointCloudChunk, PointCloudChunkTopology, PointCloudMaterial3d,
    PointCloudPlugin, PointCloudTopology, PointSizeMode, SimplePointCloudMaterial,
    SplatOrientation, SplatSettings,
};
use common::{mean_luminance, pixel, save, HeadlessRender, TestRenderTarget};

const SIZE: u32 = 128;
const PX_PER_UNIT: f32 = SIZE as f32 / 4.0;

/// Triangle of the point cloud, in the XZ plane (`y = 1`).
const TRIANGLE: [Vec2; 3] = [
    Vec2::new(-1.5, -0.5),
    Vec2::new(-0.5, -0.5),
    Vec2::new(-1.0, 0.5),
];

/// Pixel of a point of the ground plane.
fn to_px(xz: Vec2) -> UVec2 {
    ((xz + Vec2::splat(2.0)) * PX_PER_UNIT).as_uvec2()
}

fn centroid() -> Vec2 {
    (TRIANGLE[0] + TRIANGLE[1] + TRIANGLE[2]) / 3.0
}

/// A 6×6 px box around a pixel.
fn around(p: UVec2) -> ((u32, u32), (u32, u32)) {
    ((p.x - 3, p.x + 3), (p.y - 3, p.y + 3))
}

/// A flat point cloud filling the triangle with a regular grid of points.
fn triangle_point_cloud(world: &mut World) -> Handle<PointCloud> {
    let inside = |p: Vec2| {
        let sign = |a: Vec2, b: Vec2| (b - a).perp_dot(p - a);
        let d = [
            sign(TRIANGLE[0], TRIANGLE[1]),
            sign(TRIANGLE[1], TRIANGLE[2]),
            sign(TRIANGLE[2], TRIANGLE[0]),
        ];
        d.iter().all(|&v| v >= 0.0) || d.iter().all(|&v| v <= 0.0)
    };
    let step = 0.02;
    let mut positions = Vec::new();
    for i in 0..=100 {
        for j in 0..=100 {
            let p = Vec2::new(-1.5 + i as f32 * step, -0.5 + j as f32 * step);
            if inside(p) {
                positions.push([p.x, 1.0, p.y]);
            }
        }
    }
    let point_count = positions.len();
    let mut mesh = Mesh::new(PrimitiveTopology::PointList, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    let vertex_buffer_size = mesh.get_vertex_buffer_size();
    let aabb = Aabb::from_min_max(Vec3::new(-1.5, 1.0, -0.5), Vec3::new(-0.5, 1.0, 0.5));

    let mesh_handle = world.resource_mut::<Assets<Mesh>>().add(mesh.clone());
    let chunk = world
        .resource_mut::<Assets<PointCloudChunk>>()
        .add(PointCloudChunk {
            topology: PointCloudChunkTopology::Flat,
            point_count,
            mesh: Some(mesh),
            mesh_handle: Some(mesh_handle),
            aabb: Some(aabb),
            vertex_buffer_size,
        });
    world.resource_mut::<Assets<PointCloud>>().add(PointCloud {
        topology: PointCloudTopology::Flat(chunk),
        spacing: None,
        aabb: Some(aabb),
    })
}

/// Marks the directional light so tests can move it.
#[derive(Component)]
struct Sun;

fn setup_scene(world: &mut World) {
    let target = world.resource::<TestRenderTarget>().render_target();

    let plane = world
        .resource_mut::<Assets<Mesh>>()
        .add(Plane3d::default().mesh().size(4.0, 4.0));
    let white = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 1.0,
            ..default()
        });
    world.spawn((Mesh3d(plane), MeshMaterial3d(white)));

    let point_cloud = triangle_point_cloud(world);
    let red = world
        .resource_mut::<Assets<SimplePointCloudMaterial>>()
        .add(SimplePointCloudMaterial {
            base_color: Color::srgb(1.0, 0.0, 0.0),
            ..default()
        });
    world.spawn((
        PointCloud3d(point_cloud),
        PointCloudMaterial3d(red),
        SplatSettings {
            point_size_mode: PointSizeMode::LocalSpace,
            point_size: 0.04,
            orientation: SplatOrientation::FaceNormal,
            ..default()
        },
    ));

    world.spawn((
        Sun,
        DirectionalLight {
            illuminance: 1000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        CascadeShadowConfigBuilder {
            num_cascades: 1,
            maximum_distance: 20.0,
            ..default()
        }
        .build(),
        Transform::from_xyz(-1.0, 1.0, 0.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    world.insert_resource(GlobalAmbientLight {
        brightness: 0.0,
        ..default()
    });

    world.spawn((
        Camera3d::default(),
        target,
        Tonemapping::None,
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

fn new_app() -> HeadlessRender {
    HeadlessRender::new(UVec2::splat(SIZE), |app| {
        app.add_plugins(PointCloudPlugin::default())
            .add_systems(Startup, setup_scene);
    })
}

/// The scene is ready once the point cloud (unlit red) and the lit plane are both drawn.
fn scene_ready(image: &Image) -> bool {
    let cloud = to_px(centroid());
    let c = pixel(image, cloud.x, cloud.y);
    let lit = to_px(Vec2::new(1.2, 1.2));
    c.red > 0.5 && c.green < 0.1 && mean_luminance(image, around(lit).0, around(lit).1) > 0.05
}

/// Asserts that the triangle's shadow (centered on `x = 0`) is much darker than an unshadowed
/// area of the plane.
fn assert_shadow(image: &Image, name: &str) {
    let path = save(image, name);
    let shadow = around(to_px(centroid() + Vec2::X));
    let lit = around(to_px(Vec2::new(1.2, 1.2)));
    let shadow_lum = mean_luminance(image, shadow.0, shadow.1);
    let lit_lum = mean_luminance(image, lit.0, lit.1);
    assert!(
        shadow_lum < 0.5 * lit_lum,
        "no point cloud shadow: luminance {shadow_lum:.3} in the shadow area vs {lit_lum:.3} on the \
         lit plane (see {})",
        path.display()
    );
}

/// Control: once the light has changed after startup, its point cloud shadow is drawn.
#[test]
fn moved_light_casts_point_cloud_shadow() {
    let mut app = new_app();
    app.capture_when(60, scene_ready);

    let mut sun = app
        .world_mut()
        .query_filtered::<&mut Transform, With<Sun>>()
        .single_mut(app.world_mut())
        .unwrap();
    // Same direction: only marks the light as changed.
    sun.set_changed();
    app.run_frames(2);

    let image = app.capture();
    assert_shadow(&image, "shadows_moved_light");
}

/// A light that never changes after startup must cast point cloud shadows too.
///
/// Regression guard (roadmap B1): `extract_lights_visible_point_cloud_chunks` skips a light whose
/// Bevy shadow components don't exist yet on the first frame, and only retries `Changed` lights.
/// It works today because `CascadesVisiblePointCloudEntities` is mutated every frame; making that
/// change detection precise would bring the bug back.
#[test]
fn static_light_casts_point_cloud_shadow() {
    let mut app = new_app();
    app.capture_when(60, scene_ready);
    app.run_frames(2);

    let image = app.capture();
    assert_shadow(&image, "shadows_static_light");
}
