//! Day/night cycle moving every [`DirectionalLight`] (`Space` toggles the animation), around a
//! vertical axis whose orientation (azimuth) can be changed.

use std::f32::consts::PI;

use bevy::{
    feathers::controls::FeathersSlider,
    prelude::*,
    scene::{bsn_list, Scene},
    ui_widgets::{slider_self_update, SliderPrecision, SliderStep, SliderValue, ValueChange},
};

use super::ui::{checkbox, label_row, section, slider};

/// Plugin animating the sun.
pub struct SunPlugin {
    /// Initial state of the animation.
    pub active: bool,
}

impl Plugin for SunPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(DayCycle {
            active: self.active,
            ..default()
        })
        .add_systems(
            Update,
            (
                toggle_day_cycle.run_if(not(super::ui::is_typing)),
                advance_day_cycle,
                apply_day_cycle,
                sync_time_slider,
            )
                .chain(),
        );
    }
}

/// State of the day/night cycle.
#[derive(Resource, Debug)]
pub struct DayCycle {
    /// Day progression from 0.0 (midnight) to 1.0 (next midnight).
    pub progress: f32,
    /// Progression per second during the day (nights are 10× faster).
    pub speed: f32,
    /// Whether the sun moves.
    pub active: bool,
    /// Rotation of the sun trajectory around the vertical axis, in degrees (0: default path).
    pub azimuth: f32,
}

impl Default for DayCycle {
    fn default() -> Self {
        Self {
            // Dawn + a bit, so that the scene is lit at startup.
            progress: 0.32,
            speed: 0.02,
            active: false,
            azimuth: 0.0,
        }
    }
}

/// UI section controlling the [`DayCycle`].
pub fn sun_section(day_cycle: &DayCycle) -> impl Scene {
    let progress = day_cycle.progress;
    section(
        "Sun",
        true,
        bsn_list! {
            @checkbox(
                "Animate (Space)",
                day_cycle.active,
                |change: On<ValueChange<bool>>, mut day_cycle: ResMut<DayCycle>| {
                    day_cycle.active = change.value;
                }
            )
            --
            @label_row("Time of day", bsn_list! {
                @FeathersSlider {
                    @min: 0.0,
                    @max: 1.0,
                }
                SunTimeSlider
                SliderValue({progress})
                SliderStep(0.01)
                SliderPrecision(2)
                on(slider_self_update)
                on(|change: On<ValueChange<f32>>, mut day_cycle: ResMut<DayCycle>| {
                    day_cycle.progress = change.value;
                })
            })
            --
            @slider(
                "Azimuth (°)",
                -180.0,
                180.0,
                day_cycle.azimuth,
                1.0,
                0,
                |change: On<ValueChange<f32>>, mut day_cycle: ResMut<DayCycle>| {
                    day_cycle.azimuth = change.value;
                }
            )
            --
            @slider(
                "Speed",
                0.0,
                0.2,
                day_cycle.speed,
                0.005,
                3,
                |change: On<ValueChange<f32>>, mut day_cycle: ResMut<DayCycle>| {
                    day_cycle.speed = change.value;
                }
            )
        },
    )
}

/// Marks the "time of day" slider, kept in sync while the sun moves.
#[derive(Component, Default, Clone)]
struct SunTimeSlider;

fn toggle_day_cycle(keyboard: Res<ButtonInput<KeyCode>>, mut day_cycle: ResMut<DayCycle>) {
    if keyboard.just_pressed(KeyCode::Space) {
        day_cycle.active = !day_cycle.active;
    }
}

fn advance_day_cycle(time: Res<Time>, mut day_cycle: ResMut<DayCycle>) {
    if !day_cycle.active {
        return;
    }
    let is_night = (day_cycle.progress * 2.0 * PI).sin() <= 0.0;
    // Speed up the night so that we don't wait long in the dark.
    let speed = if is_night {
        day_cycle.speed * 10.0
    } else {
        day_cycle.speed
    };
    day_cycle.progress = (day_cycle.progress + speed * time.delta_secs()).rem_euclid(1.0);
}

fn apply_day_cycle(
    day_cycle: Res<DayCycle>,
    mut lights: Query<(&mut Transform, &mut DirectionalLight)>,
) {
    if !day_cycle.is_changed() {
        return;
    }
    let angle = day_cycle.progress * 2.0 * PI;
    let sun_height = angle.sin();

    let azimuth = Quat::from_rotation_y(day_cycle.azimuth.to_radians());
    for (mut transform, mut light) in &mut lights {
        // East -> West trajectory, turned around the vertical axis by the azimuth.
        transform.rotation = azimuth * Quat::from_rotation_x(-angle);

        if sun_height > 0.0 {
            light.illuminance = sun_height * light_consts::lux::AMBIENT_DAYLIGHT;
            // Red/orange at dawn and dusk, white/yellow at noon.
            let sunset = LinearRgba::rgb(1.0, 0.4, 0.2);
            let noon = LinearRgba::rgb(1.0, 1.0, 0.9);
            light.color = sunset.mix(&noon, sun_height.clamp(0.0, 1.0)).into();
        } else {
            // Faint cool tint at night.
            light.illuminance = 0.1;
            light.color = Color::linear_rgb(0.1, 0.1, 0.2);
        }
    }
}

fn sync_time_slider(
    day_cycle: Res<DayCycle>,
    sliders: Query<Entity, With<SunTimeSlider>>,
    mut commands: Commands,
) {
    if !day_cycle.active {
        return;
    }
    // `SliderValue` is immutable: it is replaced, not mutated.
    for entity in &sliders {
        commands
            .entity(entity)
            .insert(SliderValue(day_cycle.progress));
    }
}
