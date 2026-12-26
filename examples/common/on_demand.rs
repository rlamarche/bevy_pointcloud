//! Renders only when something changes, instead of continuously.
//!
//! The point cloud server requests the frames streaming needs. This plugin requests the ones the
//! rest of an example needs: inputs, camera smoothing, sun animation.

use bevy::{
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
    cameras: Query<&PanOrbitCamera>,
    day_cycle: Option<Res<DayCycle>>,
    time: Res<Time<Real>>,
    mut settle_frames: Local<u8>,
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

    if *settle_frames > 0
        || time.elapsed_secs() < STARTUP_SECONDS
        || cameras.iter().any(is_moving)
        || day_cycle.is_some_and(|day_cycle| day_cycle.active)
    {
        redraw.write(RequestRedraw);
    }
    *settle_frames = settle_frames.saturating_sub(1);
}

/// Whether the smoothed camera has not reached its target yet (it snaps to it when close).
fn is_moving(camera: &PanOrbitCamera) -> bool {
    camera.force_update
        || camera.yaw != Some(camera.target_yaw)
        || camera.pitch != Some(camera.target_pitch)
        || camera.radius != Some(camera.target_radius)
        || camera.focus != camera.target_focus
}
