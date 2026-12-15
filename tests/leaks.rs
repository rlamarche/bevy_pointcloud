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
        Opaque3dChunk, RenderPointCloudChunkInstances,
    },
    PointCloud3d, PointCloudMaterial3d, PointCloudPlugin, PointSizeMode, SimplePointCloudMaterial,
    SplatSettings,
};
use common::{flat_point_cloud, pixel, HeadlessRender, TestRenderTarget};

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
    let world = app.world_mut();
    let cloud = flat_point_cloud(world, vec![Vec3::ZERO]);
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
