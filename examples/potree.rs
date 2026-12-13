#![recursion_limit = "256"]
#![expect(missing_docs, reason = "Not all docs are written yet.")]

mod ui;

use std::{borrow::Cow, f32::consts::PI, ops::Deref};

use bevy::{
    camera::primitives::Aabb,
    dev_tools::{
        diagnostics_overlay::{DiagnosticsOverlay, DiagnosticsOverlayPlugin},
        render_debug::{RenderDebugMode, RenderDebugOverlay},
    },
    diagnostic::{
        EntityCountDiagnosticsPlugin, FrameTimeDiagnosticsPlugin,
        SystemInformationDiagnosticsPlugin,
    },
    ecs::template::OptionTemplate,
    feathers::{dark_theme::create_dark_theme, theme::UiTheme, FeathersPlugins},
    math::VectorSpace,
    pbr::{diagnostic::MaterialAllocatorDiagnosticPlugin, ScreenSpaceTransmission},
    prelude::*,
    render::diagnostic::MeshAllocatorDiagnosticPlugin,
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

use crate::ui::{
    MyUiPlugin, PointCloudMaterialKind, UiChangeMaterialModeSetting, UiChangeViewSetting,
    UiChangeVisibilitySetting, UiClickDespawnEvent, UiClickSetSplatOrientation, UiClickSpawnEvent,
    UiSelectMaterialEvent, UiSettings, UiState,
};

// --- RESOURCES AND COMPONENTS ---

#[derive(Resource)]
struct SharedState {
    pub std_material: Handle<StandardPointCloudMaterial>,
    pub simple_material: Handle<SimplePointCloudMaterial>,
    pub point_cloud: Handle<PointCloud>,
    pub root_entity: Entity,
    pub parent_entity: Entity,
    pub triangle: Handle<Mesh>,
}

#[derive(Resource)]
struct DayCycle {
    /// Day progression from 0.0 (midnight) to 1.0 (next midnight).
    progress: f32,
    /// Base speed factor for daytime progression.
    base_speed: f32,
    /// Controls whether the sun animation is running or paused.
    active: bool,
}

impl Default for DayCycle {
    fn default() -> Self {
        Self {
            progress: 0.25, // Start at dawn (0.25 * 2pi = 90°)
            base_speed: 0.02,
            active: false,
        }
    }
}

#[derive(Component, FromTemplate)]
struct MyPointCloud;

// --- MAIN ---

fn main() {
    let mut app = App::new();

    app.add_plugins(DefaultPlugins)
        .add_plugins((
            FrameTimeDiagnosticsPlugin::default(),
            MeshAllocatorDiagnosticPlugin,
            EntityCountDiagnosticsPlugin::default(),
            MaterialAllocatorDiagnosticPlugin::<StandardMaterial>::default(),
            SystemInformationDiagnosticsPlugin,
            DiagnosticsOverlayPlugin,
        ))
        .add_plugins(PanOrbitCameraPlugin)
        .add_plugins(FeathersPlugins)
        .add_plugins(MyUiPlugin)
        .add_plugins(PointCloudPlugin::default())
        .init_resource::<DayCycle>()
        .insert_resource(UiTheme(create_dark_theme()))
        .insert_resource(PointCloudServerSettings {
            max_size: 512 * 1024 * 1024,      // 512 MB
            max_cpu_size: 1024 * 1024 * 1024, // 1 GB
            max_frame_upload_size: None,
            max_concurrent_hierarchy_load_task: 4,
            max_concurrent_chunks_load_task: 8,
            ..default()
        })
        .add_systems(
            Startup,
            (
                setup_window,
                init_shared_state,
                setup_camera,
                setup_scene.after(init_shared_state),
                setup_sun,
            ),
        )
        .add_systems(
            Update,
            (
                toggle_day_cycle,
                update_day_cycle,
                cycle_point_cloud_material,
            ),
        )
        .add_systems(PreUpdate, sync_pan_orbit_input)
        .add_systems(PostUpdate, center_point_cloud)
        .add_observer(on_despawn_point_cloud)
        .add_observer(on_spawn_point_cloud)
        .add_observer(on_set_splat_orientation)
        .add_observer(on_select_material)
        .add_observer(on_change_visibility_setting)
        .add_observer(on_change_view_setting)
        .add_observer(on_change_material_mode_setting);

    app.run();
}

// --- STARTUP SYSTEMS ---

/// Configures main window presentation settings.
fn setup_window(mut windows: Query<&mut Window>) {
    let mut window = windows.single_mut().unwrap();
    window.present_mode = PresentMode::Mailbox;
}

/// Initializes shared material handles, scene hierarchy roots, and point cloud asset.
fn init_shared_state(
    mut pc_standard_materials: ResMut<Assets<StandardPointCloudMaterial>>,
    mut pc_simple_materials: ResMut<Assets<SimplePointCloudMaterial>>,
    point_cloud_server: Res<PointCloudServer>,
    mut commands: Commands,
    splat_meshes: Res<SplatMeshes>,
) -> Result<()> {
    let std_material = pc_standard_materials.add(StandardPointCloudMaterial::default());

    let simple_material = pc_simple_materials.add(SimplePointCloudMaterial {
        cull_mode: None,
        render_mode: RenderMode::Normal,
        weighted_splats: false,
        ..default()
    });

    let root_entity = commands
        .spawn((
            Name::new("Root entity"),
            Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_4)),
            Visibility::default(),
        ))
        .id();

    let parent_entity = commands
        .spawn((
            Name::new("Parent entity"),
            ChildOf(root_entity),
            Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
            Visibility::default(),
        ))
        .id();

    let point_cloud = point_cloud_server.load::<PotreeLoader<_>>(
        PotreeAssetSource::<FileSource>::from_path("assets/potree/heidentor")?,
    );

    commands.insert_resource(SharedState {
        std_material,
        simple_material,
        point_cloud,
        root_entity,
        parent_entity,
        triangle: splat_meshes.triangle_mesh.clone(),
    });

    Ok(())
}

/// Spawns the diagnostics overlay and primary 3D orbit camera.
fn setup_camera(mut commands: Commands) {
    commands.spawn(DiagnosticsOverlay {
        title: Cow::Owned("Statistics".to_owned()),
        items: vec![
            FrameTimeDiagnosticsPlugin::FPS.into(),
            FrameTimeDiagnosticsPlugin::FRAME_TIME.into(),
            EntityCountDiagnosticsPlugin::ENTITY_COUNT.into(),
            PointCloudVisiblityPlugin::VISIBILITY_CHECK_TIME.into(),
            PointCloudVisiblityPlugin::BUDGET.into(),
        ],
    });

    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(20.0, 20.0, 0.0).looking_at(Vec3::new(0.0, 10.0, 0.0), Vec3::Y),
        PanOrbitCamera::default(),
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(10_000_000),
            ..default()
        },
        RenderDebugOverlay {
            enabled: false,
            mode: RenderDebugMode::Depth,
            ..default()
        },
        PointCloudViewSettings {
            render_modes: RenderModes::all(),
            edl_enabled: false,
            clipping_planes: vec![
                Vec4::new(0.0, -1.0, 0.0, 20.0),
                Vec4::new(0.0, 1.0, 0.0, 20.0),
            ],
            ..default()
        },
        ScreenSpaceTransmission::default(),
    ));
}

/// Spawns the initial point cloud scene under the parent entity.
fn setup_scene(mut commands: Commands, shared_state: Res<SharedState>) -> Result<()> {
    let point_cloud_entity = commands.spawn_scene(point_cloud_scene(&shared_state)).id();
    commands
        .entity(shared_state.parent_entity)
        .add_child(point_cloud_entity);

    Ok(())
}

/// Builds the point cloud scene with default splat and material settings.
fn point_cloud_scene(shared_state: &SharedState) -> impl Scene {
    let point_cloud = shared_state.point_cloud.clone();
    let std_material = shared_state.std_material.clone();
    let triangle = shared_state.triangle.clone();

    bsn! {
        Name("Scene Point Cloud")
        MyPointCloud
        PointCloud3d(point_cloud)
        PointCloudMaterial3d<StandardPointCloudMaterial>(std_material)
        SplatSettings {
            splat: OptionTemplate::Some(triangle),
            point_size_mode: PointSizeModeTemplate::LocalSpace,
            point_size: 1.0,
            adaptive_point_size: true,
            radius: OptionTemplate::Some(0.5),
            orientation: SplatOrientationTemplate::Billboard,
            default_normal: Vec3::new(0.0, 0.0, 1.0),
        }
    }
}

/// Spawns the directional sun light with point cloud visibility and clipping settings.
fn setup_sun(mut commands: Commands) {
    commands.spawn((
        DirectionalLight {
            color: Color::WHITE,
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
            clipping_planes: vec![
                Vec4::new(0.0, -1.0, 0.0, 20.0),
                Vec4::new(0.0, 1.0, 0.0, 20.0),
            ],
            ..default()
        },
    ));
}

// --- UPDATE & POST-UPDATE SYSTEMS ---

/// Toggles the day-night cycle when Spacebar is pressed.
fn toggle_day_cycle(keyboard: Res<ButtonInput<KeyCode>>, mut day_cycle: ResMut<DayCycle>) {
    if keyboard.just_pressed(KeyCode::Space) {
        day_cycle.active = !day_cycle.active;
    }
}

/// Advances the day-night cycle and updates sun orientation, color, and illuminance.
fn update_day_cycle(
    time: Res<Time>,
    mut day_cycle: ResMut<DayCycle>,
    mut query: Query<(&mut Transform, &mut DirectionalLight)>,
) {
    if !day_cycle.active {
        return;
    }

    let current_angle = day_cycle.progress * 2.0 * PI;
    let is_night = current_angle.sin() <= 0.0;

    // Speed up night progression so the user doesn't wait long in darkness.
    let speed = if is_night {
        day_cycle.base_speed * 10.0
    } else {
        day_cycle.base_speed
    };

    day_cycle.progress = (day_cycle.progress + speed * time.delta_secs()) % 1.0;

    let angle = day_cycle.progress * 2.0 * PI;
    let sun_height = angle.sin();

    for (mut transform, mut light) in &mut query {
        transform.rotation = Quat::from_rotation_x(-angle);

        if sun_height > 0.0 {
            light.illuminance = sun_height * light_consts::lux::AMBIENT_DAYLIGHT;

            let t = sun_height.clamp(0.0, 1.0);
            let sunset_color = Color::linear_rgb(1.0, 0.4, 0.2);
            let noon_color = Color::linear_rgb(1.0, 1.0, 0.9);
            light.color = Color::from(sunset_color.to_linear().lerp(noon_color.to_linear(), t));
        } else {
            // Faint cool tint at night.
            light.illuminance = 0.1;
            light.color = Color::linear_rgb(0.1, 0.1, 0.2);
        }
    }
}

/// Triggers a material switch event when `M` is pressed.
fn cycle_point_cloud_material(
    keyboard: Res<ButtonInput<KeyCode>>,
    ui_settings: Res<UiSettings>,
    mut commands: Commands,
) {
    if keyboard.just_pressed(KeyCode::KeyM) {
        commands.trigger(UiSelectMaterialEvent(ui_settings.material.next()));
    }
}

/// Enables or disables `PanOrbitCamera` based on UI hover and drag state.
fn sync_pan_orbit_input(ui_state: Res<UiState>, mut cameras: Query<&mut PanOrbitCamera>) {
    let enabled = !ui_state.dragging && !ui_state.hovering;
    for mut cam in &mut cameras {
        cam.enabled = enabled;
    }
}

/// Focuses the camera on the point cloud once its bounding box is computed.
fn center_point_cloud(
    mut camera: Query<
        (&mut Transform, &mut PanOrbitCamera),
        (With<Camera3d>, Without<PointCloud3d>),
    >,
    query: Query<&Aabb, (With<PointCloud3d>, With<MyPointCloud>, Added<Aabb>)>,
) {
    let Some(aabb) = query.iter().last() else {
        return;
    };

    let (camera_transform, mut pan_orbit_camera) = camera.single_mut().unwrap();
    let target_focus = Vec3::new(0.0, aabb.half_extents.y, 0.0);
    let (yaw, pitch, radius) = calculate_from_translation_and_focus(
        camera_transform.translation,
        target_focus,
        pan_orbit_camera.axis,
    );

    pan_orbit_camera.target_yaw = yaw;
    pan_orbit_camera.target_pitch = pitch;
    pan_orbit_camera.target_radius = radius;
    pan_orbit_camera.target_focus = target_focus;
}

/// Computes spherical orbit angles and distance from a camera position and focus target.
fn calculate_from_translation_and_focus(
    translation: Vec3,
    focus: Vec3,
    axis: [Vec3; 3],
) -> (f32, f32, f32) {
    let axis = Mat3::from_cols(axis[0], axis[1], axis[2]);
    let comp_vec = translation - focus;
    let radius = comp_vec.length().max(0.05); // Avoid zero radius singularities.
    let comp_vec = axis * comp_vec;
    let yaw = comp_vec.x.atan2(comp_vec.z);
    let pitch = (comp_vec.y / radius).asin();
    (yaw, pitch, radius)
}

// --- EVENT OBSERVERS ---

/// Despawns all active point cloud entities and their children.
fn on_despawn_point_cloud(
    _event: On<UiClickDespawnEvent>,
    query: Query<Entity, With<MyPointCloud>>,
    mut commands: Commands,
) {
    for entity in &query {
        commands.entity(entity).despawn_children().despawn();
    }
}

/// Spawns a new point cloud scene under the parent entity.
fn on_spawn_point_cloud(
    _event: On<UiClickSpawnEvent>,
    shared_state: Res<SharedState>,
    mut commands: Commands,
) {
    commands
        .entity(shared_state.parent_entity)
        .queue_spawn_related_scenes::<Children>(bsn! {
            @point_cloud_scene(&shared_state)
        });
}

/// Updates splat orientation across all active point clouds.
fn on_set_splat_orientation(
    event: On<UiClickSetSplatOrientation>,
    mut query: Query<&mut SplatSettings, With<MyPointCloud>>,
) {
    for mut splat_settings in &mut query {
        splat_settings.orientation = *event.event().deref();
    }
}

/// Swaps the active `PointCloudMaterial3d<...>` component on all `MyPointCloud` entities.
fn on_select_material(
    event: On<UiSelectMaterialEvent>,
    shared_state: Res<SharedState>,
    mut commands: Commands,
    query: Query<Entity, With<MyPointCloud>>,
) {
    for entity in &query {
        let mut entity_cmds = commands.entity(entity);

        // Remove all material components first so only one remains attached.
        entity_cmds
            .remove::<PointCloudMaterial3d<StandardPointCloudMaterial>>()
            .remove::<PointCloudMaterial3d<SimplePointCloudMaterial>>();

        match **event {
            PointCloudMaterialKind::Standard => {
                entity_cmds.insert(PointCloudMaterial3d::<StandardPointCloudMaterial>(
                    shared_state.std_material.clone(),
                ));
            }
            PointCloudMaterialKind::Simple => {
                entity_cmds.insert(PointCloudMaterial3d::<SimplePointCloudMaterial>(
                    shared_state.simple_material.clone(),
                ));
            }
        }
    }
}

/// Applies visibility setting changes to cameras and directional lights.
fn on_change_visibility_setting(
    event: On<UiChangeVisibilitySetting>,
    mut cameras: Query<&mut PointCloudVisibilitySettings, Without<DirectionalLight>>,
    mut lights: Query<&mut PointCloudVisibilitySettings, With<DirectionalLight>>,
) {
    match *event {
        UiChangeVisibilitySetting::MinNodeSize(v) => {
            for mut vis in &mut cameras {
                // vis.min_radius = Some(v);
            }
        }
        UiChangeVisibilitySetting::PointBudget(v) => {
            for mut vis in &mut cameras {
                // vis.point_budget = Some(v);
            }
        }
        UiChangeVisibilitySetting::LightMinNodeSize(v) => {
            for mut vis in &mut lights {
                // vis.min_radius = Some(v);
            }
        }
        UiChangeVisibilitySetting::LightPointBudget(v) => {
            for mut vis in &mut lights {
                // vis.point_budget = Some(v);
            }
        }
    }
}

/// Applies view setting changes (EDL and clipping planes).
fn on_change_view_setting(
    event: On<UiChangeViewSetting>,
    mut view_settings: Query<&mut PointCloudViewSettings>,
) {
    match *event {
        UiChangeViewSetting::EdlEnabled(v) => {
            for mut view in &mut view_settings {
                view.edl_enabled = v;
            }
        }
        UiChangeViewSetting::PlaneDistance0(v) => {
            for mut view in &mut view_settings {
                if !view.clipping_planes.is_empty() {
                    view.clipping_planes[0].w = v;
                }
            }
        }
        UiChangeViewSetting::PlaneDistance1(v) => {
            for mut view in &mut view_settings {
                if view.clipping_planes.len() > 1 {
                    view.clipping_planes[1].w = v;
                }
            }
        }
    }
}

/// Applies material mode changes (X-Ray and weighted splats) to shared material assets.
fn on_change_material_mode_setting(
    event: On<UiChangeMaterialModeSetting>,
    shared_state: Res<SharedState>,
    mut std_materials: ResMut<Assets<StandardPointCloudMaterial>>,
    mut simple_materials: ResMut<Assets<SimplePointCloudMaterial>>,
) {
    match *event {
        UiChangeMaterialModeSetting::XRay(enabled) => {
            let mode = if enabled {
                RenderMode::XRay
            } else {
                RenderMode::Normal
            };
            if let Some(mut m) = std_materials.get_mut(shared_state.std_material.id()) {
                m.render_mode = mode;
            }
            if let Some(mut m) = simple_materials.get_mut(shared_state.simple_material.id()) {
                m.render_mode = mode;
            }
        }
        UiChangeMaterialModeSetting::WeightedSplats(enabled) => {
            if let Some(mut m) = std_materials.get_mut(shared_state.std_material.id()) {
                m.weighted_splats = enabled;
            }
            if let Some(mut m) = simple_materials.get_mut(shared_state.simple_material.id()) {
                m.weighted_splats = enabled;
            }
        }
    }
}
