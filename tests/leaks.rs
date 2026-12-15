//! Render world bookkeeping must not grow with the number of point cloud chunks ever drawn.
//!
//! Streaming spawns and despawns chunk entities all the time (eviction despawns them). This test
//! does the same with flat point clouds — each one is a single chunk entity — and checks that the
//! render world forgets despawned chunks.

mod common;

use bevy::{
    camera::{OrthographicProjection, Projection, ScalingMode},
    prelude::*,
};
use bevy_pointcloud::{
    render::{
        render_phase::{BinnedChunksRenderPhase, ViewBinnedChunksRenderPhases},
        Opaque3dChunk, PreparedPointCloudUniforms, RenderPointCloudChunkInstances,
        ViewPointCloudBindGroups,
    },
    PointCloud3d, PointCloudMaterial3d, PointCloudPlugin, PointSizeMode, SimplePointCloudMaterial,
    SplatSettings,
};
use common::{flat_point_cloud, pixel, save, HeadlessRender, TestRenderTarget};

const SIZE: u32 = 32;
const CYCLES: usize = 20;

#[derive(Resource)]
struct RedMaterial(Handle<SimplePointCloudMaterial>);

fn setup(world: &mut World) {
    let target = world.resource::<TestRenderTarget>().render_target();
    let material = world
        .resource_mut::<Assets<SimplePointCloudMaterial>>()
        .add(SimplePointCloudMaterial {
            base_color: Color::srgb(1.0, 0.0, 0.0),
            ..default()
        });
    world.insert_resource(RedMaterial(material));
    world.spawn((
        Camera3d::default(),
        target,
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

fn spawn_cloud(app: &mut HeadlessRender) -> Entity {
    spawn_cloud_at(app, Vec3::ZERO)
}

fn spawn_cloud_at(app: &mut HeadlessRender, position: Vec3) -> Entity {
    let world = app.world_mut();
    let cloud = flat_point_cloud(world, vec![position]);
    let material = world.resource::<RedMaterial>().0.clone();
    world
        .spawn((
            PointCloud3d(cloud),
            PointCloudMaterial3d(material),
            SplatSettings {
                point_size_mode: PointSizeMode::LocalSpace,
                point_size: 2.0,
                ..default()
            },
        ))
        .id()
}

fn chunk_instances(app: &mut HeadlessRender) -> usize {
    app.render_world_mut()
        .resource::<RenderPointCloudChunkInstances>()
        .len()
}

/// Largest number of cached entities over the views' opaque phases.
fn opaque_phase_cached_entities(app: &mut HeadlessRender) -> usize {
    app.render_world_mut()
        .resource::<ViewBinnedChunksRenderPhases<Opaque3dChunk>>()
        .values()
        .map(BinnedChunksRenderPhase::cached_entity_count)
        .max()
        .unwrap_or(0)
}

/// Per point cloud GPU state: (prepared uniforms, view bind groups summed over views).
fn point_cloud_gpu_state(app: &mut HeadlessRender) -> (usize, usize) {
    let world = app.render_world_mut();
    let uniforms = world.resource::<PreparedPointCloudUniforms>().len();
    let bind_groups = world
        .query::<&ViewPointCloudBindGroups>()
        .iter(world)
        .flat_map(|groups| groups.bind_groups.values())
        .map(|per_entity| per_entity.len())
        .sum();
    (uniforms, bind_groups)
}

/// Roadmap B9: after spawning and despawning `CYCLES` point clouds one at a time, the render world
/// only knows about the live one.
#[test]
fn despawned_chunks_are_forgotten_by_the_render_world() {
    let mut app = HeadlessRender::new(UVec2::splat(SIZE), |app| {
        app.add_plugins(PointCloudPlugin::default())
            .add_systems(Startup, setup);
    });
    app.update();

    let mut live = spawn_cloud(&mut app);
    // Make sure the cloud really is drawn, so it went through extraction and queuing.
    app.capture_when(60, |image| pixel(image, SIZE / 2, SIZE / 2).red > 0.5);

    for _ in 0..CYCLES {
        app.world_mut().entity_mut(live).despawn();
        live = spawn_cloud(&mut app);
        app.run_frames(3);
    }

    let instances = chunk_instances(&mut app);
    let cached = opaque_phase_cached_entities(&mut app);
    assert!(
        instances <= 1 && cached <= 1,
        "after {CYCLES} spawn/despawn cycles with one live chunk: {instances} chunk instances and \
         {cached} cached opaque bin entries in the render world"
    );
}

/// Roadmap B9: the GPU state of despawned point clouds (uniform buffers, view bind groups) is
/// freed.
#[test]
fn despawned_point_clouds_free_their_gpu_state() {
    let mut app = HeadlessRender::new(UVec2::splat(SIZE), |app| {
        app.add_plugins(PointCloudPlugin::default())
            .add_systems(Startup, setup);
    });
    app.update();

    let mut live = spawn_cloud(&mut app);
    app.capture_when(60, |image| pixel(image, SIZE / 2, SIZE / 2).red > 0.5);

    for _ in 0..CYCLES {
        app.world_mut().entity_mut(live).despawn();
        live = spawn_cloud(&mut app);
        app.run_frames(3);
    }

    let (uniforms, bind_groups) = point_cloud_gpu_state(&mut app);
    assert!(
        uniforms == 1 && bind_groups == 1,
        "after {CYCLES} spawn/despawn cycles with one live point cloud: {uniforms} prepared \
         point cloud uniforms and {bind_groups} view point cloud bind groups"
    );
}

/// Roadmap B9: replacing the `PointCloud3d` of an entity (keeping its material) draws the new
/// point cloud, not a stale one.
#[test]
fn replacing_the_point_cloud_draws_the_new_one() {
    let mut app = HeadlessRender::new(UVec2::splat(SIZE), |app| {
        app.add_plugins(PointCloudPlugin::default())
            .add_systems(Startup, setup);
    });
    app.update();

    // The camera looks down -Y with -Z up in the image: +X is on the right.
    let left = UVec2::new(SIZE / 4, SIZE / 2);
    let right = UVec2::new(3 * SIZE / 4, SIZE / 2);
    let red = |image: &Image, at: UVec2| pixel(image, at.x, at.y).red > 0.5;

    let entity = spawn_cloud_at(&mut app, Vec3::new(-1.0, 0.0, 0.0));
    let image = app.capture_when(60, |image| red(image, left));
    assert!(
        red(&image, left) && !red(&image, right),
        "first cloud not drawn on the left"
    );

    let world = app.world_mut();
    let other = flat_point_cloud(world, vec![Vec3::new(1.0, 0.0, 0.0)]);
    world.entity_mut(entity).insert(PointCloud3d(other));

    let image = app.capture_when(60, |image| red(image, right) && !red(image, left));
    save(&image, "replaced_point_cloud");
    assert!(
        red(&image, right) && !red(&image, left),
        "after replacing the point cloud: left red {}, right red {}",
        red(&image, left),
        red(&image, right)
    );
}
