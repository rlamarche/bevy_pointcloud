//! Point cloud viewer: open a file from the command line or drop it on the window.
//!
//! Supported inputs: `.copc.laz` (streamed), `.las` / `.laz` (loaded at once) and, with the
//! `potree` feature, Potree 2 directories (containing `metadata.json`).
//!
//! Run with:
//! `cargo run --release --example viewer --features copc,potree -- [path] [--gpu-mib N] [--cpu-mib N]`
//!
//! Controls: orbit (left), pan (right), zoom (wheel), `B`: node bounds, `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    time::Duration,
};

use bevy::{
    dev_tools::diagnostics_overlay::{DiagnosticsOverlay, DiagnosticsOverlayPlugin},
    diagnostic::FrameTimeDiagnosticsPlugin,
    feathers::{theme::ThemeBackgroundColor, tokens},
    prelude::*,
    window::PresentMode,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
#[cfg(feature = "potree")]
use bevy_pointcloud::potree::{PotreeAssetSource, PotreeLoader};
use bevy_pointcloud::{
    las::LasLoaderSettings, prelude::*, render::SplatMeshes, CopcLoader,
    PointCloudServerSettings, PointCloudVisiblityPlugin, RenderModes,
};

use crate::common::{prelude::*, stats::stats_section};

const MIB: usize = 1024 * 1024;

/// Command line options.
#[derive(Debug)]
struct Args {
    path: Option<PathBuf>,
    gpu_mib: usize,
    cpu_mib: usize,
}

impl Args {
    fn parse() -> Result<Self, String> {
        let mut args = Self {
            path: None,
            gpu_mib: 1024,
            cpu_mib: 2048,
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
                _ if arg.starts_with("--") => return Err(format!("unknown option {arg}")),
                _ => args.path = Some(arg.into()),
            }
        }
        Ok(args)
    }
}

/// File to open at startup.
#[derive(Resource)]
struct InitialPath(Option<PathBuf>);

/// Material and splat mesh shared by every loaded cloud.
#[derive(Resource)]
struct SharedState {
    material: Handle<SimplePointCloudMaterial>,
    triangle: Handle<Mesh>,
    /// Z-up (LAS/COPC/Potree) to Y-up parent.
    root_entity: Entity,
}

/// The currently displayed point cloud.
#[derive(Component)]
struct LoadedCloud;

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
                "{error}\nusage: viewer [file.las|file.laz|file.copc.laz|potree_dir] \
                 [--gpu-mib N] [--cpu-mib N]"
            );
            return AppExit::error();
        }
    };

    App::new()
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    // LAS files are loaded through the asset server from arbitrary paths.
                    unapproved_path_mode: bevy::asset::UnapprovedPathMode::Allow,
                    ..default()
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
            FrameTimeDiagnosticsPlugin::default(),
            DiagnosticsOverlayPlugin,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
        ))
        .insert_resource(PointCloudServerSettings {
            max_size: args.gpu_mib * MIB,
            max_cpu_size: args.cpu_mib.max(args.gpu_mib) * MIB,
            max_frame_upload_size: Some(8 * MIB),
            max_concurrent_hierarchy_load_task: 4,
            max_concurrent_chunks_load_task: 8,
            ..default()
        })
        .insert_resource(InitialPath(args.path))
        .init_resource::<MessageTimer>()
        .add_systems(Startup, (setup, (setup_ui, open_initial_path).after(setup)))
        .add_systems(Update, (handle_file_drop, expire_message))
        .run()
}

fn setup(
    mut commands: Commands,
    mut materials: ResMut<Assets<SimplePointCloudMaterial>>,
    splat_meshes: Res<SplatMeshes>,
) {
    commands.spawn(DiagnosticsOverlay {
        title: Cow::Borrowed("Statistics"),
        items: vec![
            FrameTimeDiagnosticsPlugin::FPS.into(),
            FrameTimeDiagnosticsPlugin::FRAME_TIME.into(),
            PointCloudVisiblityPlugin::VISIBILITY_CHECK_TIME.into(),
            PointCloudVisiblityPlugin::BUDGET.into(),
        ],
    });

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

    let root_entity = commands
        .spawn((
            Name::new("Z-up to Y-up"),
            Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
            Visibility::default(),
        ))
        .id();

    commands.insert_resource(SharedState {
        material: materials.add(SimplePointCloudMaterial {
            weighted_splats: true,
            ..default()
        }),
        triangle: splat_meshes.triangle_mesh.clone(),
        root_entity,
    });
}

fn setup_ui(mut commands: Commands) {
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
            @section("Rendering", true, bsn_list! {
                @slider("Point size", 0.1, 4.0, 1.0, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut splats: Query<&mut SplatSettings, With<LoadedCloud>>| {
                        for mut splat in &mut splats {
                            splat.point_size = change.value;
                        }
                    }
                )
                --
                @checkbox("Eye Dome Lighting", true,
                    |change: On<ValueChange<bool>>, mut views: Query<&mut PointCloudViewSettings>| {
                        for mut view in &mut views {
                            view.edl_enabled = change.value;
                        }
                    }
                )
                --
                @checkbox("Weighted splats", true,
                    |change: On<ValueChange<bool>>,
                     shared_state: Res<SharedState>,
                     mut materials: ResMut<Assets<SimplePointCloudMaterial>>| {
                        if let Some(mut material) = materials.get_mut(&shared_state.material) {
                            material.weighted_splats = change.value;
                        }
                    }
                )
            })
            --
            @section("Level of detail", true, bsn_list! {
                @slider("Point budget (M)", 0.1, 30.0, 10.0, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudVisibilitySettings>| {
                        if change.is_final {
                            for mut view in &mut views {
                                view.point_budget = Some((change.value * 1e6) as usize);
                            }
                        }
                    }
                )
                --
                @slider("Min node size", 1.0, 300.0, 30.0, 1.0, 0,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudVisibilitySettings>| {
                        if change.is_final {
                            for mut view in &mut views {
                                view.min_radius = Some(change.value);
                            }
                        }
                    }
                )
            })
            --
            @stats_section(true)
            --
            @row(bsn_list! {
                @button("Reframe", |_: On<Activate>, mut commands: Commands| {
                    commands.trigger(ReframeCamera);
                })
            })
            --
            @hint("Drop a .las / .laz / .copc.laz file or a Potree directory on the window. \
                   B: node bounds · H: hide panel")
        },
    ));
}

fn open_initial_path(initial_path: Res<InitialPath>, mut commands: Commands) {
    match &initial_path.0 {
        Some(path) => commands.queue(open_path_command(path.clone())),
        None => commands.queue(|world: &mut World| {
            show_message(
                world,
                "Drop a .las / .laz / .copc.laz file or a Potree directory here",
                None,
            );
        }),
    }
}

fn handle_file_drop(mut drops: MessageReader<FileDragAndDrop>, mut commands: Commands) {
    for event in drops.read() {
        match event {
            FileDragAndDrop::HoveredFile { path_buf, .. } => {
                let name = file_name(path_buf);
                commands.queue(move |world: &mut World| {
                    show_message(world, &format!("Release to open {name}"), None);
                });
            }
            FileDragAndDrop::HoveredFileCanceled { .. } => {
                commands.queue(|world: &mut World| hide_message(world));
            }
            FileDragAndDrop::DroppedFile { path_buf, .. } => {
                commands.queue(open_path_command(path_buf.clone()));
            }
        }
    }
}

/// Replaces the displayed cloud by the one at `path`.
fn open_path_command(path: PathBuf) -> impl FnOnce(&mut World) {
    move |world: &mut World| match load_point_cloud(world, &path) {
        Ok(handle) => {
            let previous: Vec<Entity> = world
                .query_filtered::<Entity, With<LoadedCloud>>()
                .iter(world)
                .collect();
            for entity in previous {
                world.entity_mut(entity).despawn();
            }

            let shared_state = world.resource::<SharedState>();
            let (root, material, triangle) = (
                shared_state.root_entity,
                shared_state.material.clone(),
                shared_state.triangle.clone(),
            );
            world.spawn((
                Name::new(file_name(&path)),
                LoadedCloud,
                ChildOf(root),
                PointCloud3d(handle),
                PointCloudMaterial3d(material),
                SplatSettings {
                    splat: Some(triangle),
                    point_size_mode: PointSizeMode::LocalSpace,
                    adaptive_point_size: true,
                    radius: Some(0.5),
                    ..default()
                },
                FrameOnLoad::CENTERED,
            ));
            info!("opened {}", path.display());
            show_message(
                world,
                &format!("Opened {}", file_name(&path)),
                Some(Duration::from_secs(2)),
            );
        }
        Err(error) => {
            error!("cannot open {}: {error}", path.display());
            show_message(
                world,
                &format!("Cannot open {}: {error}", file_name(&path)),
                Some(Duration::from_secs(5)),
            );
        }
    }
}

/// Picks the loader from the path.
fn load_point_cloud(world: &mut World, path: &Path) -> Result<Handle<PointCloud>, String> {
    let lowercase = path.to_string_lossy().to_lowercase();

    if path.is_dir() {
        if !path.join("metadata.json").exists() {
            return Err("not a Potree 2 directory (no metadata.json)".into());
        }
        #[cfg(feature = "potree")]
        {
            let source = PotreeAssetSource::<FileSource>::from_path(path)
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
        return Ok(world
            .resource::<PointCloudServer>()
            .load_with_settings::<CopcLoader<FileSource>>(source, |settings| {
                settings.compute_offset = true;
                settings.min_color = 0.0;
            }));
    }

    if lowercase.ends_with(".las") || lowercase.ends_with(".laz") {
        if !path.is_file() {
            return Err("file not found".into());
        }
        return Ok(world
            .resource::<AssetServer>()
            .load_builder()
            .with_settings::<LasLoaderSettings>(|settings| {
                settings.min_color = 0.0;
                settings.max_color = 255.0;
            })
            .load(path.to_path_buf()));
    }

    Err("unsupported format (expected .las, .laz, .copc.laz or a Potree directory)".into())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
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
