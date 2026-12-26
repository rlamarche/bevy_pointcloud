//! Point cloud viewer: open a local file or a URL, from the command line, the panel or by dropping
//! a file on the window. This is also the web demo (`./build_wasm.sh viewer`).
//!
//! Supported inputs:
//! - `.copc.laz` (streamed with HTTP range requests or from disk);
//! - `.las` / `.laz` (loaded at once);
//! - with the `potree` feature, Potree 2 octrees: a directory containing `metadata.json`, or the URL
//!   of that directory or of its `metadata.json`.
//!
//! Run with:
//! `cargo run --release --example viewer --features copc,potree -- [path|url] [--gpu-mib N] [--cpu-mib N] [--wayland]`
//!
//! On the web, the cloud to open comes from the `?url=` query parameter of the page and defaults
//! to the Heidentor of the online demo.
//!
//! Linux: winit only supports file drag & drop on X11, so under a Wayland session the viewer runs
//! through `XWayland` unless `--wayland` is given (native Wayland, no drag & drop).
//!
//! Frames are only rendered when something changes (input, streaming, animation), unless "Render on
//! demand" is unchecked.
//!
//! The panel also controls the material (unlit or PBR, X-Ray), the sun and its shadows, and a
//! ground plane whose height is relative to the cloud bounds.
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `Enter` in the URL field: open,
//! `M`: material, `Space`: animate the sun, `B`: node bounds, `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use bevy::{
    asset::io::web::WebAssetPlugin,
    camera::primitives::Aabb,
    feathers::{
        controls::{FeathersTextInput, FeathersTextInputContainer},
        theme::ThemeBackgroundColor,
        tokens,
    },
    input_focus::InputFocus,
    prelude::*,
    text::{EditableText, TextEdit},
    window::{PresentMode, RequestRedraw},
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
#[cfg(feature = "potree")]
use bevy_pointcloud::potree::{PotreeAssetSource, PotreeLoader};
use bevy_pointcloud::{
    las::LasLoaderSettings, prelude::*, render::SplatMeshes, ByteSource, CopcLoader, HttpSource,
    PointCloudServerSettings, RenderMode, RenderModes,
};

use crate::common::prelude::*;

const MIB: usize = 1024 * 1024;

/// Opened on the web when the page has no `?url=` parameter: the Heidentor of the online demo
/// (<https://rlamarche.github.io/bevy_pointcloud/>).
#[cfg(target_arch = "wasm32")]
const WEB_DEFAULT_URL: &str =
    "https://pub-e2043f8abc6f45d983f8f77641ea772e.r2.dev/potree/heidentor/metadata.json";

/// A point cloud to open.
#[derive(Debug, Clone)]
enum Source {
    Path(PathBuf),
    Url(String),
}

impl Source {
    fn parse(input: &str) -> Option<Self> {
        let input = input.trim();
        if input.is_empty() {
            None
        } else if input.starts_with("http://") || input.starts_with("https://") {
            Some(Self::Url(input.to_owned()))
        } else {
            Some(Self::Path(input.into()))
        }
    }

    /// Short name for messages.
    fn name(&self) -> String {
        match self {
            Self::Path(path) => path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
            Self::Url(url) => {
                let path = url
                    .split(['?', '#'])
                    .next()
                    .unwrap_or(url)
                    .trim_end_matches('/');
                // `.../heidentor/metadata.json` is better named after its directory.
                let path = path.strip_suffix("/metadata.json").unwrap_or(path);
                path.rsplit('/').next().unwrap_or(path).to_owned()
            }
        }
    }

    fn to_input(&self) -> String {
        match self {
            Self::Path(path) => path.display().to_string(),
            Self::Url(url) => url.clone(),
        }
    }
}

/// Command line options.
#[derive(Debug)]
struct Args {
    source: Option<Source>,
    gpu_mib: usize,
    cpu_mib: usize,
    /// Keep the native Wayland backend (no file drag & drop).
    wayland: bool,
}

impl Args {
    fn parse() -> Result<Self, String> {
        let mut args = Self {
            source: web_source(),
            // The web build is limited to 1 GiB of memory (see `build_wasm.sh`).
            gpu_mib: if cfg!(target_arch = "wasm32") {
                256
            } else {
                1024
            },
            cpu_mib: if cfg!(target_arch = "wasm32") {
                384
            } else {
                2048
            },
            wayland: false,
        };
        let mut iter = std::env::args().skip(1);
        while let Some(arg) = iter.next() {
            let mut number = |name: &str| -> Result<usize, String> {
                iter.next()
                    .and_then(|value| value.parse().ok())
                    .ok_or_else(|| format!("{name} expects a number of MiB"))
            };
            match arg.as_str() {
                "--gpu-mib" => args.gpu_mib = number("--gpu-mib")?,
                "--cpu-mib" => args.cpu_mib = number("--cpu-mib")?,
                "--wayland" => args.wayland = true,
                _ if arg.starts_with("--") => return Err(format!("unknown option {arg}")),
                _ => args.source = Source::parse(&arg),
            }
        }
        Ok(args)
    }
}

/// On the web: the `?url=` query parameter of the page, or the demo point cloud.
#[cfg(target_arch = "wasm32")]
fn web_source() -> Option<Source> {
    let url = web_sys::window()
        .and_then(|window| window.location().search().ok())
        .and_then(|search| web_sys::UrlSearchParams::new_with_str(&search).ok())
        .and_then(|params| params.get("url"));
    Source::parse(url.as_deref().unwrap_or(WEB_DEFAULT_URL))
}

#[cfg(not(target_arch = "wasm32"))]
fn web_source() -> Option<Source> {
    None
}

/// winit (0.30) implements file drag & drop on X11 but not on Wayland: when both are available,
/// hide the Wayland display so that winit falls back to `XWayland`.
#[expect(unsafe_code, reason = "`remove_var` before any other thread exists")]
fn prefer_x11_for_drag_and_drop() {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var_os("DISPLAY").is_some() {
        // SAFETY: called at the very start of `main`, before any other thread is spawned.
        unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
        eprintln!(
            "viewer: using XWayland for file drag & drop (winit has no Wayland support for it); \
             pass --wayland to keep the native backend"
        );
    }
}

/// Point cloud to open at startup.
#[derive(Resource)]
struct InitialSource(Option<Source>);

/// The path / URL text field.
#[derive(Component, Default, Clone)]
struct SourceInput;

/// Materials the cloud can be rendered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum MaterialKind {
    /// Colors as they are, no lighting (best with Eye Dome Lighting).
    #[default]
    Unlit,
    /// Lit by the sun and the environment.
    Pbr,
}

/// Materials and splat mesh shared by every loaded cloud.
#[derive(Resource)]
struct SharedState {
    unlit_material: Handle<SimplePointCloudMaterial>,
    pbr_material: Handle<StandardPointCloudMaterial>,
    material: MaterialKind,
    triangle: Handle<Mesh>,
    /// Z-up (LAS/COPC/Potree) to Y-up parent.
    root_entity: Entity,
}

/// The currently displayed point cloud.
#[derive(Component)]
struct LoadedCloud;

/// Ground plane, fitted to the bounds of the [`LoadedCloud`].
#[derive(Component)]
struct Ground;

/// Ground plane settings.
#[derive(Resource, Debug, Clone, Copy)]
struct GroundSettings {
    visible: bool,
    /// Height as a fraction of the cloud bounds: 0 at the bottom, 1 at the top.
    height: f32,
}

impl Default for GroundSettings {
    fn default() -> Self {
        Self {
            visible: true,
            height: 0.0,
        }
    }
}

/// Centered message ("drop a file…", loading errors).
#[derive(Component, Default, Clone)]
struct MessageText;

/// Hides the message once elapsed (`None`: stays until replaced).
#[derive(Resource, Default)]
struct MessageTimer(Option<Timer>);

fn main() -> AppExit {
    let args = match Args::parse() {
        Ok(args) => args,
        Err(error) => {
            eprintln!(
                "{error}\nusage: viewer [file.las|file.laz|file.copc.laz|potree_dir|url] \
                 [--gpu-mib N] [--cpu-mib N] [--wayland]"
            );
            return AppExit::error();
        }
    };

    if !args.wayland {
        prefer_x11_for_drag_and_drop();
    }

    App::new()
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    // LAS files are loaded through the asset server from arbitrary paths.
                    unapproved_path_mode: bevy::asset::UnapprovedPathMode::Allow,
                    ..default()
                })
                // LAS files are loaded from `http(s)://` URLs through the asset server.
                .set(WebAssetPlugin {
                    silence_startup_warning: true,
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "bevy_pointcloud — viewer".into(),
                        present_mode: PresentMode::AutoNoVsync,
                        ..default()
                    }),
                    ..default()
                }),
        )
        .add_plugins((
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
            SunPlugin { active: false },
            RenderOnDemandPlugin,
        ))
        .add_choice::<MaterialKind>()
        .add_observer(on_select_material)
        .init_resource::<GroundSettings>()
        .insert_resource(PointCloudServerSettings {
            max_size: args.gpu_mib * MIB,
            max_cpu_size: args.cpu_mib.max(args.gpu_mib) * MIB,
            max_frame_upload_size: Some(8 * MIB),
            max_concurrent_hierarchy_load_task: 4,
            max_concurrent_chunks_load_task: 8,
            ..default()
        })
        .insert_resource(InitialSource(args.source))
        .init_resource::<MessageTimer>()
        .add_systems(
            Startup,
            (setup, (setup_ui, open_initial_source).after(setup)),
        )
        .add_systems(
            Update,
            (
                handle_file_drop,
                init_source_input,
                submit_source_input,
                expire_message,
                cycle_material.run_if(not(is_typing)),
                fit_ground,
            ),
        )
        .add_systems(Last, request_frames)
        .run()
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut ground_materials: ResMut<Assets<StandardMaterial>>,
    mut unlit_materials: ResMut<Assets<SimplePointCloudMaterial>>,
    mut pbr_materials: ResMut<Assets<StandardPointCloudMaterial>>,
    splat_meshes: Res<SplatMeshes>,
) {
    // Initial pose; the camera is framed on the cloud once its bounds are known.
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(20.0, 20.0, 0.0).looking_at(Vec3::ZERO, Vec3::Y),
        PanOrbitCamera::default(),
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(10_000_000),
            ..default()
        },
        PointCloudViewSettings {
            render_modes: RenderModes::all(),
            edl_enabled: true,
            ..default()
        },
        Msaa::Off,
    ));

    // Sun (oriented by `SunPlugin`), casting the point cloud shadows with its own budget.
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(1_000_000),
            ..default()
        },
    ));

    // Unit plane, scaled and moved to the cloud bounds by `fit_ground`.
    commands.spawn((
        Name::new("Ground"),
        Ground,
        Mesh3d(meshes.add(Plane3d::default().mesh().size(1.0, 1.0))),
        MeshMaterial3d(ground_materials.add(StandardMaterial {
            base_color: Color::srgb(0.6, 0.6, 0.55),
            perceptual_roughness: 0.9,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
    ));

    let root_entity = commands
        .spawn((
            Name::new("Z-up to Y-up"),
            Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
            Visibility::default(),
        ))
        .id();

    commands.insert_resource(SharedState {
        unlit_material: unlit_materials.add(SimplePointCloudMaterial {
            weighted_splats: true,
            ..default()
        }),
        pbr_material: pbr_materials.add(StandardPointCloudMaterial {
            weighted_splats: true,
            ..default()
        }),
        material: MaterialKind::default(),
        triangle: splat_meshes.triangle_mesh.clone(),
        root_entity,
    });
}

fn setup_ui(mut commands: Commands, day_cycle: Res<DayCycle>) {
    // Centered message, transparent to the mouse so that it never blocks the camera.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
        Pickable::IGNORE,
        children![(
            Node {
                padding: UiRect::axes(px(16), px(10)),
                border_radius: BorderRadius::all(px(6)),
                ..default()
            },
            ThemeBackgroundColor(tokens::WINDOW_BG),
            Pickable::IGNORE,
            Visibility::Hidden,
            children![(
                Text::new(""),
                TextFont::from_font_size(18.0),
                MessageText,
                Pickable::IGNORE,
            )],
        )],
    ));

    commands.spawn_scene(panel(
        "Viewer",
        bsn_list! {
            @section("Open", true, bsn_list! {
                @FeathersTextInputContainer
                Children [
                    @FeathersTextInput
                    SourceInput
                ]
                --
                @row(bsn_list! {
                    @button("Open", |_: On<Activate>,
                                     inputs: Query<&EditableText, With<SourceInput>>,
                                     mut commands: Commands| {
                        for input in &inputs {
                            open_input(&input.value().to_string(), &mut commands);
                        }
                    })
                    --
                    @reframe_button()
                })
                --
                @hint(OPEN_HINT)
            })
            --
            @section("Rendering", true, bsn_list! {
                @choice(
                    "Material (M)",
                    vec![("Unlit", MaterialKind::Unlit), ("PBR", MaterialKind::Pbr)],
                    MaterialKind::default(),
                )
                --
                @checkbox("X-Ray", false, set_xray)
                --
                @point_size_slider::<With<LoadedCloud>>(0.1, 4.0, 1.0, 0.1, 1)
                --
                @edl_checkbox(true)
                --
                @checkbox("Weighted splats", true, set_weighted_splats)
                --
                @checkbox("Render on demand", true,
                    |change: On<ValueChange<bool>>, mut on_demand: ResMut<RenderOnDemand>| {
                        on_demand.0 = change.value;
                    }
                )
            })
            --
            @section("Ground & shadows", true, bsn_list! {
                @checkbox("Ground plane", true,
                    |change: On<ValueChange<bool>>, mut ground: ResMut<GroundSettings>| {
                        ground.visible = change.value;
                    }
                )
                --
                @slider("Ground height", 0.0, 1.0, 0.0, 0.01, 2,
                    |change: On<ValueChange<f32>>, mut ground: ResMut<GroundSettings>| {
                        ground.height = change.value;
                    }
                )
                --
                @checkbox("Shadows", true,
                    edit_components::<DirectionalLight, (), bool>(|light, enabled| {
                        light.shadow_maps_enabled = enabled;
                    })
                )
                --
                @shadow_lod_sliders(&PointCloudVisibilitySettings {
                    point_budget: Some(1_000_000),
                    ..default()
                })
                --
                @hint("Ground height is relative to the cloud bounds (0: bottom, 1: top). \
                       Both materials cast shadows; only PBR is lit by the sun.")
            })
            --
            @sun_section(&day_cycle)
            --
            @lod_section(true, &PointCloudVisibilitySettings::default())
            --
            @stats_section(true)
            --
            @hint("M: material · Space: sun · B: node bounds · H: hide panel")
        },
    ));
}

#[cfg(not(target_arch = "wasm32"))]
const OPEN_HINT: &str = "Path or URL of a .las / .laz / .copc.laz file or of a Potree directory \
                         (its metadata.json), or drop a file on the window.";
#[cfg(target_arch = "wasm32")]
const OPEN_HINT: &str = "URL of a .las / .laz / .copc.laz file or of a Potree metadata.json \
                         (the server must allow CORS and range requests).";

fn open_initial_source(initial_source: Res<InitialSource>, mut commands: Commands) {
    match &initial_source.0 {
        Some(source) => commands.queue(open_command(source.clone())),
        None => commands.queue(|world: &mut World| {
            show_message(
                world,
                "Drop a .las / .laz / .copc.laz file or a Potree directory here,\n\
                 or enter a path / URL in the panel",
                None,
            );
        }),
    }
}

/// Fills the text field with the initial source.
fn init_source_input(
    initial_source: Res<InitialSource>,
    mut inputs: Query<&mut EditableText, Added<SourceInput>>,
) {
    for mut input in &mut inputs {
        if let Some(source) = &initial_source.0 {
            input.queue_edit(TextEdit::Insert(source.to_input().into()));
        }
    }
}

/// `Enter` in the text field opens its content.
fn submit_source_input(
    keyboard: Res<ButtonInput<KeyCode>>,
    focus: Res<InputFocus>,
    inputs: Query<&EditableText, With<SourceInput>>,
    mut commands: Commands,
) {
    if keyboard.just_pressed(KeyCode::Enter)
        && let Some(input) = focus.get().and_then(|entity| inputs.get(entity).ok())
    {
        open_input(&input.value().to_string(), &mut commands);
    }
}

fn open_input(input: &str, commands: &mut Commands) {
    match Source::parse(input) {
        Some(source) => commands.queue(open_command(source)),
        None => commands.queue(|world: &mut World| {
            show_message(world, "Enter a path or a URL", Some(Duration::from_secs(2)));
        }),
    }
}

fn handle_file_drop(mut drops: MessageReader<FileDragAndDrop>, mut commands: Commands) {
    for event in drops.read() {
        match event {
            FileDragAndDrop::HoveredFile { path_buf, .. } => {
                let name = Source::Path(path_buf.clone()).name();
                commands.queue(move |world: &mut World| {
                    show_message(world, &format!("Release to open {name}"), None);
                });
            }
            FileDragAndDrop::HoveredFileCanceled { .. } => {
                commands.queue(|world: &mut World| hide_message(world));
            }
            FileDragAndDrop::DroppedFile { path_buf, .. } => {
                commands.queue(open_command(Source::Path(path_buf.clone())));
            }
        }
    }
}

/// Replaces the displayed cloud by the one at `source`.
fn open_command(source: Source) -> impl FnOnce(&mut World) {
    move |world: &mut World| match load_point_cloud(world, &source) {
        Ok(handle) => {
            let previous: Vec<Entity> = world
                .query_filtered::<Entity, With<LoadedCloud>>()
                .iter(world)
                .collect();
            for entity in previous {
                world.entity_mut(entity).despawn();
            }

            let shared_state = world.resource::<SharedState>();
            let (root, triangle, kind, unlit, pbr) = (
                shared_state.root_entity,
                shared_state.triangle.clone(),
                shared_state.material,
                shared_state.unlit_material.clone(),
                shared_state.pbr_material.clone(),
            );
            let mut cloud = world.spawn((
                Name::new(source.name()),
                LoadedCloud,
                ChildOf(root),
                PointCloud3d(handle),
                SplatSettings {
                    splat: Some(triangle),
                    point_size_mode: PointSizeMode::LocalSpace,
                    adaptive_point_size: true,
                    radius: Some(0.5),
                    ..default()
                },
                // Standing on the ground plane (at height 0).
                FrameOnLoad {
                    recenter: Recenter::OnGround,
                },
            ));
            insert_material(&mut cloud, kind, unlit, pbr);
            info!("opening {}", source.to_input());
            show_message(
                world,
                &format!("Opening {}", source.name()),
                Some(Duration::from_secs(2)),
            );
        }
        Err(error) => {
            error!("cannot open {}: {error}", source.to_input());
            show_message(
                world,
                &format!("Cannot open {}: {error}", source.name()),
                Some(Duration::from_secs(5)),
            );
        }
    }
}

fn insert_material(
    entity: &mut EntityWorldMut,
    kind: MaterialKind,
    unlit: Handle<SimplePointCloudMaterial>,
    pbr: Handle<StandardPointCloudMaterial>,
) {
    entity
        .remove::<PointCloudMaterial3d<SimplePointCloudMaterial>>()
        .remove::<PointCloudMaterial3d<StandardPointCloudMaterial>>();
    match kind {
        MaterialKind::Unlit => entity.insert(PointCloudMaterial3d(unlit)),
        MaterialKind::Pbr => entity.insert(PointCloudMaterial3d(pbr)),
    };
}

fn on_select_material(
    choice: On<Choice<MaterialKind>>,
    mut shared_state: ResMut<SharedState>,
    clouds: Query<Entity, With<LoadedCloud>>,
    mut commands: Commands,
) {
    shared_state.material = choice.0;
    let (kind, unlit, pbr) = (
        choice.0,
        shared_state.unlit_material.clone(),
        shared_state.pbr_material.clone(),
    );
    for entity in &clouds {
        let (unlit, pbr) = (unlit.clone(), pbr.clone());
        commands
            .entity(entity)
            .queue(move |mut entity: EntityWorldMut| {
                insert_material(&mut entity, kind, unlit, pbr);
            });
    }
}

fn cycle_material(
    keyboard: Res<ButtonInput<KeyCode>>,
    shared_state: Res<SharedState>,
    mut commands: Commands,
) {
    if keyboard.just_pressed(KeyCode::KeyM) {
        let next = match shared_state.material {
            MaterialKind::Unlit => MaterialKind::Pbr,
            MaterialKind::Pbr => MaterialKind::Unlit,
        };
        commands.trigger(Choice(next));
    }
}

fn set_xray(
    change: On<ValueChange<bool>>,
    shared_state: Res<SharedState>,
    mut unlit_materials: ResMut<Assets<SimplePointCloudMaterial>>,
    mut pbr_materials: ResMut<Assets<StandardPointCloudMaterial>>,
) {
    let mode = if change.value {
        RenderMode::XRay
    } else {
        RenderMode::Normal
    };
    if let Some(mut material) = unlit_materials.get_mut(&shared_state.unlit_material) {
        material.render_mode = mode;
    }
    if let Some(mut material) = pbr_materials.get_mut(&shared_state.pbr_material) {
        material.render_mode = mode;
    }
}

fn set_weighted_splats(
    change: On<ValueChange<bool>>,
    shared_state: Res<SharedState>,
    mut unlit_materials: ResMut<Assets<SimplePointCloudMaterial>>,
    mut pbr_materials: ResMut<Assets<StandardPointCloudMaterial>>,
) {
    if let Some(mut material) = unlit_materials.get_mut(&shared_state.unlit_material) {
        material.weighted_splats = change.value;
    }
    if let Some(mut material) = pbr_materials.get_mut(&shared_state.pbr_material) {
        material.weighted_splats = change.value;
    }
}

/// Scales the ground plane to the cloud footprint and moves it within the cloud height.
fn fit_ground(
    settings: Res<GroundSettings>,
    clouds: Query<(&Aabb, &GlobalTransform), With<LoadedCloud>>,
    mut ground: Single<(&mut Transform, &mut Visibility), With<Ground>>,
) {
    let (transform, visibility) = &mut *ground;
    let Some((aabb, global_transform)) = clouds.iter().next() else {
        **visibility = Visibility::Hidden;
        return;
    };

    // World-space bounds of the cloud.
    let (center, half) = (Vec3::from(aabb.center), Vec3::from(aabb.half_extents));
    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for corner in 0..8 {
        let sign = Vec3::new(
            if corner & 1 == 0 { -1.0 } else { 1.0 },
            if corner & 2 == 0 { -1.0 } else { 1.0 },
            if corner & 4 == 0 { -1.0 } else { 1.0 },
        );
        let point = global_transform.transform_point(center + sign * half);
        min = min.min(point);
        max = max.max(point);
    }

    let footprint = (max.x - min.x).max(max.z - min.z).max(1.0) * 4.0;
    let target = Transform::from_xyz(
        (min.x + max.x) / 2.0,
        min.y + settings.height * (max.y - min.y),
        (min.z + max.z) / 2.0,
    )
    .with_scale(Vec3::new(footprint, 1.0, footprint));
    if **transform != target {
        **transform = target;
    }
    let target_visibility = if settings.visible {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    if **visibility != target_visibility {
        **visibility = target_visibility;
    }
}

/// Picks the loader from the source.
fn load_point_cloud(world: &mut World, source: &Source) -> Result<Handle<PointCloud>, String> {
    match source {
        Source::Path(path) => load_path(world, path),
        Source::Url(url) => load_url(world, url),
    }
}

fn load_path(world: &mut World, path: &Path) -> Result<Handle<PointCloud>, String> {
    if cfg!(target_arch = "wasm32") {
        return Err("only URLs can be opened on the web".into());
    }
    let lowercase = path.to_string_lossy().to_lowercase();

    if path.is_dir() || lowercase.ends_with("metadata.json") {
        let directory = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        if !directory.join("metadata.json").exists() {
            return Err("not a Potree 2 directory (no metadata.json)".into());
        }
        #[cfg(feature = "potree")]
        {
            let source = PotreeAssetSource::<FileSource>::from_path(directory)
                .map_err(|error| error.to_string())?;
            return Ok(world
                .resource::<PointCloudServer>()
                .load::<PotreeLoader<_>>(source));
        }
        #[cfg(not(feature = "potree"))]
        return Err("Potree support needs the `potree` feature".into());
    }

    if lowercase.ends_with(".copc.laz") {
        let source = FileSource::open(path).map_err(|error| error.to_string())?;
        return Ok(load_copc(world, source));
    }

    if lowercase.ends_with(".las") || lowercase.ends_with(".laz") {
        if !path.is_file() {
            return Err("file not found".into());
        }
        return Ok(load_las(world, path.to_path_buf()));
    }

    Err("unsupported format (expected .las, .laz, .copc.laz or a Potree directory)".into())
}

fn load_url(world: &mut World, url: &str) -> Result<Handle<PointCloud>, String> {
    let lowercase = url.split(['?', '#']).next().unwrap_or(url).to_lowercase();

    if lowercase.ends_with(".copc.laz") {
        let source = HttpSource::open(url).map_err(|error| error.to_string())?;
        return Ok(load_copc(world, source));
    }

    if lowercase.ends_with(".las") || lowercase.ends_with(".laz") {
        return Ok(load_las(world, url.to_owned()));
    }

    // Anything else is expected to be a Potree directory or its `metadata.json`.
    #[cfg(feature = "potree")]
    {
        let source = PotreeAssetSource::<HttpSource>::from_url(url.trim_end_matches('/'))
            .map_err(|error| error.to_string())?;
        Ok(world
            .resource::<PointCloudServer>()
            .load::<PotreeLoader<_>>(source))
    }
    #[cfg(not(feature = "potree"))]
    Err(
        "unsupported URL (expected .las, .laz or .copc.laz; Potree needs the `potree` feature)"
            .into(),
    )
}

fn load_copc<S: ByteSource>(world: &mut World, source: S) -> Handle<PointCloud> {
    world
        .resource::<PointCloudServer>()
        .load_with_settings::<CopcLoader<S>>(source, |settings| {
            settings.compute_offset = true;
            settings.min_color = 0.0;
        })
}

fn load_las(
    world: &mut World,
    path: impl Into<bevy::asset::AssetPath<'static>>,
) -> Handle<PointCloud> {
    world
        .resource::<AssetServer>()
        .load_builder()
        .with_settings::<LasLoaderSettings>(|settings| {
            settings.min_color = 0.0;
            settings.max_color = 255.0;
        })
        .load(path.into())
}

fn show_message(world: &mut World, message: &str, duration: Option<Duration>) {
    let mut texts = world.query_filtered::<(&mut Text, &ChildOf), With<MessageText>>();
    let Some(parent) = texts.iter_mut(world).next().map(|(mut text, child_of)| {
        text.0 = message.to_owned();
        child_of.parent()
    }) else {
        return;
    };
    *world.entity_mut(parent).get_mut::<Visibility>().unwrap() = Visibility::Inherited;
    world.resource_mut::<MessageTimer>().0 =
        duration.map(|duration| Timer::new(duration, TimerMode::Once));
}

fn hide_message(world: &mut World) {
    let mut texts = world.query_filtered::<&ChildOf, With<MessageText>>();
    if let Some(parent) = texts.iter(world).next().map(ChildOf::parent) {
        *world.entity_mut(parent).get_mut::<Visibility>().unwrap() = Visibility::Hidden;
    }
    world.resource_mut::<MessageTimer>().0 = None;
}

fn expire_message(time: Res<Time>, mut timer: ResMut<MessageTimer>, mut commands: Commands) {
    if let Some(message_timer) = &mut timer.0
        && message_timer.tick(time.delta()).just_finished()
    {
        commands.queue(|world: &mut World| hide_message(world));
    }
}

/// Frames needed by what only the viewer has (see [`RenderOnDemandPlugin`]): messages that expire,
/// and LAS files, loaded by the asset server, which doesn't wake the app up.
fn request_frames(
    timer: Res<MessageTimer>,
    asset_server: Res<AssetServer>,
    clouds: Query<&PointCloud3d, With<LoadedCloud>>,
    mut was_loading: Local<bool>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let loading = clouds
        .iter()
        .any(|cloud| asset_server.load_state(cloud.0.id()).is_loading());
    // One more frame when loading ends, to spawn the cloud (its bounds then request the others).
    if timer.0.is_some() || loading || *was_loading {
        redraw.write(RequestRedraw);
    }
    *was_loading = loading;
}
