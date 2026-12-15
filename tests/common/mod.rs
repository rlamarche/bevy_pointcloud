//! Headless rendering harness for integration tests.
//!
//! The app is pumped manually, one frame at a time, with synchronous pipeline compilation and a
//! blocking GPU poll after each frame, so a test is deterministic in **frames**, not wall-clock time:
//! every wait is bounded by a frame count and fails with an explicit message.
//!
//! Captured frames are written to `target/tmp/test-output/<name>.png` for inspection.

#![allow(
    dead_code,
    reason = "Each test binary uses a different subset of the harness."
)]

use std::path::PathBuf;

use bevy::{
    app::{AppLabel, SubApps},
    asset::RenderAssetUsages,
    camera::{primitives::Aabb, RenderTarget},
    mesh::PrimitiveTopology,
    prelude::*,
    render::{
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{PollType, TextureFormat},
        renderer::RenderDevice,
        view::screenshot::{Screenshot, ScreenshotCaptured},
        RenderApp, RenderPlugin,
    },
    window::ExitCondition,
    winit::WinitPlugin,
};
use bevy_pointcloud::{PointCloud, PointCloudChunk, PointCloudChunkTopology, PointCloudTopology};

/// Frames allowed for a screenshot readback to come back once requested.
const MAX_READBACK_FRAMES: u32 = 8;

#[derive(Resource, Default)]
struct LastCapture(Option<Image>);

/// Every frame captured by [`HeadlessRender::capture_frames`], tagged with its frame number.
#[derive(Resource, Default)]
struct FrameCaptures(Vec<(u32, Image)>);

#[derive(Component)]
struct FrameTag(u32);

pub struct HeadlessRender {
    sub_apps: SubApps,
    target: Handle<Image>,
    pub frame: u32,
}

impl HeadlessRender {
    /// Builds a windowless app rendering into a `size` RGBA8 image. `setup` adds the plugins and
    /// startup systems of the test (the point cloud plugin included).
    pub fn new(size: UVec2, setup: impl FnOnce(&mut App)) -> Self {
        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .set(RenderPlugin {
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .disable::<WinitPlugin>()
                // Render in the same thread and frame as the main world, so the render world can
                // be inspected and frames stay in lockstep.
                .disable::<PipelinedRenderingPlugin>(),
        )
        .init_resource::<LastCapture>()
        .init_resource::<FrameCaptures>();

        let mut image =
            Image::new_target_texture(size.x, size.y, TextureFormat::Rgba8UnormSrgb, None);
        image.asset_usage = RenderAssetUsages::RENDER_WORLD;
        let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
        app.insert_resource(TestRenderTarget(target.clone()));

        setup(&mut app);

        app.finish();
        app.cleanup();

        Self {
            sub_apps: std::mem::take(app.sub_apps_mut()),
            target,
            frame: 0,
        }
    }

    pub fn world_mut(&mut self) -> &mut World {
        self.sub_apps.main.world_mut()
    }

    pub fn render_world_mut(&mut self) -> &mut World {
        self.sub_apps
            .sub_apps
            .get_mut(&RenderApp.intern())
            .expect("render sub app")
            .world_mut()
    }

    /// Runs one frame and waits for the GPU to finish it.
    pub fn update(&mut self) {
        self.sub_apps.update();
        self.sub_apps
            .main
            .world()
            .resource::<RenderDevice>()
            .wgpu_device()
            .poll(PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .expect("GPU poll failed");
        self.frame += 1;
    }

    pub fn run_frames(&mut self, frames: u32) {
        for _ in 0..frames {
            self.update();
        }
    }

    /// Captures the render target, running the frames needed for the readback.
    pub fn capture(&mut self) -> Image {
        let target = self.target.clone();
        self.world_mut().resource_mut::<LastCapture>().0 = None;
        self.world_mut().spawn(Screenshot::image(target)).observe(
            |captured: On<ScreenshotCaptured>, mut last: ResMut<LastCapture>| {
                last.0 = Some(captured.image.clone());
            },
        );
        for _ in 0..MAX_READBACK_FRAMES {
            self.update();
            if let Some(image) = self.world_mut().resource_mut::<LastCapture>().0.take() {
                return image;
            }
        }
        panic!("screenshot readback did not complete within {MAX_READBACK_FRAMES} frames");
    }

    /// Runs `frames` frames and captures **each** of them; returns `(frame number, image)` pairs in
    /// frame order. Frame numbers start at 1 for the app's first update.
    pub fn capture_frames(&mut self, frames: u32) -> Vec<(u32, Image)> {
        self.world_mut().resource_mut::<FrameCaptures>().0.clear();
        for _ in 0..frames {
            let target = self.target.clone();
            let tag = self.frame + 1;
            self.world_mut()
                .spawn((Screenshot::image(target), FrameTag(tag)))
                .observe(
                    |captured: On<ScreenshotCaptured>,
                     tags: Query<&FrameTag>,
                     mut captures: ResMut<FrameCaptures>| {
                        let tag = tags.get(captured.entity).map_or(0, |t| t.0);
                        captures.0.push((tag, captured.image.clone()));
                    },
                );
            self.update();
        }
        // Let the last readbacks come back.
        for _ in 0..MAX_READBACK_FRAMES {
            if self.world_mut().resource::<FrameCaptures>().0.len() as u32 >= frames {
                break;
            }
            self.update();
        }
        let mut captures = std::mem::take(&mut self.world_mut().resource_mut::<FrameCaptures>().0);
        captures.sort_by_key(|(frame, _)| *frame);
        captures
    }

    /// Captures one frame after another until `ready` accepts one, for at most `max_frames`
    /// frames (asset and shader loading is asynchronous, pipeline compilation is not).
    pub fn capture_when(&mut self, max_frames: u32, ready: impl Fn(&Image) -> bool) -> Image {
        let start = self.frame;
        loop {
            let image = self.capture();
            if ready(&image) {
                return image;
            }
            assert!(
                self.frame - start < max_frames,
                "scene not ready after {max_frames} frames"
            );
        }
    }
}

/// The image every test camera must render into: `RenderTarget::Image(target.0.clone().into())`.
#[derive(Resource, Clone)]
pub struct TestRenderTarget(pub Handle<Image>);

impl TestRenderTarget {
    pub fn render_target(&self) -> RenderTarget {
        RenderTarget::Image(self.0.clone().into())
    }
}

/// Linear RGB of a pixel.
pub fn pixel(image: &Image, x: u32, y: u32) -> LinearRgba {
    image
        .get_color_at(x, y)
        .expect("pixel out of bounds")
        .to_linear()
}

/// Mean luminance of the pixels in `[x0, x1) × [y0, y1)`.
pub fn mean_luminance(image: &Image, (x0, x1): (u32, u32), (y0, y1): (u32, u32)) -> f32 {
    let mut sum = 0.0;
    for y in y0..y1 {
        for x in x0..x1 {
            let c = pixel(image, x, y);
            sum += 0.2126 * c.red + 0.7152 * c.green + 0.0722 * c.blue;
        }
    }
    sum / ((x1 - x0) * (y1 - y0)) as f32
}

/// Writes `image` to `target/tmp/test-output/<name>.png` and returns the path.
pub fn save(image: &Image, name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("test-output");
    std::fs::create_dir_all(&dir).expect("create test output dir");
    let path = dir.join(format!("{name}.png"));
    image
        .clone()
        .try_into_dynamic()
        .expect("convert capture")
        .to_rgba8()
        .save(&path)
        .expect("write capture");
    path
}

/// A flat point cloud asset (a single chunk, no server) made of `positions`.
pub fn flat_point_cloud(world: &mut World, positions: Vec<Vec3>) -> Handle<PointCloud> {
    let point_count = positions.len();
    let (min, max) = positions.iter().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(min, max), &p| (min.min(p), max.max(p)),
    );
    let aabb = Aabb::from_min_max(min, max);
    let mut mesh = Mesh::new(PrimitiveTopology::PointList, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    let vertex_buffer_size = mesh.get_vertex_buffer_size();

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
