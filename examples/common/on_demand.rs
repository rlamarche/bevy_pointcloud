//! Renders only when something changes, instead of continuously.
//!
//! The point cloud server requests the frames streaming needs. This plugin requests the ones the
//! rest of an example needs: inputs, camera smoothing, sun animation.

use bevy::{
    ecs::entity::EntityHashMap,
    prelude::*,
    window::{RequestRedraw, WindowEvent},
    winit::WinitSettings,
};
use bevy_panorbit_camera::PanOrbitCamera;

use super::sun::DayCycle;

/// Frames rendered after an input or a new point cloud: the UI and the camera framing take a few
/// frames to settle.
const SETTLE_FRAMES: u8 = 5;

/// Time after startup during which frames are always rendered (fonts and other small assets).
const STARTUP_SECONDS: f32 = 2.0;

/// Plugin handling [`RenderOnDemand`].
pub struct RenderOnDemandPlugin;

impl Plugin for RenderOnDemandPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(RenderOnDemand(true))
            .add_systems(
                Update,
                apply_render_on_demand.run_if(resource_changed::<RenderOnDemand>),
            )
            .add_systems(Last, request_frames);
    }
}

/// Whether frames are only rendered when needed. When `false`, they are rendered continuously.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderOnDemand(pub bool);

fn apply_render_on_demand(on_demand: Res<RenderOnDemand>, mut settings: ResMut<WinitSettings>) {
    *settings = if on_demand.0 {
        WinitSettings::desktop_app()
    } else {
        WinitSettings::game()
    };
}

fn request_frames(
    mut window_events: MessageReader<WindowEvent>,
    new_bounds: Query<(), Added<bevy::camera::primitives::Aabb>>,
    cameras: Query<(Entity, &PanOrbitCamera)>,
    day_cycle: Option<Res<DayCycle>>,
    time: Res<Time<Real>>,
    mut settle_frames: Local<u8>,
    mut previous_poses: Local<EntityHashMap<CameraPose>>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    // Redraw requests are window events too: counting them would never stop.
    let input = window_events
        .read()
        .filter(|event| !matches!(event, WindowEvent::RequestRedraw(_)))
        .count()
        > 0;
    if input || !new_bounds.is_empty() {
        *settle_frames = SETTLE_FRAMES;
    }

    let mut camera_moving = false;
    for (entity, camera) in &cameras {
        let previous = previous_poses.insert(entity, pose(camera));
        camera_moving |= is_moving(camera, previous.as_ref());
    }

    if *settle_frames > 0
        || time.elapsed_secs() < STARTUP_SECONDS
        || camera_moving
        || day_cycle.is_some_and(|day_cycle| day_cycle.active)
    {
        redraw.write(RequestRedraw);
    }
    *settle_frames = settle_frames.saturating_sub(1);
}

/// Distance to its target under which the camera is considered arrived (the one under which
/// `bevy_panorbit_camera` snaps to the target).
const CAMERA_EPSILON: f32 = 0.001;

/// Yaw, pitch, radius and focus of a [`PanOrbitCamera`].
type CameraPose = (Option<f32>, Option<f32>, Option<f32>, Vec3);

fn pose(camera: &PanOrbitCamera) -> CameraPose {
    (camera.yaw, camera.pitch, camera.radius, camera.focus)
}

/// Whether the smoothed camera is still going to its target.
///
/// It may never reach it exactly: the camera snaps to the target yaw, pitch and radius, but only to
/// the X coordinate of the target focus: with a steady frame rate, rounding can stop the others just
/// before it. So it has also arrived when it is close enough, or when it doesn't move anymore.
fn is_moving(camera: &PanOrbitCamera, previous: Option<&CameraPose>) -> bool {
    let is_away =
        |value: Option<f32>, target: f32| value.is_none_or(|v| (v - target).abs() > CAMERA_EPSILON);
    camera.force_update
        || previous != Some(&pose(camera))
            && (is_away(camera.yaw, camera.target_yaw)
                || is_away(camera.pitch, camera.target_pitch)
                || is_away(camera.radius, camera.target_radius)
                || camera.focus.distance(camera.target_focus) > CAMERA_EPSILON)
}
