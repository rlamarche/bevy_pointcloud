//! Streaming in an app that only runs a frame on demand (`WinitSettings::desktop_app()`), rendered
//! headless with a synthetic octree.
//!
//! Winit is replaced by [`pump`], which runs a frame only when the point cloud server asks for one:
//! with [`RequestRedraw`], or by calling the waker from a loading task.
//!
//! Run with `cargo test --test reactive`.

#![cfg(feature = "server")]

mod common;

use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    thread::sleep,
    time::{Duration, Instant},
};

use bevy::{
    asset::RenderAssetUsages,
    camera::primitives::Aabb,
    ecs::{error::BevyError, message::MessageCursor},
    mesh::PrimitiveTopology,
    prelude::*,
    window::RequestRedraw,
};
use bevy_pointcloud::{
    ChildIndex, ChunkLoadResult, InsertNodeParams, OctreeHierarchyBuilder, OctreeLoader,
    OctreeMetadata, PointCloud, PointCloud3d, PointCloudChunk, PointCloudMaterial3d,
    PointCloudNodeStatus, PointCloudPlugin, PointCloudServer, PointCloudServerSettings,
    PointCloudStreamingState, PointCloudVisibilitySettings, SimplePointCloudMaterial,
};
use common::{HeadlessRender, TestRenderTarget};

const POINTS_PER_CHUNK: usize = 1000;
/// The root, its 8 children, and the 8 children of the first one (in a sub hierarchy).
const NODES: usize = 17;
/// Frames that winit always runs when an app starts.
const STARTUP_FRAMES: u32 = 5;
/// Time without any frame request after which the app is considered asleep.
const ASLEEP: Duration = Duration::from_millis(400);

/// Octree of 3 levels covering `[-1, 1]³`.
#[derive(TypePath)]
struct TestLoader(TestSource);

#[derive(Clone, Default)]
struct TestSource {
    failing_chunks: bool,
    failing_hierarchy: bool,
    chunk_loads: Arc<AtomicUsize>,
    hierarchy_loads: Arc<AtomicUsize>,
}

#[derive(Clone)]
struct TestNode {
    center: Vec3,
    half_size: f32,
}

impl TestNode {
    fn child(&self, i: u8) -> Self {
        let half_size = self.half_size / 2.0;
        let sign = |bit: u8| if i & bit == 0 { -1.0 } else { 1.0 };
        Self {
            center: self.center + half_size * Vec3::new(sign(1), sign(2), sign(4)),
            half_size,
        }
    }

    fn params(&self, status: PointCloudNodeStatus) -> InsertNodeParams {
        InsertNodeParams {
            status,
            point_count: POINTS_PER_CHUNK,
            aabb: Some(Aabb {
                center: self.center.into(),
                half_extents: Vec3::splat(self.half_size).into(),
            }),
        }
    }

    fn mesh(&self) -> Mesh {
        let positions: Vec<Vec3> = (0..POINTS_PER_CHUNK)
            .map(|i| {
                let p = Vec3::new((i % 10) as f32, (i / 10 % 10) as f32, (i / 100) as f32);
                self.center + self.half_size * (p / 4.5 - 1.0)
            })
            .collect();
        Mesh::new(PrimitiveTopology::PointList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32; 4]; POINTS_PER_CHUNK])
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    }
}

const ROOT: TestNode = TestNode {
    center: Vec3::ZERO,
    half_size: 1.0,
};

impl OctreeLoader for TestLoader {
    type Source = TestSource;
    type Settings = ();
    type Hierarchy = TestNode;
    type Error = BevyError;

    async fn from_source(source: TestSource, _: ()) -> Result<Self, BevyError> {
        // Longer than the startup frames, as when reading a file.
        sleep(Duration::from_millis(100));
        Ok(Self(source))
    }

    async fn load_metadata(&self) -> Result<OctreeMetadata, BevyError> {
        Ok(OctreeMetadata {
            aabb: ROOT.params(PointCloudNodeStatus::Loaded).aabb,
            spacing: Some(0.2),
            point_count: None,
        })
    }

    async fn load_initial_hierarchy(
        &self,
        builder: &mut OctreeHierarchyBuilder<TestNode>,
    ) -> Result<(), BevyError> {
        let root = builder.insert_root(ROOT.params(PointCloudNodeStatus::Loaded), ROOT)?;
        for i in 0..8 {
            let child = ROOT.child(i);
            let status = if i == 0 {
                PointCloudNodeStatus::Proxy
            } else {
                PointCloudNodeStatus::Loaded
            };
            builder.insert_child(root, child_index(i), child.params(status), child)?;
        }
        Ok(())
    }

    async fn load_sub_hierarchy(
        &self,
        node: &TestNode,
        builder: &mut OctreeHierarchyBuilder<TestNode>,
    ) -> Result<(), BevyError> {
        self.0.hierarchy_loads.fetch_add(1, Ordering::Relaxed);
        sleep(Duration::from_millis(20));
        if self.0.failing_hierarchy {
            return Err("test hierarchy failure".into());
        }
        let root = builder.insert_root(node.params(PointCloudNodeStatus::Loaded), node.clone())?;
        for i in 0..8 {
            let child = node.child(i);
            let params = child.params(PointCloudNodeStatus::Loaded);
            builder.insert_child(root, child_index(i), params, child)?;
        }
        Ok(())
    }

    async fn load_chunk(&self, node: &TestNode) -> Result<ChunkLoadResult, BevyError> {
        self.0.chunk_loads.fetch_add(1, Ordering::Relaxed);
        sleep(Duration::from_millis(20));
        if self.0.failing_chunks && node.half_size < 1.0 {
            return Err("test chunk failure".into());
        }
        Ok(ChunkLoadResult {
            mesh: Some(node.mesh()),
            offset: None,
            final_point_count: POINTS_PER_CHUNK,
        })
    }
}

fn child_index(i: u8) -> ChildIndex {
    ChildIndex::try_from(i).expect("valid child index")
}

fn chunk_bytes() -> usize {
    ROOT.mesh().get_vertex_buffer_size()
}

struct Reactive {
    app: HeadlessRender,
    awake: Arc<AtomicBool>,
    redraws: MessageCursor<RequestRedraw>,
}

impl Reactive {
    fn new(source: TestSource, settings: PointCloudServerSettings) -> Self {
        Self::with_cloud(
            move |server| server.load::<TestLoader>(source.clone()),
            settings,
            // Every node, however small.
            PointCloudVisibilitySettings {
                min_radius: None,
                ..default()
            },
            256,
        )
    }

    fn with_cloud(
        load: impl Fn(&PointCloudServer) -> Handle<PointCloud> + Send + Sync + 'static,
        settings: PointCloudServerSettings,
        visibility: PointCloudVisibilitySettings,
        size: u32,
    ) -> Self {
        let mut app = HeadlessRender::new(UVec2::splat(size), |app| {
            app.add_plugins(PointCloudPlugin {
                settings,
                ..default()
            })
            .add_systems(
                Startup,
                move |mut commands: Commands,
                      server: Res<PointCloudServer>,
                      target: Res<TestRenderTarget>,
                      mut materials: ResMut<Assets<SimplePointCloudMaterial>>| {
                    commands.spawn((
                        PointCloud3d(load(&server)),
                        PointCloudMaterial3d(materials.add(SimplePointCloudMaterial::default())),
                    ));
                    commands.spawn((
                        Camera3d::default(),
                        visibility.clone(),
                        target.render_target(),
                        Transform::from_xyz(0.0, 0.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
                    ));
                },
            );
        });
        let awake = Arc::new(AtomicBool::new(false));
        let waker = awake.clone();
        app.world_mut()
            .resource::<PointCloudServer>()
            .set_waker(move || waker.store(true, Ordering::Release));
        Self {
            app,
            awake,
            redraws: MessageCursor::default(),
        }
    }

    /// Runs one frame and returns whether it requested another one.
    fn frame(&mut self) -> bool {
        self.app.update();
        let messages = self.app.world_mut().resource::<Messages<RequestRedraw>>();
        self.redraws.read(messages).count() > 0
    }

    /// Runs `forced` frames (startup, input), then only the requested ones, until the app is
    /// asleep. Returns the number of frames.
    fn pump(&mut self, forced: u32) -> u32 {
        let start = Instant::now();
        let first_frame = self.app.frame;
        let mut redraw = false;
        for _ in 0..forced {
            redraw = self.frame();
        }
        let mut last_frame = Instant::now();
        while last_frame.elapsed() < ASLEEP {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "the app never goes back to sleep: {:?}",
                self.state()
            );
            if self.awake.swap(false, Ordering::AcqRel) || redraw {
                redraw = self.frame();
                last_frame = Instant::now();
            } else {
                sleep(Duration::from_millis(1));
            }
        }
        self.app.frame - first_frame
    }

    fn state(&mut self) -> PointCloudStreamingState {
        self.app
            .world_mut()
            .resource::<PointCloudStreamingState>()
            .clone()
    }

    /// Number of chunks in CPU and GPU memory.
    fn residency(&mut self) -> (usize, usize) {
        let chunks = self.app.world_mut().resource::<Assets<PointCloudChunk>>();
        (
            chunks.iter().filter(|(_, c)| c.mesh.is_some()).count(),
            chunks
                .iter()
                .filter(|(_, c)| c.mesh_handle.is_some())
                .count(),
        )
    }

    fn move_camera(&mut self, transform: Transform) {
        let world = self.app.world_mut();
        *world
            .query_filtered::<&mut Transform, With<Camera3d>>()
            .single_mut(world)
            .unwrap() = transform;
    }
}

#[test]
fn streaming_completes_without_input_then_sleeps() {
    let mut reactive = Reactive::new(default(), default());
    let frames = reactive.pump(STARTUP_FRAMES);
    println!("asleep after {frames} frames");

    assert_eq!(reactive.residency(), (NODES, NODES));
    let state = reactive.state();
    assert!(state.is_idle(), "{state:?}");
    assert!(!state.blocked_by_budget, "{state:?}");
    assert_eq!((state.pending_loads, state.pending_uploads), (0, 0));

    // An input that changes nothing doesn't start a chain of frames.
    assert_eq!(reactive.pump(1), 1);
}

#[test]
fn per_frame_upload_cap_does_not_stall() {
    let mut reactive = Reactive::new(
        default(),
        PointCloudServerSettings {
            max_frame_upload_size: Some(1),
            ..default()
        },
    );
    reactive.pump(STARTUP_FRAMES);
    assert_eq!(reactive.residency(), (NODES, NODES));
}

#[test]
fn full_gpu_budget_sleeps_and_resumes_when_the_view_changes() {
    let mut reactive = Reactive::new(
        default(),
        PointCloudServerSettings {
            max_size: 5 * chunk_bytes(),
            ..default()
        },
    );
    reactive.pump(STARTUP_FRAMES);
    assert_eq!(reactive.residency(), (NODES, 5));
    let state = reactive.state();
    assert!(state.is_idle() && state.blocked_by_budget, "{state:?}");
    assert!(reactive.pump(1) <= 3);

    // Close to a corner, most nodes leave the view: the ones in GPU memory become evictable after
    // the grace period, with no input meanwhile.
    reactive.move_camera(Transform::from_xyz(1.0, 1.0, 1.3).looking_at(Vec3::ONE, Vec3::Y));
    reactive.pump(1);
    let state = reactive.state();
    assert!(state.is_idle(), "{state:?}");
    assert_eq!(state.pending_uploads, 0, "{state:?}");
}

#[test]
fn full_cpu_budget_sleeps() {
    let source = TestSource::default();
    let mut reactive = Reactive::new(
        source.clone(),
        PointCloudServerSettings {
            max_size: 4 * chunk_bytes(),
            max_cpu_size: 6 * chunk_bytes(),
            ..default()
        },
    );
    reactive.pump(STARTUP_FRAMES);
    let state = reactive.state();
    println!(
        "{state:?}, residency {:?}, {} chunk loads",
        reactive.residency(),
        source.chunk_loads.load(Ordering::Relaxed)
    );
    assert!(state.is_idle() && state.blocked_by_budget, "{state:?}");
}

/// Failed loads used to be retried every frame. Waking the app at each failure, that would keep it
/// busy forever.
#[test]
fn failing_loads_sleep() {
    let source = TestSource {
        failing_chunks: true,
        failing_hierarchy: true,
        ..default()
    };
    let mut reactive = Reactive::new(source.clone(), default());
    reactive.pump(STARTUP_FRAMES);
    assert!(reactive.state().is_idle());
    assert_eq!(reactive.residency(), (1, 1), "only the root loads");

    let chunk_loads = source.chunk_loads.load(Ordering::Relaxed);
    let hierarchy_loads = source.hierarchy_loads.load(Ordering::Relaxed);
    assert!(chunk_loads <= 1 + 2 * 7, "{chunk_loads} chunk loads");
    assert!(hierarchy_loads <= 2, "{hierarchy_loads} hierarchy loads");

    // They are retried after a delay, when the app runs.
    sleep(Duration::from_millis(600));
    reactive.pump(1);
    assert!(source.hierarchy_loads.load(Ordering::Relaxed) > hierarchy_loads);
}

#[test]
fn failing_point_cloud_is_not_loading_forever() {
    // An empty hierarchy is an error.
    struct Empty;
    impl OctreeLoader for Empty {
        type Source = ();
        type Settings = ();
        type Hierarchy = ();
        type Error = BevyError;
        async fn from_source(_: (), _: ()) -> Result<Self, BevyError> {
            Ok(Self)
        }
        async fn load_initial_hierarchy(
            &self,
            _: &mut OctreeHierarchyBuilder<()>,
        ) -> Result<(), BevyError> {
            Ok(())
        }
        async fn load_chunk(&self, _: &()) -> Result<ChunkLoadResult, BevyError> {
            unreachable!()
        }
    }
    let mut reactive = Reactive::new(default(), default());
    reactive.pump(STARTUP_FRAMES);
    let server = reactive.app.world_mut().resource::<PointCloudServer>();
    let _handle = server.load::<Empty>(());
    reactive.pump(1);
    assert!(reactive.state().is_idle());
}

/// Streaming of a real, deep octree: hierarchy pages loaded on demand, level of detail, evictions.
///
/// Uses `assets/potree/heidentor` (not versioned: skipped when missing), or the Potree directory or
/// COPC file given by the `REACTIVE_CLOUD` environment variable.
#[cfg(all(feature = "potree", feature = "copc", feature = "file_source"))]
mod deep_octree {
    use std::{collections::BTreeSet, path::PathBuf};

    use bevy_pointcloud::{
        potree::{PotreeAssetSource, PotreeLoader},
        CopcLoader, FileSource, VisiblePointCloudOctreeEntities,
    };

    use super::*;

    const MIB: usize = 1024 * 1024;
    /// Enough points to exceed the small memory budgets.
    const MANY_POINTS: Option<usize> = Some(10_000_000);

    fn cloud_path() -> Option<PathBuf> {
        let path = std::env::var_os("REACTIVE_CLOUD")
            .map_or_else(|| "assets/potree/heidentor".into(), PathBuf::from);
        let marker = if path.extension().is_some() {
            path.clone()
        } else {
            path.join("octree.bin")
        };
        if !marker.exists() {
            eprintln!("SKIPPED: {} is missing", path.display());
            return None;
        }
        Some(path)
    }

    /// Everything streaming can change: nodes of the hierarchy, chunks in CPU and GPU memory.
    fn snapshot(reactive: &mut Reactive) -> (usize, BTreeSet<String>, BTreeSet<String>) {
        let world = reactive.app.world_mut();
        let chunks = world.resource::<Assets<PointCloudChunk>>();
        let (_, cloud) = world
            .resource::<Assets<PointCloud>>()
            .iter()
            .next()
            .expect("the point cloud is loaded");
        let nodes = &cloud.topology.as_octree().expect("an octree").nodes;
        let (mut cpu, mut gpu) = (BTreeSet::new(), BTreeSet::new());
        for node in nodes.values() {
            if let Some(chunk) = node.chunk_handle.as_ref().and_then(|h| chunks.get(h)) {
                cpu.insert(node.name.to_string());
                if chunk.mesh_handle.is_some() {
                    gpu.insert(node.name.to_string());
                }
            }
        }
        (nodes.len(), cpu, gpu)
    }

    /// Moves closer and closer, then back. At each step, the app must go to sleep by itself, and
    /// not too early: rendering continuously afterwards must not change anything.
    fn fly_through(
        name: &str,
        settings: PointCloudServerSettings,
        point_budget: Option<usize>,
        expect_blocked: bool,
    ) {
        let Some(path) = cloud_path() else {
            return;
        };
        let mut reactive = Reactive::with_cloud(
            move |server| {
                if path.is_dir() {
                    let source = PotreeAssetSource::<FileSource>::from_path(&path);
                    server.load::<PotreeLoader<_>>(source.expect("open the Potree directory"))
                } else {
                    let source = FileSource::open(&path);
                    server.load::<CopcLoader<_>>(source.expect("open the COPC file"))
                }
            },
            settings,
            PointCloudVisibilitySettings {
                point_budget,
                ..default()
            },
            1024,
        );
        reactive.pump(STARTUP_FRAMES);
        let world = reactive.app.world_mut();
        let (_, cloud) = world
            .resource::<Assets<PointCloud>>()
            .iter()
            .next()
            .unwrap();
        let aabb = cloud.aabb.expect("bounds");
        let (center, radius) = (Vec3::from(aabb.center), aabb.half_extents.length());

        let mut blocked = false;
        for (step, distance) in [3.0, 1.5, 0.8, 0.4, 1.5, 3.0].into_iter().enumerate() {
            let eye = center + Vec3::new(0.6, -0.6, 0.5).normalize() * radius * distance;
            reactive.move_camera(Transform::from_translation(eye).looking_at(center, Vec3::Z));
            let start = Instant::now();
            let frames = reactive.pump(1);
            let time = start.elapsed().saturating_sub(ASLEEP);
            let state = reactive.state();
            let asleep = snapshot(&mut reactive);

            // Longer than the eviction grace period.
            for _ in 0..60 {
                reactive.frame();
                sleep(Duration::from_millis(8));
            }
            let after = snapshot(&mut reactive);
            // Frames that the loop above already ran must not count as requests.
            reactive.awake.store(false, Ordering::Release);

            let world = reactive.app.world_mut();
            let visible: usize = world
                .query::<&VisiblePointCloudOctreeEntities>()
                .iter(world)
                .flat_map(|view| view.entities.values())
                .map(|cloud| cloud.node_entities.len())
                .sum();
            println!(
                "{name} step {step} (distance {distance}): asleep after {frames} frames, {time:.1?}; \
                 {} nodes, {visible} visible, {} CPU, {} GPU; {state:?}",
                asleep.0,
                asleep.1.len(),
                asleep.2.len(),
            );
            assert!(state.is_idle(), "{name} step {step}: {state:?}");
            if !state.blocked_by_budget {
                assert_eq!((state.pending_loads, state.pending_uploads), (0, 0));
            }
            assert!(
                asleep == after,
                "{name} step {step}: asleep too early, more frames changed\n\
                 nodes {} -> {}\nCPU +{:?} -{:?}\nGPU +{:?} -{:?}",
                asleep.0,
                after.0,
                after.1.difference(&asleep.1).collect::<Vec<_>>(),
                asleep.1.difference(&after.1).collect::<Vec<_>>(),
                after.2.difference(&asleep.2).collect::<Vec<_>>(),
                asleep.2.difference(&after.2).collect::<Vec<_>>(),
            );
            blocked |= state.blocked_by_budget;
        }
        let clouds = reactive.app.world_mut().resource::<Assets<PointCloud>>();
        let depth = clouds
            .iter()
            .filter_map(|(_, cloud)| cloud.topology.as_octree())
            .flat_map(|octree| octree.nodes.values().map(|node| node.depth))
            .max();
        assert!(depth >= Some(3), "not a deep octree: depth {depth:?}");
        assert_eq!(blocked, expect_blocked, "{name}: budget reached or not");
    }

    #[test]
    fn large_budgets() {
        fly_through("large", default(), MANY_POINTS, false);
    }

    /// The point budget is what limits the visible nodes.
    #[test]
    fn default_point_budget() {
        let point_budget = PointCloudVisibilitySettings::default().point_budget;
        fly_through("default", default(), point_budget, false);
    }

    #[test]
    fn small_gpu_budget() {
        let settings = PointCloudServerSettings {
            max_size: 16 * MIB,
            ..default()
        };
        fly_through("small GPU", settings, MANY_POINTS, true);
    }

    #[test]
    fn small_cpu_budget() {
        let settings = PointCloudServerSettings {
            max_size: 16 * MIB,
            max_cpu_size: 24 * MIB,
            ..default()
        };
        fly_through("small CPU", settings, MANY_POINTS, true);
    }
}
