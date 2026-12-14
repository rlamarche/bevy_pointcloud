//! Arbitrates mouse input between the UI and the camera controllers.
//!
//! The state is recomputed every frame from sources that cannot get out of sync (the picking
//! [`HoverMap`] and [`ButtonInput<MouseButton>`]) instead of being tracked with pairs of events
//! (`DragStart`/`DragEnd`, `Over`/`Out`). Event pairs can be broken (pointer cancel, focus loss,
//! pointer capture by a slider…), which used to leave the camera disabled for good.

use bevy::{
    camera_controller::{free_camera::FreeCameraState, pan_camera::PanCamera},
    picking::{hover::HoverMap, pointer::PointerId, PickingSystems},
    prelude::*,
    ui::ComputedNode,
    window::WindowFocused,
};
use bevy_panorbit_camera::PanOrbitCamera;

/// Plugin gating [`PanOrbitCamera`], [`PanCamera`] and [`FreeCameraState`] while the UI uses the
/// mouse.
pub struct CameraInputPlugin;

impl Plugin for CameraInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PointerOwner>()
            .init_resource::<PointerOverUi>()
            .add_systems(
            PreUpdate,
            (update_pointer_owner, gate_camera_controllers)
                .chain()
                .after(PickingSystems::Hover),
        );
    }
}

/// Who owns the mouse for the current press.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerOwner {
    /// No mouse button is pressed.
    #[default]
    None,
    /// The press started over the UI: the camera ignores it until every button is released.
    Ui,
    /// The press started over the 3D view: the camera keeps it even if the cursor crosses the UI.
    Camera,
}

/// Whether the mouse currently hovers any UI node, updated every frame.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq, Deref)]
pub struct PointerOverUi(pub bool);

fn update_pointer_owner(
    hover_map: Res<HoverMap>,
    ui_nodes: Query<Option<&Pickable>, With<ComputedNode>>,
    mut focus_events: MessageReader<WindowFocused>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    mut owner: ResMut<PointerOwner>,
    mut pointer_over_ui: ResMut<PointerOverUi>,
) {
    let over_ui = hover_map
        .get(&PointerId::Mouse)
        .is_some_and(|hovered| {
            hovered.keys().any(|entity| {
                // Nodes letting the pointer through (e.g. the full-window plane of
                // `DiagnosticsOverlay`, `should_block_lower: false`) are not "over the UI".
                ui_nodes
                    .get(*entity)
                    .is_ok_and(|pickable| pickable.is_none_or(|pickable| pickable.should_block_lower))
            })
        });
    pointer_over_ui.set_if_neq(PointerOverUi(over_ui));

    // Bevy only resets the keyboard on focus loss: a button released outside of a focused window
    // (alt-tab during a drag) would otherwise stay pressed forever.
    if focus_events.read().any(|event| !event.focused) {
        mouse.release_all();
    }

    if mouse.get_pressed().next().is_none() {
        owner.set_if_neq(PointerOwner::None);
    } else if mouse.get_just_pressed().next().is_some() && *owner == PointerOwner::None {
        // A slider being dragged captures the pointer, so the hover map still reports it.
        owner.set_if_neq(if over_ui {
            PointerOwner::Ui
        } else {
            PointerOwner::Camera
        });
    }
}

fn gate_camera_controllers(
    owner: Res<PointerOwner>,
    over_ui: Res<PointerOverUi>,
    mut orbit_cameras: Query<&mut PanOrbitCamera>,
    mut pan_cameras: Query<&mut PanCamera>,
    mut free_cameras: Query<&mut FreeCameraState>,
) {
    let over_ui = **over_ui;

    // Orbit and pan cameras: also ignore the mouse wheel while hovering the UI (it scrolls the
    // panel).
    let orbit_enabled = match *owner {
        PointerOwner::Ui => false,
        PointerOwner::Camera => true,
        PointerOwner::None => !over_ui,
    };
    for mut camera in &mut orbit_cameras {
        if camera.enabled != orbit_enabled {
            camera.enabled = orbit_enabled;
        }
    }
    for mut camera in &mut pan_cameras {
        if camera.enabled != orbit_enabled {
            camera.enabled = orbit_enabled;
        }
    }

    // Free camera: keep keyboard movement while hovering, only block presses started on the UI.
    let free_enabled = *owner != PointerOwner::Ui;
    for mut state in &mut free_cameras {
        if state.enabled != free_enabled {
            state.enabled = free_enabled;
        }
    }
}
