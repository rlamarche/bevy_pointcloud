#![recursion_limit = "256"]
#![expect(missing_docs, reason = "Not all docs are written yet.")]

use std::borrow::Cow;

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
    pbr::diagnostic::MaterialAllocatorDiagnosticPlugin,
    prelude::*,
    render::diagnostic::MeshAllocatorDiagnosticPlugin,
    window::PresentMode,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_pointcloud::{
    las::LasLoaderSettings, prelude::*, render::SplatMeshes, CopcLoader, PointCloudServerSettings,
    PointCloudVisiblityPlugin, RenderMode, RenderModes,
};

// --- RESOURCES AND COMPONENTS ---

/// Settings coming from the command line.
#[derive(Resource, Debug)]
struct LaunchConfig {
    point_cloud_path: String,
}

/// Handles shared between startup systems.
#[derive(Resource)]
struct SharedState {
    simple_material: Handle<SimplePointCloudMaterial>,
    root_entity: Entity,
}

/// Marker for the point cloud entity that should be centered and framed.
#[derive(Component, FromTemplate)]
struct MyPointCloud;

// --- MAIN ---

fn main() {
    let point_cloud_path = std::env::args()
        .nth(1)
        .expect("missing point cloud path (usage: <binary> <file.las|file.copc.laz>)");
    let config = LaunchConfig { point_cloud_path };

    App::new()
        .add_plugins(DefaultPlugins.set(AssetPlugin {
            // Allow loading point clouds from arbitrary filesystem paths.
            unapproved_path_mode: bevy::asset::UnapprovedPathMode::Allow,
            ..default()
        }))
        .add_plugins((
            FrameTimeDiagnosticsPlugin::default(),
            MeshAllocatorDiagnosticPlugin,
            EntityCountDiagnosticsPlugin::default(),
            MaterialAllocatorDiagnosticPlugin::<StandardMaterial>::default(),
            SystemInformationDiagnosticsPlugin,
            DiagnosticsOverlayPlugin,
        ))
        .add_plugins(PanOrbitCameraPlugin)
        .add_plugins(PointCloudPlugin::default())
        .insert_resource(PointCloudServerSettings {
            // max_size: 1024 * 1024 * 1024,                 // 1024 MiB
            // max_cpu_size: 2 * 1024 * 1024 * 1024,         // 2048 MiB
            max_size: 64 * 1024 * 1024,                   // 8 MiB
            max_cpu_size: 128 * 1024 * 1024,              // 16 MiB
            max_frame_upload_size: Some(8 * 1024 * 1024), // 8 MiB per frame
            max_concurrent_hierarchy_load_task: 4,
            max_concurrent_chunks_load_task: 8,
            ..default()
        })
        .insert_resource(config)
        .add_systems(
            Startup,
            (
                setup_window,
                init_shared_state,
                setup_camera,
                setup_scene.after(init_shared_state),
            ),
        )
        // Runs after the AABB has been computed (done in PostUpdate by Bevy).
        .add_systems(PostUpdate, center_and_frame_point_cloud)
        .run();
}

// --- STARTUP SYSTEMS ---

fn setup_window(mut windows: Query<&mut Window>) {
    let mut window = windows.single_mut().unwrap();
    window.present_mode = PresentMode::Mailbox;
}

fn init_shared_state(
    mut pc_simple_materials: ResMut<Assets<SimplePointCloudMaterial>>,
    mut commands: Commands,
) {
    let simple_material = pc_simple_materials.add(SimplePointCloudMaterial {
        render_mode: RenderMode::Normal,
        weighted_splats: true,
        ..default()
    });

    // LAS/COPC data is Z-up, while Bevy is Y-up: rotate the root by -90° around X.
    let root_entity = commands
        .spawn((
            Name::new("Root entity"),
            Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
            Visibility::default(),
        ))
        .id();

    commands.insert_resource(SharedState {
        simple_material,
        root_entity,
    });
}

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

    // Initial camera pose; it is repositioned once the point cloud bounds are known.
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(20.0, 20.0, 0.0).looking_at(Vec3::new(0.0, 10.0, 0.0), Vec3::Y),
        PanOrbitCamera::default(),
        PointCloudVisibilitySettings {
            min_radius: Some(30.0),
            point_budget: Some(10_000_000),
            ..default()
        },
        Msaa::Off,
        RenderDebugOverlay {
            enabled: false,
            mode: RenderDebugMode::Depth,
            ..default()
        },
        PointCloudViewSettings {
            render_modes: RenderModes::all(),
            edl_enabled: true,
            ..default()
        },
    ));
}

fn setup_scene(
    launch_config: Res<LaunchConfig>,
    mut commands: Commands,
    shared_state: Res<SharedState>,
    asset_server: Res<AssetServer>,
    point_cloud_server: Res<PointCloudServer>,
    splat_meshes: Res<SplatMeshes>,
) {
    let path = &launch_config.point_cloud_path;
    let mut point_size = 1.0;

    // COPC files use the dedicated streaming loader; anything else is loaded as plain LAS.
    let point_cloud = if path.to_lowercase().contains("copc") {
        point_cloud_server.load_with_settings::<CopcLoader<FileSource>>(
            FileSource::open(path).expect("failed to open COPC file"),
            |settings| {
                settings.compute_offset = true;
                settings.min_color = 0.0;
                // settings.max_color = 255.0;
            },
        )
    } else {
        point_size = 0.5;
        asset_server
            .load_builder()
            .with_settings::<LasLoaderSettings>(|settings| {
                settings.min_color = 0.0;
                settings.max_color = 255.0;
            })
            .load(path)
    };

    commands.spawn((
        MyPointCloud,
        ChildOf(shared_state.root_entity),
        PointCloud3d(point_cloud),
        PointCloudMaterial3d(shared_state.simple_material.clone()),
        SplatSettings {
            splat: Some(splat_meshes.triangle_mesh.clone()),
            point_size_mode: PointSizeMode::LocalSpace,
            point_size,
            adaptive_point_size: true,
            radius: Some(0.5),
            orientation: SplatOrientation::Billboard,
            default_normal: Vec3::new(0.0, 0.0, 1.0),
            ..default()
        },
    ));
}

// --- POST-LOAD SYSTEM ---

/// Once the point cloud's `Aabb` is available:
/// 1. move the cloud so its bounding-box center sits at the world origin,
/// 2. place the camera so the whole cloud is visible, looking at the origin.
fn center_and_frame_point_cloud(
    mut commands: Commands,
    mut camera: Query<(&mut PanOrbitCamera, &mut Projection), With<Camera3d>>,
    query: Query<(Entity, &Aabb), (With<PointCloud3d>, With<MyPointCloud>, Added<Aabb>)>,
) {
    // Only handle the first cloud whose Aabb was just computed.
    let Some((entity, aabb)) = query.iter().next() else {
        return;
    };

    let center = Vec3::from(aabb.center);
    let half_extents = Vec3::from(aabb.half_extents);

    info!("centering point cloud {entity:?}: center={center:?}, half_extents={half_extents:?}");

    // The parent is only rotated around the origin, so translating the cloud by
    // -center (in local space) puts its center exactly at the world origin.
    commands
        .entity(entity)
        .insert(Transform::from_translation(-center));

    let Ok((mut orbit, mut projection)) = camera.single_mut() else {
        return;
    };
    let Projection::Perspective(perspective) = &mut *projection else {
        return;
    };

    // Radius of the bounding sphere (rotation invariant).
    let sphere_radius = half_extents.length().max(f32::EPSILON);

    // Use the smaller of the vertical/horizontal FOVs so everything fits on screen.
    let fov_v = perspective.fov;
    let fov_h = 2.0 * ((fov_v * 0.5).tan() * perspective.aspect_ratio).atan();
    let fov = fov_v.min(fov_h);

    // Distance at which the bounding sphere fits the view, plus a 10% margin.
    let distance = sphere_radius / (fov * 0.5).sin() * 1.1;

    // Make sure the far plane does not clip the cloud.
    perspective.far = perspective.far.max(distance + sphere_radius * 2.0);

    orbit.target_focus = Vec3::ZERO;
    orbit.target_yaw = std::f32::consts::FRAC_PI_4;
    orbit.target_pitch = 0.5;
    orbit.target_radius = distance;
    // Apply immediately instead of smoothing towards the target.
    orbit.force_update = true;
}
