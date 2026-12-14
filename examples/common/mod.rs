//! Code shared by the examples (not an example itself: Cargo ignores `examples/*/mod.rs`).
//!
//! - [`camera_input`]: keeps the UI and the camera controllers from fighting over the mouse;
//! - [`framing`]: recenters point clouds and frames the camera once their bounds are known;
//! - [`gizmos`]: draws the bounds of the visible octree nodes (`B`);
//! - [`stats`]: streaming statistics and memory budgets;
//! - [`sun`]: day/night cycle (`Space`);
//! - [`ui`]: settings panel and widgets built on `bevy_feathers`.

// Each example only uses a subset of this module.
#![allow(dead_code, reason = "shared between examples, each one uses a subset")]

pub mod camera_input;
pub mod framing;
pub mod gizmos;
pub mod stats;
pub mod sun;
pub mod ui;

use bevy::prelude::*;

/// Common plugins of the interactive examples: UI kit, camera/UI input arbitration, framing and
/// node bounds gizmos.
pub struct ExamplePlugin;

impl Plugin for ExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ui::ExampleUiPlugin,
            camera_input::CameraInputPlugin,
            framing::FramingPlugin,
            gizmos::NodeBoundsPlugin,
            stats::StatsPlugin,
        ));
    }
}

/// Everything an example usually needs.
#[allow(unused_imports, reason = "each example only uses a subset")]
pub mod prelude {
    pub use super::{
        framing::{FrameOnLoad, Recenter, ReframeCamera},
        sun::{sun_section, DayCycle, SunPlugin},
        ui::{
            button, checkbox, choice, dynamic_text, hint, label_row, panel, row, section, slider,
            Choice, ChoiceAppExt,
        },
        ExamplePlugin,
    };
    pub use bevy::{
        scene::{bsn, bsn_list},
        ui_widgets::{Activate, ValueChange},
    };
}
