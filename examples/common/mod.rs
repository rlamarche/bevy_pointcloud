//! Code shared by the examples (not an example itself: Cargo ignores `examples/*/mod.rs`).
//!
//! - [`camera_input`]: keeps the UI and the camera controllers from fighting over the mouse;
//! - [`controls`]: settings widgets shared by several examples (point size, LOD, EDL…);
//! - [`framing`]: recenters point clouds and frames the camera once their bounds are known;
//! - [`gizmos`]: draws the bounds of the visible octree nodes (`B`);
//! - [`on_demand`]: renders frames only when needed;
//! - [`stats`]: streaming statistics and memory budgets;
//! - [`sun`]: day/night cycle (`Space`);
//! - [`ui`]: settings panel and widgets built on `bevy_feathers`.

// Each example only uses a subset of this module.
#![allow(dead_code, reason = "shared between examples, each one uses a subset")]

pub mod camera_input;
pub mod controls;
pub mod framing;
pub mod gizmos;
pub mod on_demand;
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
#[expect(unused_imports, reason = "each example only uses a subset")]
pub mod prelude {
    pub use super::{
        controls::{
            camera_lod_sliders, edit_asset, edit_components, edit_components_on_release,
            edl_checkbox, lod_section, point_size_slider, reframe_button, round_splats_checkbox,
            shadow_lod_sliders,
        },
        framing::{FrameOnLoad, Recenter, ReframeCamera},
        on_demand::{RenderOnDemand, RenderOnDemandPlugin},
        stats::stats_section,
        sun::{sun_section, DayCycle, SunPlugin},
        ui::{
            button, checkbox, choice, dynamic_text, hint, is_typing, label_row, panel, row,
            section, slider, Choice, ChoiceAppExt,
        },
        ExamplePlugin,
    };
    pub use bevy::{
        scene::{bsn, bsn_list},
        ui_widgets::{Activate, ValueChange},
    };
}
