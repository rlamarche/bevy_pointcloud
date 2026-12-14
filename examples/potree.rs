//! Showcase: streams a Potree 2 octree (Heidentor) with a full settings panel.
//!
//! Run with: `cargo run --example potree --features potree`
//!
//! Controls:
//! - mouse: orbit (left), pan (right), zoom (wheel);
//! - `M`: cycle material, `Space`: animate the sun, `B`: node bounds, `H`: hide the panel.

#![recursion_limit = "256"]

mod common;

use std::{borrow::Cow, f32::consts::PI};

use bevy::{
    dev_tools::diagnostics_overlay::{DiagnosticsOverlay, DiagnosticsOverlayPlugin},
    diagnostic::FrameTimeDiagnosticsPlugin,
    ecs::template::OptionTemplate,
    prelude::*,
    window::PresentMode,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{
    potree::{PotreeAssetSource, PotreeLoader},
    prelude::*,
    render::SplatMeshes,
    PointCloudServerSettings, PointCloudVisiblityPlugin, PointSizeModeTemplate, RenderMode,
    RenderModes, SplatOrientationTemplate, StandardPointCloudMaterial,
};

use crate::common::{prelude::*, stats::stats_section};

/// Initial clipping distance (clipping planes at `y = ±CLIP_DISTANCE`).
const CLIP_DISTANCE: f32 = 20.0;

/// Materials the cloud can be rendered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum MaterialKind {
    #[default]
    Standard,
    Simple,
}

#[derive(Resource)]
struct SharedState {
    std_material: Handle<StandardPointCloudMaterial>,
    simple_material: Handle<SimplePointCloudMaterial>,
    point_cloud: Handle<PointCloud>,
    parent_entity: Entity,
    triangle: Handle<Mesh>,
    material: MaterialKind,
}

#[derive(Component, Default, Clone)]
struct MyPointCloud;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "bevy_pointcloud — potree".into(),
                present_mode: PresentMode::AutoNoVsync,
                ..default()
            }),
            ..default()
        }))
        .add_plugins((
            FrameTimeDiagnosticsPlugin::default(),
            DiagnosticsOverlayPlugin,
            PanOrbitCameraPlugin,
            PointCloudPlugin::default(),
            ExamplePlugin,
            SunPlugin { active: false },
        ))
        .add_choice::<MaterialKind>()
        .add_choice::<SplatOrientation>()
        .insert_resource(PointCloudServerSettings {
            max_size: 512 * 1024 * 1024,
            max_cpu_size: 1024 * 1024 * 1024,
            max_frame_upload_size: None,
            max_concurrent_hierarchy_load_task: 4,
            max_concurrent_chunks_load_task: 8,
            ..default()
        })
        .add_systems(
            Startup,
            (setup, setup_scene.after(setup), setup_ui.after(setup)),
        )
        .add_systems(Update, cycle_material)
        .add_observer(on_select_material)
        .add_observer(on_select_orientation)
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut ground_materials: ResMut<Assets<StandardMaterial>>,
    mut std_materials: ResMut<Assets<StandardPointCloudMaterial>>,
    mut simple_materials: ResMut<Assets<SimplePointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
    splat_meshes: Res<SplatMeshes>,
) -> Result {
    commands.spawn(DiagnosticsOverlay {
        title: Cow::Borrowed("Statistics"),
        items: vec![
            FrameTimeDiagnosticsPlugin::FPS.into(),
            FrameTimeDiagnosticsPlugin::FRAME_TIME.into(),
            PointCloudVisiblityPlugin::VISIBILITY_CHECK_TIME.into(),
            PointCloudVisiblityPlugin::BUDGET.into(),
        ],
    });

    let clipping_planes = vec![
        Vec4::new(0.0, -1.0, 0.0, CLIP_DISTANCE),
        Vec4::new(0.0, 1.0, 0.0, CLIP_DISTANCE),
    ];

    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(20.0, 20.0, 0.0).looking_at(Vec3::new(0.0, 10.0, 0.0), Vec3::Y),
        PanOrbitCamera::default(),
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(10_000_000),
            ..default()
        },
        PointCloudViewSettings {
            render_modes: RenderModes::all(),
            clipping_planes: clipping_planes.clone(),
            ..default()
        },
        Msaa::Off,
    ));

    commands.spawn((
        DirectionalLight {
            illuminance: light_consts::lux::AMBIENT_DAYLIGHT,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_rotation(Quat::from_rotation_x(-PI / 4.0)),
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(1_000_000),
            ..default()
        },
        PointCloudViewSettings {
            clipping_planes,
            ..default()
        },
    ));

    // Ground receiving the shadows; the monument is put on it once its bounds are known.
    commands.spawn((
        Name::new("Ground"),
        Mesh3d(meshes.add(Plane3d::default().mesh().size(200.0, 200.0))),
        MeshMaterial3d(ground_materials.add(StandardMaterial {
            base_color: Color::srgb(0.6, 0.6, 0.55),
            perceptual_roughness: 0.9,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.02, 0.0),
    ));

    // Potree data is Z-up, Bevy is Y-up.
    let root_entity = commands
        .spawn((
            Name::new("Root"),
            Transform::from_rotation(Quat::from_rotation_y(PI / 4.0)),
            Visibility::default(),
        ))
        .id();
    let parent_entity = commands
        .spawn((
            Name::new("Z-up to Y-up"),
            ChildOf(root_entity),
            Transform::from_rotation(Quat::from_rotation_x(-PI / 2.0)),
            Visibility::default(),
        ))
        .id();

    commands.insert_resource(SharedState {
        std_material: std_materials.add(StandardPointCloudMaterial::default()),
        simple_material: simple_materials.add(SimplePointCloudMaterial {
            cull_mode: None,
            ..default()
        }),
        point_cloud: point_cloud_server.load::<PotreeLoader<_>>(
            PotreeAssetSource::<FileSource>::from_path("assets/potree/heidentor")?,
        ),
        parent_entity,
        triangle: splat_meshes.triangle_mesh.clone(),
        material: MaterialKind::default(),
    });

    Ok(())
}

fn setup_scene(mut commands: Commands, shared_state: Res<SharedState>) {
    spawn_point_cloud(&mut commands, &shared_state);
}

fn spawn_point_cloud(commands: &mut Commands, shared_state: &SharedState) {
    let point_cloud = shared_state.point_cloud.clone();
    let triangle = shared_state.triangle.clone();
    let entity = commands
        .spawn_scene(bsn! {
            Name("Heidentor")
            MyPointCloud
            PointCloud3d(point_cloud)
            SplatSettings {
                splat: OptionTemplate::Some(triangle),
                point_size_mode: PointSizeModeTemplate::LocalSpace,
                point_size: 1.0,
                adaptive_point_size: true,
                radius: OptionTemplate::Some(0.5),
                orientation: SplatOrientationTemplate::Billboard,
                default_normal: Vec3::new(0.0, 0.0, 1.0),
            }
        })
        .id();
    commands
        .entity(entity)
        .insert((
            ChildOf(shared_state.parent_entity),
            FrameOnLoad {
                recenter: Recenter::OnGround,
            },
        ));
    apply_material(commands.entity(entity), shared_state);
}

fn apply_material(mut entity: EntityCommands, shared_state: &SharedState) {
    entity
        .remove::<PointCloudMaterial3d<StandardPointCloudMaterial>>()
        .remove::<PointCloudMaterial3d<SimplePointCloudMaterial>>();
    match shared_state.material {
        MaterialKind::Standard => {
            entity.insert(PointCloudMaterial3d(shared_state.std_material.clone()));
        }
        MaterialKind::Simple => {
            entity.insert(PointCloudMaterial3d(shared_state.simple_material.clone()));
        }
    }
}

// --- UI ---

fn setup_ui(mut commands: Commands, day_cycle: Res<DayCycle>) {
    commands.spawn_scene(panel(
        "Potree",
        bsn_list! {
            @section("Material", true, bsn_list! {
                @choice(
                    "Material (M)",
                    vec![("Standard", MaterialKind::Standard), ("Simple", MaterialKind::Simple)],
                    MaterialKind::Standard,
                )
                --
                @checkbox("X-Ray", false, set_xray)
                --
                @checkbox("Weighted splats", false, set_weighted_splats)
                --
                @checkbox("Eye Dome Lighting", false,
                    |change: On<ValueChange<bool>>, mut views: Query<&mut PointCloudViewSettings, With<Camera>>| {
                        for mut view in &mut views {
                            view.edl_enabled = change.value;
                        }
                    }
                )
            })
            --
            @section("Splats", true, bsn_list! {
                @slider("Point size", 0.1, 4.0, 1.0, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut splats: Query<&mut SplatSettings, With<MyPointCloud>>| {
                        for mut splat in &mut splats {
                            splat.point_size = change.value;
                        }
                    }
                )
                --
                @checkbox("Adaptive point size", true,
                    |change: On<ValueChange<bool>>, mut splats: Query<&mut SplatSettings, With<MyPointCloud>>| {
                        for mut splat in &mut splats {
                            splat.adaptive_point_size = change.value;
                        }
                    }
                )
                --
                @choice(
                    "Orientation",
                    vec![
                        ("Billboard", SplatOrientation::Billboard),
                        ("Face normal", SplatOrientation::FaceNormal),
                    ],
                    SplatOrientation::Billboard,
                )
            })
            --
            @section("Clipping", false, bsn_list! {
                @slider("Upper plane", -CLIP_DISTANCE, CLIP_DISTANCE, CLIP_DISTANCE, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudViewSettings>| {
                        set_clipping_plane(&mut views, 0, change.value);
                    }
                )
                --
                @slider("Lower plane", -CLIP_DISTANCE, CLIP_DISTANCE, CLIP_DISTANCE, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudViewSettings>| {
                        set_clipping_plane(&mut views, 1, change.value);
                    }
                )
            })
            --
            @section("Level of detail", false, bsn_list! {
                @hint("Applied when the slider is released.")
                --
                @slider("Camera budget (M pts)", 0.1, 20.0, 10.0, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudVisibilitySettings, With<Camera>>| {
                        if change.is_final {
                            for mut view in &mut views {
                                view.point_budget = Some((change.value * 1e6) as usize);
                            }
                        }
                    }
                )
                --
                @slider("Camera min node size", 1.0, 300.0, 30.0, 1.0, 0,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudVisibilitySettings, With<Camera>>| {
                        if change.is_final {
                            for mut view in &mut views {
                                view.min_radius = Some(change.value);
                            }
                        }
                    }
                )
                --
                @slider("Shadow budget (M pts)", 0.1, 10.0, 1.0, 0.1, 1,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudVisibilitySettings, With<DirectionalLight>>| {
                        if change.is_final {
                            for mut view in &mut views {
                                view.point_budget = Some((change.value * 1e6) as usize);
                            }
                        }
                    }
                )
                --
                @slider("Shadow min node size", 1.0, 300.0, 30.0, 1.0, 0,
                    |change: On<ValueChange<f32>>, mut views: Query<&mut PointCloudVisibilitySettings, With<DirectionalLight>>| {
                        if change.is_final {
                            for mut view in &mut views {
                                view.min_radius = Some(change.value);
                            }
                        }
                    }
                )
            })
            --
            @sun_section(&day_cycle)
            --
            @stats_section(false)
            --
            @section("Scene", false, bsn_list! {
                @row(bsn_list! {
                    @button("Despawn",
                        |_: On<Activate>, clouds: Query<Entity, With<MyPointCloud>>, mut commands: Commands| {
                            for entity in &clouds {
                                commands.entity(entity).despawn();
                            }
                        }
                    )
                    --
                    @button("Spawn",
                        |_: On<Activate>, shared_state: Res<SharedState>, mut commands: Commands| {
                            spawn_point_cloud(&mut commands, &shared_state);
                        }
                    )
                    --
                    @button("Reframe", |_: On<Activate>, mut commands: Commands| {
                        commands.trigger(ReframeCamera);
                    })
                })
            })
            --
            @hint("Space: sun · M: material · B: node bounds · H: hide panel")
        },
    ));
}

fn set_clipping_plane(views: &mut Query<&mut PointCloudViewSettings>, index: usize, distance: f32) {
    for mut view in views.iter_mut() {
        if let Some(plane) = view.clipping_planes.get_mut(index) {
            plane.w = distance;
        }
    }
}

fn set_xray(
    change: On<ValueChange<bool>>,
    shared_state: Res<SharedState>,
    mut std_materials: ResMut<Assets<StandardPointCloudMaterial>>,
    mut simple_materials: ResMut<Assets<SimplePointCloudMaterial>>,
) {
    let mode = if change.value {
        RenderMode::XRay
    } else {
        RenderMode::Normal
    };
    if let Some(mut material) = std_materials.get_mut(&shared_state.std_material) {
        material.render_mode = mode;
    }
    if let Some(mut material) = simple_materials.get_mut(&shared_state.simple_material) {
        material.render_mode = mode;
    }
}

fn set_weighted_splats(
    change: On<ValueChange<bool>>,
    shared_state: Res<SharedState>,
    mut std_materials: ResMut<Assets<StandardPointCloudMaterial>>,
    mut simple_materials: ResMut<Assets<SimplePointCloudMaterial>>,
) {
    if let Some(mut material) = std_materials.get_mut(&shared_state.std_material) {
        material.weighted_splats = change.value;
    }
    if let Some(mut material) = simple_materials.get_mut(&shared_state.simple_material) {
        material.weighted_splats = change.value;
    }
}

fn cycle_material(
    keyboard: Res<ButtonInput<KeyCode>>,
    shared_state: Res<SharedState>,
    mut commands: Commands,
) {
    if keyboard.just_pressed(KeyCode::KeyM) {
        let next = match shared_state.material {
            MaterialKind::Standard => MaterialKind::Simple,
            MaterialKind::Simple => MaterialKind::Standard,
        };
        commands.trigger(Choice(next));
    }
}

fn on_select_material(
    choice: On<Choice<MaterialKind>>,
    mut shared_state: ResMut<SharedState>,
    clouds: Query<Entity, With<MyPointCloud>>,
    mut commands: Commands,
) {
    shared_state.material = choice.0;
    for entity in &clouds {
        apply_material(commands.entity(entity), &shared_state);
    }
}

fn on_select_orientation(
    choice: On<Choice<SplatOrientation>>,
    mut splats: Query<&mut SplatSettings, With<MyPointCloud>>,
) {
    for mut splat in &mut splats {
        splat.orientation = choice.0.clone();
    }
}
