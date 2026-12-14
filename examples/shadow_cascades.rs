//! Shadow-only chunks streaming test.
//!
//! The Heidentor point cloud stands on a ground plane, lit by a low sun. The default camera
//! preset looks at the ground where the shadow falls, with the monument itself *outside* the
//! camera view: every chunk drawn in the shadow map is then loaded, uploaded and kept resident
//! only because of the directional light cascade visibility pass.
//!
//! What to look at:
//! - the "shadow-only" line of the HUD: nodes seen by the cascades but not by the camera. Its
//!   "renderable" count must grow, and the shadow on the ground must refine over time;
//! - press `F` to freeze the light visibility pass (`SkipPointCloudVisibility`): the shadow stops
//!   refining when moving the sun;
//! - press `S` to disable shadow maps: shadow-only counters drop to 0, and no load is requested
//!   by the light anymore.
//!
//! Run with: `cargo run --example shadow_cascades --features potree`
//!
//! Headless self-check (no window, the camera renders to an image; exits with an error code on
//! failure): `cargo run --example shadow_cascades --features potree -- --headless`. It waits for
//! all cascade-visible (shadow-only) nodes to become renderable while the camera sees none of the
//! monument, then disables shadow maps and checks that the light pass no longer sees anything.

#![recursion_limit = "256"]

mod common;

use std::{f32::consts::PI, time::Duration};

use bevy::{
    app::ScheduleRunnerPlugin,
    camera::{primitives::Aabb, RenderTarget},
    color::palettes::css::ORANGE,
    feathers::controls::FeathersSlider,
    platform::collections::HashSet,
    prelude::*,
    render::render_resource::TextureFormat,
    ui::Checked,
    ui_widgets::{slider_self_update, SliderPrecision, SliderStep, SliderValue},
    window::ExitCondition,
    winit::WinitPlugin,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{
    potree::{PotreeAssetSource, PotreeLoader},
    prelude::*,
    CascadesVisiblePointCloudEntities, NodeId, SkipPointCloudVisibility,
    VisiblePointCloudOctreeEntities,
};

use crate::common::prelude::*;

/// Sun direction, in degrees.
#[derive(Resource)]
struct Sun {
    azimuth: f32,
    elevation: f32,
}

impl Default for Sun {
    fn default() -> Self {
        // Light travels towards +X: the shadow extends on the +X side of the monument.
        Self {
            azimuth: 0.0,
            elevation: 25.0,
        }
    }
}

#[derive(Resource, Default)]
struct ShowGizmos(bool);

#[derive(Component)]
struct Hud;

#[derive(Component)]
struct Monument;

/// Camera presets: (position, focus).
const PRESET_SHADOW_ONLY: (Vec3, Vec3) = (Vec3::new(32.0, 26.0, 12.0), Vec3::new(30.0, 0.0, 0.0));
const PRESET_OVERVIEW: (Vec3, Vec3) = (Vec3::new(-35.0, 25.0, 35.0), Vec3::new(12.0, 5.0, 0.0));

/// Present when running with `--headless`.
#[derive(Resource)]
struct Headless;

fn main() -> AppExit {
    let headless = std::env::args().any(|arg| arg == "--headless");

    let mut app = App::new();
    if headless {
        app.add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::from_secs_f64(
            1.0 / 60.0,
        )))
        .insert_resource(Headless)
        .add_systems(Update, headless_check);
    } else {
        app.add_plugins((DefaultPlugins, PanOrbitCameraPlugin, ExamplePlugin))
            .add_systems(Startup, setup_ui)
            .add_systems(
                Update,
                (handle_input, update_hud, draw_shadow_only_nodes, sync_controls),
            )
            .add_observer(on_camera_preset);
    }

    app.add_plugins(PointCloudPlugin::default())
        .init_resource::<Sun>()
        .init_resource::<ShowGizmos>()
        .add_systems(Startup, setup)
        .add_systems(Update, update_sun)
        .add_systems(PostUpdate, place_monument_on_ground)
        .run()
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut pc_materials: ResMut<Assets<StandardPointCloudMaterial>>,
    mut images: ResMut<Assets<Image>>,
    point_cloud_server: Res<PointCloudServer>,
    headless: Option<Res<Headless>>,
) -> Result<()> {
    // Camera, starting on the "shadow only" preset.
    let (position, focus) = PRESET_SHADOW_ONLY;
    let mut camera = commands.spawn((
        Camera3d::default(),
        Transform::from_translation(position).looking_at(focus, Vec3::Y),
        PanOrbitCamera { focus, ..default() },
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(5_000_000),
            ..default()
        },
        PointCloudViewSettings {
            render_modes: RenderModes::all(),
            ..default()
        },
    ));
    if headless.is_some() {
        // No window: render to an image so the camera still has a target size.
        let image = Image::new_target_texture(
            1280,
            720,
            TextureFormat::Rgba8Unorm,
            Some(TextureFormat::Rgba8UnormSrgb),
        );
        camera.insert(RenderTarget::Image(images.add(image).into()));
    }

    // Sun. Its own visibility settings drive the cascade traversal.
    commands.spawn((
        DirectionalLight {
            illuminance: light_consts::lux::AMBIENT_DAYLIGHT,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::default(),
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(1_000_000),
            ..default()
        },
    ));

    // Ground receiving the shadow.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(200.0, 200.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.75, 0.75, 0.7))),
        Transform::from_xyz(0.0, -0.02, 0.0),
    ));

    // Heidentor (Z-up) under a parent rotating it to Y-up.
    let point_cloud = point_cloud_server.load::<PotreeLoader<_>>(
        PotreeAssetSource::<FileSource>::from_path("assets/potree/heidentor")?,
    );
    commands.spawn((
        Transform::from_rotation(Quat::from_rotation_x(-PI / 2.0)),
        Visibility::default(),
        children![(
            Monument,
            PointCloud3d(point_cloud),
            PointCloudMaterial3d(pc_materials.add(StandardPointCloudMaterial::default())),
            SplatSettings {
                point_size_mode: PointSizeMode::LocalSpace,
                point_size: 1.0,
                adaptive_point_size: true,
                ..default()
            },
        )],
    ));

    commands.spawn((
        Hud,
        Text::default(),
        TextFont::from_font_size(15.0),
        Node {
            position_type: PositionType::Absolute,
            bottom: px(10),
            left: px(10),
            padding: UiRect::all(px(8)),
            ..default()
        },
        BackgroundColor(Color::BLACK.with_alpha(0.6)),
    ));

    Ok(())
}

/// Centers the monument on the origin, its base on the ground, once its bounds are known.
fn place_monument_on_ground(
    mut monuments: Query<(&Aabb, &mut Transform), (With<Monument>, Added<Aabb>)>,
) {
    for (aabb, mut transform) in &mut monuments {
        // Local (point cloud, Z-up) coordinates: the parent rotation maps Z to world Y.
        transform.translation = Vec3::new(
            -aabb.center.x,
            -aabb.center.y,
            -(aabb.center.z - aabb.half_extents.z),
        );
    }
}

fn handle_input(
    keyboard: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut sun: ResMut<Sun>,
    mut show_gizmos: ResMut<ShowGizmos>,
    mut lights: Query<
        (
            Entity,
            &mut DirectionalLight,
            &mut PointCloudVisibilitySettings,
            Has<SkipPointCloudVisibility>,
        ),
        Without<Camera>,
    >,
    mut commands: Commands,
) {
    if keyboard.just_pressed(KeyCode::Digit1) {
        commands.trigger(CameraPreset(PRESET_SHADOW_ONLY));
    } else if keyboard.just_pressed(KeyCode::Digit2) {
        commands.trigger(CameraPreset(PRESET_OVERVIEW));
    }

    // Sun direction (degrees per second).
    let step = 30.0 * time.delta_secs();
    if keyboard.pressed(KeyCode::ArrowLeft) {
        sun.azimuth -= step;
    }
    if keyboard.pressed(KeyCode::ArrowRight) {
        sun.azimuth += step;
    }
    if keyboard.pressed(KeyCode::ArrowUp) {
        sun.elevation = (sun.elevation + step).min(89.0);
    }
    if keyboard.pressed(KeyCode::ArrowDown) {
        sun.elevation = (sun.elevation - step).max(5.0);
    }

    if keyboard.just_pressed(KeyCode::KeyG) {
        show_gizmos.0 = !show_gizmos.0;
    }

    for (entity, mut light, mut settings, frozen) in &mut lights {
        if keyboard.just_pressed(KeyCode::KeyS) {
            light.shadow_maps_enabled = !light.shadow_maps_enabled;
        }
        if keyboard.just_pressed(KeyCode::KeyF) {
            if frozen {
                commands.entity(entity).remove::<SkipPointCloudVisibility>();
            } else {
                commands.entity(entity).insert(SkipPointCloudVisibility);
            }
        }
        let budget = settings.point_budget.unwrap_or(1_000_000);
        if keyboard.any_just_pressed([KeyCode::Equal, KeyCode::NumpadAdd]) {
            settings.point_budget = Some(budget.saturating_mul(2));
        }
        if keyboard.any_just_pressed([KeyCode::Minus, KeyCode::NumpadSubtract]) {
            settings.point_budget = Some((budget / 2).max(10_000));
        }
    }
}

/// Moves the orbit camera to a (position, focus) preset.
#[derive(Event, Clone, Copy)]
struct CameraPreset((Vec3, Vec3));

fn on_camera_preset(preset: On<CameraPreset>, mut cameras: Query<&mut PanOrbitCamera>) {
    let (position, focus) = preset.0;
    for mut camera in &mut cameras {
        let offset = position - focus;
        let radius = offset.length();
        camera.target_focus = focus;
        camera.target_radius = radius;
        camera.target_yaw = offset.x.atan2(offset.z);
        camera.target_pitch = (offset.y / radius).asin();
    }
}

/// Controls kept in sync with the keyboard shortcuts.
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
enum Control {
    #[default]
    Azimuth,
    Elevation,
    LightBudget,
    ShadowMaps,
    Freeze,
    Gizmos,
}

fn setup_ui(mut commands: Commands, sun: Res<Sun>) {
    let (azimuth, elevation) = (sun.azimuth, sun.elevation);
    commands.spawn_scene(panel(
        "Shadow cascades",
        bsn_list! {
            @section("Camera", true, bsn_list! {
                @row(bsn_list! {
                    @button("Shadow only (1)", |_: On<Activate>, mut commands: Commands| {
                        commands.trigger(CameraPreset(PRESET_SHADOW_ONLY));
                    })
                    --
                    @button("Overview (2)", |_: On<Activate>, mut commands: Commands| {
                        commands.trigger(CameraPreset(PRESET_OVERVIEW));
                    })
                })
            })
            --
            @section("Sun (arrows)", true, bsn_list! {
                @label_row("Azimuth", bsn_list! {
                    @FeathersSlider { @min: -180.0, @max: 180.0 }
                    Control::Azimuth
                    SliderValue({azimuth})
                    SliderStep(1.0)
                    SliderPrecision(0)
                    on(slider_self_update)
                    on(|change: On<ValueChange<f32>>, mut sun: ResMut<Sun>| sun.azimuth = change.value)
                })
                --
                @label_row("Elevation", bsn_list! {
                    @FeathersSlider { @min: 5.0, @max: 89.0 }
                    Control::Elevation
                    SliderValue({elevation})
                    SliderStep(1.0)
                    SliderPrecision(0)
                    on(slider_self_update)
                    on(|change: On<ValueChange<f32>>, mut sun: ResMut<Sun>| sun.elevation = change.value)
                })
            })
            --
            @section("Light pass", true, bsn_list! {
                @checkbox("Shadow maps (S)", true,
                    |change: On<ValueChange<bool>>, mut lights: Query<&mut DirectionalLight>| {
                        for mut light in &mut lights {
                            light.shadow_maps_enabled = change.value;
                        }
                    }
                )
                Control::ShadowMaps
                --
                @checkbox("Freeze light visibility (F)", false,
                    |change: On<ValueChange<bool>>, lights: Query<Entity, With<DirectionalLight>>, mut commands: Commands| {
                        for light in &lights {
                            if change.value {
                                commands.entity(light).insert(SkipPointCloudVisibility);
                            } else {
                                commands.entity(light).remove::<SkipPointCloudVisibility>();
                            }
                        }
                    }
                )
                Control::Freeze
                --
                @checkbox("Shadow-only node bounds (G)", false,
                    |change: On<ValueChange<bool>>, mut show: ResMut<ShowGizmos>| show.0 = change.value
                )
                Control::Gizmos
                --
                @label_row("Light budget (M) (+/-)", bsn_list! {
                    @FeathersSlider { @min: 0.01, @max: 16.0 }
                    Control::LightBudget
                    SliderValue(1.0)
                    SliderStep(0.01)
                    SliderPrecision(2)
                    on(slider_self_update)
                    on(|change: On<ValueChange<f32>>, mut lights: Query<&mut PointCloudVisibilitySettings, With<DirectionalLight>>| {
                        if change.is_final {
                            for mut settings in &mut lights {
                                settings.point_budget = Some((change.value * 1e6) as usize);
                            }
                        }
                    })
                })
            })
            --
            @hint("H: hide panel · B: all visible node bounds")
        },
    ));
}

/// Reflects keyboard-driven changes in the panel controls.
fn sync_controls(
    sun: Res<Sun>,
    show_gizmos: Res<ShowGizmos>,
    lights: Query<
        (&DirectionalLight, Ref<PointCloudVisibilitySettings>, Has<SkipPointCloudVisibility>),
        Without<Camera>,
    >,
    controls: Query<(Entity, &Control, Option<&SliderValue>, Has<Checked>)>,
    mut commands: Commands,
) {
    let Some((light, settings, frozen)) = lights.iter().next() else {
        return;
    };
    for (entity, control, slider, checked) in &controls {
        // Sliders are only synced when their source changes, so that dragging them (budget
        // applied on release) is not undone every frame.
        let value = match control {
            Control::Azimuth | Control::Elevation if !sun.is_changed() => continue,
            Control::LightBudget if !settings.is_changed() => continue,
            Control::Azimuth => sun.azimuth,
            Control::Elevation => sun.elevation,
            Control::LightBudget => settings.point_budget.unwrap_or_default() as f32 / 1e6,
            Control::ShadowMaps | Control::Freeze | Control::Gizmos => {
                let expected = match control {
                    Control::ShadowMaps => light.shadow_maps_enabled,
                    Control::Freeze => frozen,
                    _ => show_gizmos.0,
                };
                if expected && !checked {
                    commands.entity(entity).insert(Checked);
                } else if !expected && checked {
                    commands.entity(entity).remove::<Checked>();
                }
                continue;
            }
        };
        if slider.is_some_and(|slider| (slider.0 - value).abs() > 1e-3) {
            commands.entity(entity).insert(SliderValue(value));
        }
    }
}

fn update_sun(sun: Res<Sun>, mut lights: Query<&mut Transform, With<DirectionalLight>>) {
    let (azimuth, elevation) = (sun.azimuth.to_radians(), sun.elevation.to_radians());
    // Direction the light travels along.
    let direction = Vec3::new(
        elevation.cos() * azimuth.cos(),
        -elevation.sin(),
        elevation.cos() * azimuth.sin(),
    );
    for mut transform in &mut lights {
        *transform = Transform::default().looking_to(direction, Vec3::Y);
    }
}

/// Visible / renderable node counts of a view.
#[derive(Default)]
struct Counts {
    visible: HashSet<(Entity, NodeId)>,
    renderable: HashSet<(Entity, NodeId)>,
}

impl Counts {
    fn add(&mut self, octree_entities: &VisiblePointCloudOctreeEntities) {
        for (&entity, point_cloud) in &octree_entities.entities {
            for node in &point_cloud.node_entities {
                self.visible.insert((entity, node.id));
                if node.mesh_asset_id.is_some() {
                    self.renderable.insert((entity, node.id));
                }
            }
        }
    }
}

fn view_counts(
    cameras: &Query<&VisiblePointCloudOctreeEntities, With<Camera>>,
    lights: &Query<&CascadesVisiblePointCloudEntities>,
) -> (Counts, Counts) {
    let mut camera = Counts::default();
    for octree_entities in cameras {
        camera.add(octree_entities);
    }
    let mut light = Counts::default();
    for cascades in lights {
        for (_, octree_entities) in cascades.entities.values().flatten() {
            light.add(octree_entities);
        }
    }
    (camera, light)
}

fn update_hud(
    sun: Res<Sun>,
    cameras: Query<&VisiblePointCloudOctreeEntities, With<Camera>>,
    lights: Query<&CascadesVisiblePointCloudEntities>,
    light_settings: Query<
        (
            &DirectionalLight,
            &PointCloudVisibilitySettings,
            Has<SkipPointCloudVisibility>,
        ),
        Without<Camera>,
    >,
    chunks: Res<Assets<PointCloudChunk>>,
    mut hud: Single<&mut Text, With<Hud>>,
    time: Res<Time>,
    mut log_timer: Local<Option<Timer>>,
) {
    let (camera, light) = view_counts(&cameras, &lights);
    let shadow_only = light.visible.difference(&camera.visible).count();
    let shadow_only_renderable = light.renderable.difference(&camera.visible).count();

    let (cpu, gpu) = chunks.iter().fold((0, 0), |(cpu, gpu), (_, chunk)| {
        (
            cpu + chunk.mesh.is_some() as usize,
            gpu + chunk.mesh_handle.is_some() as usize,
        )
    });

    let (shadows, budget, frozen) = light_settings
        .iter()
        .next()
        .map(|(light, settings, frozen)| {
            (
                light.shadow_maps_enabled,
                settings.point_budget.unwrap_or_default(),
                frozen,
            )
        })
        .unwrap_or_default();

    // Also log the counters periodically, to compare runs without looking at the screen.
    let log_timer = log_timer.get_or_insert_with(|| Timer::from_seconds(2.0, TimerMode::Repeating));
    if log_timer.tick(time.delta()).just_finished() {
        info!(
            "camera {}/{} | cascades {}/{} | shadow-only {}/{} (visible/renderable) | chunks CPU {} GPU {}",
            camera.visible.len(),
            camera.renderable.len(),
            light.visible.len(),
            light.renderable.len(),
            shadow_only,
            shadow_only_renderable,
            cpu,
            gpu,
        );
    }

    hud.0 = format!(
        "[1] preset shadow only  [2] preset overview  [arrows] sun  [S] shadows  \
         [F] freeze light pass  [+/-] light budget  [G] shadow-only gizmos\n\n\
         sun: azimuth {:.0} deg, elevation {:.0} deg | shadows: {} | light pass: {} | \
         light budget: {} points\n\n\
         nodes            visible  renderable\n\
         camera           {:>7}  {:>10}\n\
         light cascades   {:>7}  {:>10}\n\
         shadow-only      {:>7}  {:>10}\n\n\
         chunks: {} CPU-resident, {} GPU-resident",
        sun.azimuth,
        sun.elevation,
        if shadows { "on" } else { "off" },
        if frozen { "FROZEN" } else { "running" },
        budget,
        camera.visible.len(),
        camera.renderable.len(),
        light.visible.len(),
        light.renderable.len(),
        shadow_only,
        shadow_only_renderable,
        cpu,
        gpu,
    );
}

/// Draws the bounds of renderable nodes seen by the light cascades only.
fn draw_shadow_only_nodes(
    show_gizmos: Res<ShowGizmos>,
    cameras: Query<&VisiblePointCloudOctreeEntities, With<Camera>>,
    lights: Query<&CascadesVisiblePointCloudEntities>,
    point_clouds: Res<Assets<PointCloud>>,
    entities: Query<(&GlobalTransform, &PointCloud3d)>,
    mut gizmos: Gizmos,
) {
    if !show_gizmos.0 {
        return;
    }
    let (camera, light) = view_counts(&cameras, &lights);
    for &(entity, node_id) in light.renderable.difference(&camera.visible) {
        let Ok((global_transform, point_cloud)) = entities.get(entity) else {
            continue;
        };
        let Some(node) = point_clouds
            .get(&point_cloud.0)
            .and_then(|point_cloud| point_cloud.topology.as_octree())
            .and_then(|octree| octree.get_node(node_id))
        else {
            continue;
        };
        if let Some(aabb) = &node.aabb {
            let local = Transform::from_translation(aabb.center.into())
                .with_scale((aabb.half_extents * 2.0).into());
            gizmos.cube(global_transform.mul_transform(local), ORANGE);
        }
    }
}

#[derive(Default)]
enum HeadlessPhase {
    /// Waiting for all cascade-visible nodes to be renderable, with the camera seeing none.
    #[default]
    WaitShadowOnly,
    /// Shadow maps disabled since the given frame count.
    ShadowsDisabled(u32),
}

/// Self-check of the headless mode, exits with an error on failure or timeout.
fn headless_check(
    time: Res<Time<Real>>,
    cameras: Query<&VisiblePointCloudOctreeEntities, With<Camera>>,
    lights: Query<&CascadesVisiblePointCloudEntities>,
    mut dir_lights: Query<&mut DirectionalLight>,
    chunks: Res<Assets<PointCloudChunk>>,
    mut phase: Local<HeadlessPhase>,
    mut stable_frames: Local<u32>,
    mut frame: Local<u32>,
    mut exit: MessageWriter<AppExit>,
) {
    const TIMEOUT_SECS: f32 = 60.0;
    /// Consecutive frames the shadow-only condition must hold.
    const STABLE_FRAMES: u32 = 60;
    /// Frames to wait after disabling shadow maps.
    const SHADOWS_OFF_FRAMES: u32 = 30;

    *frame += 1;
    let (camera, light) = view_counts(&cameras, &lights);
    let shadow_only_renderable = light.renderable.difference(&camera.visible).count();

    match *phase {
        HeadlessPhase::WaitShadowOnly => {
            // Every node the cascades want must end up loaded and uploaded (not just the root,
            // which the camera pass alone already loads).
            if camera.visible.is_empty()
                && light.visible.len() > 1
                && light.renderable.len() == light.visible.len()
            {
                *stable_frames += 1;
            } else {
                *stable_frames = 0;
            }

            if *stable_frames >= STABLE_FRAMES {
                let gpu = chunks
                    .iter()
                    .filter(|(_, chunk)| chunk.mesh_handle.is_some())
                    .count();
                info!(
                    "OK: {shadow_only_renderable} shadow-only renderable nodes, camera sees none, \
                     {gpu} GPU-resident chunks ({:.1}s)",
                    time.elapsed_secs()
                );
                for mut light in &mut dir_lights {
                    light.shadow_maps_enabled = false;
                }
                *phase = HeadlessPhase::ShadowsDisabled(*frame);
            } else if time.elapsed_secs() > TIMEOUT_SECS {
                error!(
                    "FAILED: timeout waiting for cascade-visible nodes to be renderable (camera visible: {}, cascades \
                     visible/renderable: {}/{}, shadow-only renderable: {shadow_only_renderable})",
                    camera.visible.len(),
                    light.visible.len(),
                    light.renderable.len(),
                );
                exit.write(AppExit::error());
            }
        }
        HeadlessPhase::ShadowsDisabled(since) => {
            if *frame - since < SHADOWS_OFF_FRAMES {
                return;
            }
            if light.visible.is_empty() {
                info!("OK: shadow maps disabled, the light pass sees no node");
                info!("SUCCESS");
                exit.write(AppExit::Success);
            } else {
                error!(
                    "FAILED: shadow maps disabled but the light pass still sees {} nodes",
                    light.visible.len()
                );
                exit.write(AppExit::error());
            }
        }
    }
}
