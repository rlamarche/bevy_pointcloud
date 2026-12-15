//! Recenters point clouds once their bounds are known and frames the orbit camera on them.

use bevy::{camera::primitives::Aabb, prelude::*};
use bevy_panorbit_camera::PanOrbitCamera;
use bevy_pointcloud::prelude::PointCloud3d;

/// Plugin handling [`FrameOnLoad`] and [`ReframeCamera`].
pub struct FramingPlugin;

impl Plugin for FramingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, recenter_on_load)
            .add_systems(Update, frame_pending)
            .add_observer(on_reframe);
    }
}

/// How a point cloud is moved once its [`Aabb`] is known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Recenter {
    /// Keep the cloud where it is.
    #[default]
    None,
    /// Move the bounding box center to the origin of the parent space.
    Full,
    /// Like [`Recenter::Full`], but keep the original local Z (altitude of Z-up data).
    KeepAltitude,
    /// Center local X/Y and put the bottom of the bounds at local Z = 0 (Z-up data standing on
    /// the ground plane of its parent).
    OnGround,
}

/// Add to a [`PointCloud3d`] entity to recenter it and frame the [`PanOrbitCamera`] on it as soon
/// as its bounds are computed.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct FrameOnLoad {
    /// How the cloud is moved.
    pub recenter: Recenter,
}

impl FrameOnLoad {
    /// Recenter the cloud on the origin and frame it.
    pub const CENTERED: Self = Self {
        recenter: Recenter::Full,
    };
}

/// Trigger to frame the orbit camera on the first [`FrameOnLoad`] point cloud again.
#[derive(Event, Debug, Clone, Copy, Default)]
pub struct ReframeCamera;

/// Waits a couple of frames so that `GlobalTransform` reflects the recentering.
#[derive(Component)]
struct PendingFrame(u8);

fn recenter_on_load(
    mut clouds: Query<
        (Entity, &Aabb, &FrameOnLoad, &mut Transform),
        (With<PointCloud3d>, Added<Aabb>),
    >,
    mut commands: Commands,
) {
    for (entity, aabb, frame, mut transform) in &mut clouds {
        let center = Vec3::from(aabb.center);
        match frame.recenter {
            Recenter::None => {}
            Recenter::Full => transform.translation = -center,
            Recenter::KeepAltitude => transform.translation = Vec3::new(-center.x, -center.y, 0.0),
            Recenter::OnGround => {
                let bottom = aabb.center.z - aabb.half_extents.z;
                transform.translation = Vec3::new(-center.x, -center.y, -bottom);
            }
        }
        commands.entity(entity).insert(PendingFrame(2));
    }
}

fn frame_pending(
    mut pending: Query<(Entity, &Aabb, &GlobalTransform, &mut PendingFrame)>,
    mut cameras: Query<(&mut PanOrbitCamera, &mut Projection)>,
    mut commands: Commands,
) {
    for (entity, aabb, global_transform, mut pending) in &mut pending {
        if pending.0 > 0 {
            pending.0 -= 1;
            continue;
        }
        commands.entity(entity).remove::<PendingFrame>();
        frame_cameras(aabb, global_transform, true, &mut cameras);
    }
}

fn on_reframe(
    _: On<ReframeCamera>,
    clouds: Query<(&Aabb, &GlobalTransform), With<FrameOnLoad>>,
    mut cameras: Query<(&mut PanOrbitCamera, &mut Projection)>,
) {
    if let Some((aabb, global_transform)) = clouds.iter().next() {
        frame_cameras(aabb, global_transform, false, &mut cameras);
    }
}

fn frame_cameras(
    aabb: &Aabb,
    global_transform: &GlobalTransform,
    reset_angles: bool,
    cameras: &mut Query<(&mut PanOrbitCamera, &mut Projection)>,
) {
    let center = global_transform.transform_point(aabb.center.into());
    let half_extents = global_transform.affine().matrix3 * Vec3A::from(aabb.half_extents);
    // Bounding sphere radius (an upper bound for rotated boxes).
    let radius = half_extents.length().max(f32::EPSILON);

    for (mut orbit, mut projection) in cameras.iter_mut() {
        let distance = match &mut *projection {
            Projection::Perspective(perspective) => {
                // Use the smaller FOV so that the whole sphere fits on screen, plus a margin.
                let fov_h = 2.0 * ((perspective.fov * 0.5).tan() * perspective.aspect_ratio).atan();
                let fov = perspective.fov.min(fov_h);
                let distance = radius / (fov * 0.5).sin() * 1.1;
                perspective.far = perspective.far.max(distance + radius * 2.0);
                distance
            }
            _ => radius * 2.0,
        };

        orbit.target_focus = center;
        orbit.target_radius = distance;
        if reset_angles {
            orbit.target_yaw = std::f32::consts::FRAC_PI_4;
            orbit.target_pitch = 0.5;
        }
        orbit.force_update = true;
    }
}
