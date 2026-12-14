//! Streaming statistics section: GPU/CPU residency against their budgets, loads in flight, and
//! runtime budget sliders.

use bevy::{
    feathers::{theme::ThemeBackgroundColor, tokens},
    prelude::*,
    scene::{bsn, bsn_list, Scene},
    ui_widgets::ValueChange,
};
use bevy_pointcloud::{
    GpuUploadQueue, PointCloudCpuServerTotalSize, PointCloudLoadTasks, PointCloudServerSettings,
    PointCloudServerTotalSize,
};

use super::ui::{dynamic_text, hint, section, slider};

const MIB: f32 = 1024.0 * 1024.0;

/// Plugin updating the widgets of [`stats_section`].
pub struct StatsPlugin;

impl Plugin for StatsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, update_stats);
    }
}

/// What a [`StatText`] or [`StatBar`] displays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Stat {
    #[default]
    Gpu,
    Cpu,
    Loads,
}

#[derive(Component, Default, Clone)]
struct StatText(Stat);

#[derive(Component, Default, Clone)]
struct StatBar(Stat);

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
            --
            @slider("CPU budget (MiB)", 16.0, 8192.0, 1024.0, 16.0, 0,
                |change: On<ValueChange<f32>>, mut settings: ResMut<PointCloudServerSettings>| {
                    if change.is_final {
                        settings.max_cpu_size = (change.value * MIB) as usize;
                    }
                }
            )
            --
            @hint("Budgets apply on release; the CPU budget is raised to the GPU one if needed. \
                   Keep point budget × bytes per point below the GPU budget to avoid swapping.")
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

fn update_stats(
    settings: Res<PointCloudServerSettings>,
    gpu: Res<PointCloudServerTotalSize>,
    cpu: Res<PointCloudCpuServerTotalSize>,
    upload_queue: Res<GpuUploadQueue>,
    load_tasks: Res<PointCloudLoadTasks>,
    mut texts: Query<(&mut Text, &StatText)>,
    bars: Query<(&StatBar, &Children)>,
    mut fills: Query<(&mut Node, &mut BackgroundColor)>,
) {
    let usage = |stat: Stat| match stat {
        Stat::Gpu => (gpu.total_size(), settings.max_size),
        Stat::Cpu => (cpu.total_size(), settings.max_cpu_size),
        Stat::Loads => (0, 0),
    };

    for (mut text, StatText(stat)) in &mut texts {
        let value = match stat {
            Stat::Gpu | Stat::Cpu => {
                let (used, max) = usage(*stat);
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
        };
        if text.0 != value {
            text.0 = value;
        }
    }

    for (StatBar(stat), children) in &bars {
        let (used, max) = usage(*stat);
        let ratio = if max == 0 {
            0.0
        } else {
            (used as f32 / max as f32).clamp(0.0, 1.0)
        };
        for child in children.iter() {
            if let Ok((mut node, mut color)) = fills.get_mut(child) {
                node.width = percent(ratio * 100.0);
                // Blue, turning orange then red when close to the budget.
                color.0 = if ratio > 0.95 {
                    Color::srgb(0.9, 0.25, 0.2)
                } else if ratio > 0.8 {
                    Color::srgb(1.0, 0.6, 0.2)
                } else {
                    Color::srgb(0.3, 0.6, 1.0)
                };
            }
        }
    }
}
