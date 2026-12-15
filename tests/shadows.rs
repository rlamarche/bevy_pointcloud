//! Point cloud shadows cast by a directional light, checked on a rendered image.
//!
//! Scene, seen from straight above by an orthographic camera (4×4 world units, 128×128 px, so
//! 32 px per unit, +X to the right, +Z down the image):
//! - a white lit plane at `y = 0`;
//! - an unlit red triangle of points at `y = 1`, centered on `x = -1`;
//! - a directional light shining along `(1, -1, 0)`, so the triangle's shadow is the same triangle
//!   shifted by `+1` along X: centered on `x = 0`;
//! - a regular Bevy cube (0.5 wide, on the plane at `x = 0.3, z = 1.2`) as a control: its shadow
//!   covers `x ∈ [0.55, 1.05]` next to it.

mod common;

use bevy::{
    camera::{OrthographicProjection, Projection, ScalingMode},
    core_pipeline::tonemapping::Tonemapping,
    light::{CascadeShadowConfigBuilder, GlobalAmbientLight},
    prelude::*,
};
use bevy_pointcloud::{
    PointCloud, PointCloud3d, PointCloudMaterial3d, PointCloudPlugin, PointSizeMode,
    SimplePointCloudMaterial, SplatOrientation, SplatSettings,
};
use common::{flat_point_cloud, mean_luminance, pixel, save, HeadlessRender, TestRenderTarget};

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
                positions.push(Vec3::new(p.x, 1.0, p.y));
            }
        }
    }
    flat_point_cloud(world, positions)
}

/// Marks the directional light so tests can move it.
#[derive(Component)]
struct Sun;

fn setup_scene(world: &mut World) {
    setup_scene_without_sun(world);
    spawn_sun(world);
}

fn spawn_sun(world: &mut World) {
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
}

fn setup_scene_without_sun(world: &mut World) {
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
    world.spawn((Mesh3d(plane), MeshMaterial3d(white.clone())));

    let cube = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::from_length(0.5));
    world.spawn((
        Mesh3d(cube),
        MeshMaterial3d(white),
        Transform::from_xyz(0.3, 0.25, 1.2),
    ));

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

/// A point of the plane that no shadow reaches.
const LIT: Vec2 = Vec2::new(1.5, -1.5);
/// A point of the plane inside the control cube's shadow.
const CUBE_SHADOW: Vec2 = Vec2::new(0.8, 1.2);

fn luminance_at(image: &Image, xz: Vec2) -> f32 {
    let (xs, ys) = around(to_px(xz));
    mean_luminance(image, xs, ys)
}

/// The point cloud (unlit red) is drawn.
fn cloud_drawn(image: &Image) -> bool {
    let cloud = to_px(centroid());
    let c = pixel(image, cloud.x, cloud.y);
    c.red > 0.5 && c.green < 0.1
}

/// The scene is ready once the point cloud and the lit plane are both drawn.
fn scene_ready(image: &Image) -> bool {
    cloud_drawn(image) && luminance_at(image, LIT) > 0.05
}

/// Whether the area around `xz` is in shadow: much darker than the lit plane.
fn in_shadow(image: &Image, xz: Vec2) -> bool {
    luminance_at(image, xz) < 0.5 * luminance_at(image, LIT)
}

/// Asserts that the triangle's shadow (centered on `x = 0`) is drawn.
fn assert_shadow(image: &Image, name: &str) {
    let path = save(image, name);
    assert!(
        in_shadow(image, centroid() + Vec2::X),
        "no point cloud shadow: luminance {:.3} in the shadow area vs {:.3} on the lit plane \
         (see {})",
        luminance_at(image, centroid() + Vec2::X),
        luminance_at(image, LIT),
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

/// Roadmap B1: on the first frame where the point cloud is drawn, its shadow must be drawn too,
/// so an app can render a single frame and exit (e.g. an orthophoto with shadows). Every frame is
/// captured; the control cube tells whether Bevy itself has its shadow on that frame.
///
/// Today frame 1 is black for everything (Bevy's own meshes included: assets are not uploaded
/// yet) and frame 2 has the point cloud, its shadow and the cube's shadow.
#[test]
fn first_frame_has_point_cloud_shadow() {
    let mut app = new_app();
    let frames = app.capture_frames(20);
    let summary: Vec<String> = frames
        .iter()
        .map(|(frame, image)| {
            format!(
                "frame {frame}: plane lum {:.2} / cloud {} / cloud shadow {} / cube shadow {}",
                luminance_at(image, LIT),
                cloud_drawn(image),
                in_shadow(image, centroid() + Vec2::X),
                in_shadow(image, CUBE_SHADOW),
            )
        })
        .collect();
    let (frame, image) = frames
        .iter()
        .find(|(_, image)| cloud_drawn(image))
        .unwrap_or_else(|| panic!("point cloud never drawn:\n{}", summary.join("\n")));
    let path = save(image, "shadows_first_frame");
    assert!(
        in_shadow(image, centroid() + Vec2::X),
        "frame {frame} is the first with the point cloud, but without its shadow (see {}):\n{}",
        path.display(),
        summary.join("\n")
    );
}

/// A light that never changes after startup must cast point cloud shadows too.
#[test]
fn static_light_casts_point_cloud_shadow() {
    let mut app = new_app();
    app.capture_when(60, scene_ready);
    app.run_frames(2);

    let image = app.capture();
    assert_shadow(&image, "shadows_static_light");
}

/// Roadmap B1: the point cloud is loaded and drawn, then a light is spawned. On the first frame lit
/// by that light, the point cloud shadow must be there, like the control cube's.
///
/// It used to come one frame late: Bevy creates the light's shadow visible entity lists on its
/// first extraction, and `extract_lights_visible_point_cloud_chunks` ran before and skipped it.
#[test]
fn light_spawned_after_the_cloud_shadows_on_its_first_frame() {
    let mut app = HeadlessRender::new(UVec2::splat(SIZE), |app| {
        app.add_plugins(PointCloudPlugin::default())
            .add_systems(Startup, setup_scene_without_sun);
    });
    // No light and no ambient light: only the unlit cloud is visible.
    app.capture_when(60, cloud_drawn);
    app.run_frames(5);

    spawn_sun(app.world_mut());
    let frames = app.capture_frames(10);
    let summary: Vec<String> = frames
        .iter()
        .map(|(frame, image)| {
            format!(
                "frame {frame}: plane lum {:.2} / cloud {} / cloud shadow {} / cube shadow {}",
                luminance_at(image, LIT),
                cloud_drawn(image),
                in_shadow(image, centroid() + Vec2::X),
                in_shadow(image, CUBE_SHADOW),
            )
        })
        .collect();
    println!("{}", summary.join("\n"));
    let (frame, image) = frames
        .iter()
        .find(|(_, image)| luminance_at(image, LIT) > 0.05)
        .unwrap_or_else(|| panic!("the light never lit the plane:\n{}", summary.join("\n")));
    let path = save(image, "shadows_light_spawned_late");
    assert!(
        in_shadow(image, CUBE_SHADOW),
        "control: frame {frame} is lit but the cube has no shadow:\n{}",
        summary.join("\n")
    );
    assert!(
        in_shadow(image, centroid() + Vec2::X),
        "frame {frame} is the first lit by the new light, the cube has its shadow but not the \
         point cloud (see {}):\n{}",
        path.display(),
        summary.join("\n")
    );
}
