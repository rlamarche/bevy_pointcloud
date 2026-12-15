//! Streaming of a real COPC octree under a tight GPU budget, rendered headless.
//!
//! Run with `cargo test --test streaming --features copc`.

#![cfg(feature = "copc")]

mod common;

use bevy::{camera::ClearColorConfig, core_pipeline::tonemapping::Tonemapping, prelude::*};
use bevy_pointcloud::{
    CopcLoader, FileSource, PointCloud, PointCloud3d, PointCloudLoadTasks, PointCloudMaterial3d,
    PointCloudPlugin, PointCloudServer, PointCloudServerSettings, PointCloudServerTotalSize,
    PointCloudViewSettings, PointSizeMode, RenderModes, SimplePointCloudMaterial, SplatSettings,
    VisiblePointCloudOctreeEntities,
};
use common::{pixel, save, HeadlessRender, TestRenderTarget};

const SIZE: u32 = 512;
const MIB: usize = 1024 * 1024;
const LION: &str = "assets/pointclouds/lion_takanawa.copc.laz";

#[derive(Resource)]
struct Cloud(Handle<PointCloud>);

#[derive(Component)]
struct TestCamera;

fn setup(world: &mut World) {
    let target = world.resource::<TestRenderTarget>().render_target();
    let cloud = world
        .resource::<PointCloudServer>()
        .load_with_settings::<CopcLoader<_>>(FileSource::open(LION).expect("open lion"), |s| {
            // Same as the viewer.
            s.compute_offset = true;
            s.min_color = 0.0;
        });
    let material = world
        .resource_mut::<Assets<SimplePointCloudMaterial>>()
        .add(SimplePointCloudMaterial::default());
    world.spawn((
        PointCloud3d(cloud.clone()),
        PointCloudMaterial3d(material),
        // Same as the viewer.
        SplatSettings {
            point_size_mode: PointSizeMode::LocalSpace,
            adaptive_point_size: true,
            radius: Some(0.5),
            ..default()
        },
    ));
    world.insert_resource(Cloud(cloud));
    world.spawn((
        TestCamera,
        Camera3d::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(BACKGROUND),
            ..default()
        },
        target,
        Tonemapping::None,
        Msaa::Off,
        PointCloudViewSettings {
            render_modes: RenderModes::empty(),
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, 1000.0),
    ));
}

/// Magenta: not a color of the cloud.
const BACKGROUND: Color = Color::srgb(1.0, 0.0, 1.0);

/// Fraction of the image covered by the point cloud (pixels not of the background color).
fn coverage(image: &Image) -> f32 {
    let mut covered = 0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let c = pixel(image, x, y);
            if (c.red - 1.0).abs() + c.green + (c.blue - 1.0).abs() > 0.05 {
                covered += 1;
            }
        }
    }
    covered as f32 / (SIZE * SIZE) as f32
}

/// Runs frames until no load is running, for at least `min` and at most `max` frames.
fn settle(app: &mut HeadlessRender, min: u32, max: u32) {
    for i in 0..max {
        app.update();
        let tasks = app.world_mut().resource::<PointCloudLoadTasks>();
        let idle = tasks.chunk_loads_in_flight() == 0 && tasks.hierarchy_loads_in_flight() == 0;
        if i >= min && idle {
            return;
        }
    }
}

/// The lion isn't versioned (`assets/pointclouds` is ignored): skip, loudly, when it's missing.
fn lion_is_missing() -> bool {
    let missing = !std::path::Path::new(LION).exists();
    if missing {
        eprintln!("SKIPPED: {LION} is missing");
    }
    missing
}

/// One step of the approach.
struct Step {
    coverage: f32,
    gpu_bytes: usize,
    report: String,
}

/// Loads the lion with a `gpu_mib` GPU budget, then moves the camera closer and closer to the
/// biggest child of the root (the lion has 9 nodes: a ~1 MiB root and 8 ~1 MiB children), letting
/// streaming settle at each step.
fn approach_biggest_child(gpu_mib: usize, name: &str) -> Vec<Step> {
    let mut app = HeadlessRender::new(UVec2::splat(SIZE), |app| {
        app.add_plugins(PointCloudPlugin {
            settings: PointCloudServerSettings {
                max_size: gpu_mib * MIB,
                max_cpu_size: 16 * MIB,
                ..default()
            },
            ..default()
        })
        .add_systems(Startup, setup);
    });

    // Wait for the initial hierarchy.
    app.update();
    let handle = app.world_mut().resource::<Cloud>().0.clone();
    let mut child = None;
    for _ in 0..300 {
        app.update();
        let world = app.world_mut();
        child = world
            .resource::<Assets<PointCloud>>()
            .get(&handle)
            .and_then(|cloud| cloud.topology.as_octree())
            .and_then(|octree| {
                octree
                    .nodes
                    .values()
                    .filter(|node| node.depth == 1)
                    .max_by_key(|node| node.point_count)
                    .and_then(|node| node.aabb)
            });
        if child.is_some() {
            break;
        }
    }
    let child = child.expect("point cloud hierarchy never loaded");
    let center = Vec3::from(child.center);
    let radius = Vec3::from(child.half_extents).length();

    let mut steps = Vec::new();
    for (step, factor) in [6.0, 4.0, 3.0, 2.0, 1.5, 1.0, 0.7, 0.5]
        .into_iter()
        .enumerate()
    {
        // LAS data is Z-up: look down from above.
        let eye = center + Vec3::new(0.0, -0.3, 1.0).normalize() * radius * factor;
        let mut camera = app
            .world_mut()
            .query_filtered::<&mut Transform, With<TestCamera>>()
            .single_mut(app.world_mut())
            .unwrap();
        *camera = Transform::from_translation(eye).looking_at(center, Vec3::Z);

        settle(&mut app, 30, 600);
        let image = app.capture();
        let path = save(&image, &format!("{name}_step_{step}"));
        let coverage = coverage(&image);
        let gpu_bytes = app
            .world_mut()
            .resource::<PointCloudServerTotalSize>()
            .total_size();
        let world = app.world_mut();
        let visible = world
            .query_filtered::<&VisiblePointCloudOctreeEntities, With<TestCamera>>()
            .single(world)
            .unwrap()
            .entities
            .values()
            .map(|e| e.node_entities.len())
            .sum::<usize>();
        steps.push(Step {
            coverage,
            gpu_bytes,
            report: format!(
                "step {step} ({factor} × child radius): coverage {:.1}%, GPU {:.2} MiB, \
                 {visible} visible nodes ({})",
                coverage * 100.0,
                gpu_bytes as f32 / MIB as f32,
                path.display()
            ),
        });
    }
    steps
}

fn report(steps: &[Step]) -> String {
    steps
        .iter()
        .map(|step| step.report.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The point cloud never vanishes while the camera gets closer: the coverage never drops below
/// a fifth of the previous step.
fn assert_never_hidden(steps: &[Step]) {
    println!("{}", report(steps));
    for pair in steps.windows(2) {
        assert!(
            pair[1].coverage >= 0.2 * pair[0].coverage,
            "the point cloud disappeared:\n{}",
            report(steps)
        );
    }
}

/// Bug seen in the viewer with a 2 MiB GPU budget: close to a child, the root was evicted from
/// the GPU to upload the child, which can't be drawn without its parent: the whole cloud
/// vanished until the camera moved again. GPU eviction is now leaf-first and never takes an
/// ancestor of the chunk to upload.
#[test]
fn tight_gpu_budget_never_hides_the_cloud() {
    if lion_is_missing() {
        return;
    }
    let steps = approach_biggest_child(2, "streaming_2mib");
    assert_never_hidden(&steps);
}

/// With room for the root and a child but not for every child, children are still uploaded (and
/// evicted for each other) when getting closer.
#[test]
fn gpu_budget_with_room_uploads_children() {
    if lion_is_missing() {
        return;
    }
    let steps = approach_biggest_child(4, "streaming_4mib");
    assert_never_hidden(&steps);
    let last = steps.last().unwrap();
    assert!(
        last.gpu_bytes > 2 * MIB,
        "no child uploaded close to it:\n{}",
        report(&steps)
    );
}
