//! Statistics sections:
//! - [`perf_section`]: frame rate, visible points against the camera point budget, visibility
//!   traversal time (shown at the top of every [`panel`](super::ui::panel));
//! - [`stats_section`]: streaming server state (GPU/CPU residency against their budgets, loads in
//!   flight) with runtime budget sliders.

use bevy::{
    diagnostic::{Diagnostic, DiagnosticPath, DiagnosticsStore, FrameTimeDiagnosticsPlugin},
    feathers::{theme::ThemeBackgroundColor, tokens},
    prelude::*,
    scene::{bsn, bsn_list, Scene},
    ui_widgets::{SliderValue, ValueChange},
};
use bevy_pointcloud::{
    GpuUploadQueue, PointCloudCpuServerTotalSize, PointCloudLoadTasks, PointCloudServerSettings,
    PointCloudServerTotalSize, PointCloudVisibilitySettings, PointCloudVisiblityPlugin,
};

use super::ui::{dynamic_text, hint, section, slider};

const MIB: f32 = 1024.0 * 1024.0;

/// Plugin updating the widgets of [`stats_section`].
pub struct StatsPlugin;

impl Plugin for StatsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<FrameTimeDiagnosticsPlugin>() {
            app.add_plugins(FrameTimeDiagnosticsPlugin::default());
        }
        app.add_systems(Update, (update_stats, sync_budget_sliders));
    }
}

/// What a [`StatText`] or [`StatBar`] displays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Stat {
    #[default]
    Gpu,
    Cpu,
    Loads,
    Fps,
    Points,
    VisibilityTime,
}

#[derive(Component, Default, Clone)]
struct StatText(Stat);

#[derive(Component, Default, Clone)]
struct StatBar(Stat);

/// Row of a memory budget slider ([`Stat::Gpu`] or [`Stat::Cpu`]), showing the current settings.
#[derive(Component, Default, Clone)]
struct BudgetSlider(Stat);

/// UI section displaying the server residency and streaming state, with budget sliders.
pub fn stats_section(open: bool) -> impl Scene {
    section(
        "Streaming",
        open,
        bsn_list! {
            @dynamic_text() StatText(Stat::Gpu)
            --
            @usage_bar() StatBar(Stat::Gpu)
            --
            @dynamic_text() StatText(Stat::Cpu)
            --
            @usage_bar() StatBar(Stat::Cpu)
            --
            @dynamic_text() StatText(Stat::Loads)
            --
            @slider("GPU budget (MiB)", 16.0, 4096.0, 512.0, 16.0, 0,
                |change: On<ValueChange<f32>>, mut settings: ResMut<PointCloudServerSettings>| {
                    if change.is_final {
                        settings.max_size = (change.value * MIB) as usize;
                    }
                }
            )
            BudgetSlider(Stat::Gpu)
            --
            @slider("CPU budget (MiB)", 16.0, 8192.0, 1024.0, 16.0, 0,
                |change: On<ValueChange<f32>>, mut settings: ResMut<PointCloudServerSettings>| {
                    if change.is_final {
                        settings.max_cpu_size = (change.value * MIB) as usize;
                    }
                }
            )
            BudgetSlider(Stat::Cpu)
            --
            @hint("Budgets apply on release; the CPU budget is raised to the GPU one if needed. \
                   Keep point budget × bytes per point below the GPU budget to avoid swapping.")
        },
    )
}

/// UI section with the frame rate, the points selected by the camera traversal against its point
/// budget, and the traversal time. Included by [`panel`](super::ui::panel).
pub fn perf_section(open: bool) -> impl Scene {
    section(
        "Performance",
        open,
        bsn_list! {
            @dynamic_text() StatText(Stat::Fps)
            --
            @dynamic_text() StatText(Stat::Points)
            --
            @usage_bar() StatBar(Stat::Points)
            --
            @dynamic_text() StatText(Stat::VisibilityTime)
        },
    )
}

fn usage_bar() -> impl Scene {
    bsn! {
        Node {
            height: px(6),
            border_radius: BorderRadius::all(px(3)),
        }
        ThemeBackgroundColor(tokens::SLIDER_BG)
        Children [
            Node {
                width: percent(0),
                height: percent(100),
                border_radius: BorderRadius::all(px(3)),
            }
            BackgroundColor(Color::srgb(0.3, 0.6, 1.0))
        ]
    }
}

/// Shows the actual budgets (set by the example or clamped by the server) on the sliders.
fn sync_budget_sliders(
    settings: Res<PointCloudServerSettings>,
    rows: Query<(Entity, &BudgetSlider)>,
    added: Query<(), Added<BudgetSlider>>,
    children: Query<&Children>,
    sliders: Query<&SliderValue>,
    mut commands: Commands,
) {
    if !settings.is_changed() && added.is_empty() {
        return;
    }
    for (row, BudgetSlider(stat)) in &rows {
        let budget = match stat {
            Stat::Gpu => settings.max_size,
            _ => settings.max_cpu_size,
        } as f32
            / MIB;
        for entity in children.iter_descendants(row) {
            if sliders.get(entity).is_ok_and(|value| value.0 != budget) {
                // `SliderValue` is immutable: re-insert it.
                commands.entity(entity).insert(SliderValue(budget));
            }
        }
    }
}

fn smoothed(store: &DiagnosticsStore, path: &DiagnosticPath) -> Option<f64> {
    store.get(path).and_then(Diagnostic::smoothed)
}

fn latest(store: &DiagnosticsStore, path: &DiagnosticPath) -> Option<f64> {
    store.get(path).and_then(Diagnostic::value)
}

/// Mean frame time in ms, ignoring the pauses of an app that renders on demand.
fn frame_time(store: &DiagnosticsStore) -> Option<f64> {
    const PAUSE_MS: f64 = 250.0;
    let frames = store.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME)?;
    let (sum, count) = frames
        .values()
        .filter(|ms| **ms > 0.0 && **ms < PAUSE_MS)
        .fold((0.0, 0), |(sum, count), ms| (sum + ms, count + 1));
    (count > 0).then(|| sum / f64::from(count))
}

fn millions(points: f64) -> String {
    if points >= 1e6 {
        format!("{:.2} M", points / 1e6)
    } else {
        format!("{:.0} k", points / 1e3)
    }
}

#[expect(clippy::too_many_arguments, reason = "Bevy system")]
fn update_stats(
    store: Res<DiagnosticsStore>,
    settings: Res<PointCloudServerSettings>,
    gpu: Res<PointCloudServerTotalSize>,
    cpu: Res<PointCloudCpuServerTotalSize>,
    upload_queue: Res<GpuUploadQueue>,
    load_tasks: Res<PointCloudLoadTasks>,
    cameras: Query<(&Camera, &PointCloudVisibilitySettings)>,
    mut texts: Query<(&mut Text, &StatText)>,
    bars: Query<(&StatBar, &Children)>,
    mut fills: Query<(&mut Node, &mut BackgroundColor)>,
) {
    // Point budget of the first active camera (the one the panel is about).
    let point_budget = cameras
        .iter()
        .filter(|(camera, _)| camera.is_active)
        .min_by_key(|(camera, _)| camera.order)
        .and_then(|(_, settings)| settings.point_budget);
    let visible_points = latest(&store, &PointCloudVisiblityPlugin::BUDGET);

    // (used, max) of the bars, `None` when there is nothing to compare against.
    let usage = |stat: Stat| -> Option<(f64, f64)> {
        match stat {
            Stat::Gpu => Some((gpu.total_size() as f64, settings.max_size as f64)),
            Stat::Cpu => Some((cpu.total_size() as f64, settings.max_cpu_size as f64)),
            Stat::Points => Some((visible_points?, point_budget? as f64)),
            _ => None,
        }
    };

    for (mut text, StatText(stat)) in &mut texts {
        let value = match stat {
            Stat::Gpu | Stat::Cpu => {
                let (used, max) = usage(*stat).unwrap_or_default();
                format!(
                    "{}: {:.0} / {:.0} MiB",
                    if *stat == Stat::Gpu { "GPU" } else { "CPU" },
                    used as f32 / MIB,
                    max as f32 / MIB
                )
            }
            Stat::Loads => format!(
                "Loads: {} running, {} pending · upload queue: {}",
                load_tasks.chunk_loads_in_flight(),
                load_tasks.pending_chunk_loads(),
                upload_queue.len()
            ),
            Stat::Fps => match frame_time(&store) {
                Some(ms) => format!("FPS: {:.0} ({ms:.1} ms)", 1000.0 / ms),
                None => "FPS: -".to_string(),
            },
            Stat::Points => match (visible_points, point_budget) {
                (Some(points), Some(budget)) => format!(
                    "Points: {} / {} budget",
                    millions(points),
                    millions(budget as f64)
                ),
                (Some(points), None) => format!("Points: {} (no budget)", millions(points)),
                // Only octree point clouds go through the budgeted traversal.
                (None, _) => "Points: - (no octree point cloud)".to_string(),
            },
            Stat::VisibilityTime => {
                match smoothed(&store, &PointCloudVisiblityPlugin::VISIBILITY_CHECK_TIME) {
                    Some(ms) => format!("Visibility traversal: {ms:.2} ms"),
                    None => "Visibility traversal: -".to_string(),
                }
            }
        };
        if text.0 != value {
            text.0 = value;
        }
    }

    for (StatBar(stat), children) in &bars {
        let ratio = match usage(*stat) {
            Some((used, max)) if max > 0.0 => (used / max).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        };
        for child in children.iter() {
            if let Ok((mut node, mut color)) = fills.get_mut(child) {
                node.width = percent(ratio * 100.0);
                // Blue, turning orange then red when close to a memory budget (reaching the
                // point budget is the normal steady state, so that bar stays blue).
                let memory = matches!(stat, Stat::Gpu | Stat::Cpu);
                color.0 = if memory && ratio > 0.95 {
                    Color::srgb(0.9, 0.25, 0.2)
                } else if memory && ratio > 0.8 {
                    Color::srgb(1.0, 0.6, 0.2)
                } else {
                    Color::srgb(0.3, 0.6, 1.0)
                };
            }
        }
    }
}
