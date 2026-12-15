//! Controls shared by several examples: point size, round splats, Eye Dome Lighting, level of
//! detail, reframing, plus observer builders editing components or assets from a widget.
//!
//! The query filter `F` selects the entities a control applies to (`()` for all of them).

use bevy::{
    ecs::{component::Mutable, query::QueryFilter},
    prelude::*,
    scene::{bsn, bsn_list, Scene},
    ui_widgets::{Activate, ValueChange},
};
use bevy_pointcloud::{PointCloudViewSettings, PointCloudVisibilitySettings, SplatSettings};

use super::{
    framing::ReframeCamera,
    ui::{button, checkbox, hint, section, slider},
};

/// Observer applying `apply(component, value)` to every `C` matching `F` when the widget value
/// changes.
pub fn edit_components<C, F, T>(
    apply: fn(&mut C, T),
) -> impl Fn(On<ValueChange<T>>, Query<&mut C, F>) + Clone + Send + Sync + 'static
where
    C: Component<Mutability = Mutable>,
    F: QueryFilter + 'static,
    T: Copy + Send + Sync + 'static,
{
    move |change, mut components| {
        for mut component in &mut components {
            apply(&mut component, change.value);
        }
    }
}

/// Like [`edit_components`], but only once the interaction ends (slider released). For settings
/// that are expensive to change, like the visibility traversal parameters.
pub fn edit_components_on_release<C, F, T>(
    apply: fn(&mut C, T),
) -> impl Fn(On<ValueChange<T>>, Query<&mut C, F>) + Clone + Send + Sync + 'static
where
    C: Component<Mutability = Mutable>,
    F: QueryFilter + 'static,
    T: Copy + Send + Sync + 'static,
{
    move |change, mut components| {
        if change.is_final {
            for mut component in &mut components {
                apply(&mut component, change.value);
            }
        }
    }
}

/// Observer applying `apply(asset, value)` to the asset behind `handle` when the widget value
/// changes (typically a material shared by the point clouds).
pub fn edit_asset<A, T>(
    handle: Handle<A>,
    apply: fn(&mut A, T),
) -> impl Fn(On<ValueChange<T>>, ResMut<Assets<A>>) + Clone + Send + Sync + 'static
where
    A: Asset,
    T: Copy + Send + Sync + 'static,
{
    move |change, mut assets| {
        if let Some(mut asset) = assets.get_mut(&handle) {
            apply(&mut asset, change.value);
        }
    }
}

/// Point size slider for the [`SplatSettings`] of the entities matching `F`.
pub fn point_size_slider<F: QueryFilter + 'static>(
    min: f32,
    max: f32,
    value: f32,
    step: f32,
    precision: i32,
) -> impl Scene {
    slider(
        "Point size",
        min,
        max,
        value,
        step,
        precision,
        edit_components::<SplatSettings, F, f32>(|splat, size| splat.point_size = size),
    )
}

/// Round (disc) or square splats for the entities matching `F`.
pub fn round_splats_checkbox<F: QueryFilter + 'static>(checked: bool) -> impl Scene {
    checkbox(
        "Round splats",
        checked,
        edit_components::<SplatSettings, F, bool>(|splat, round| {
            splat.radius = round.then_some(0.5);
        }),
    )
}

/// Eye Dome Lighting of the cameras.
pub fn edl_checkbox(checked: bool) -> impl Scene {
    checkbox(
        "Eye Dome Lighting",
        checked,
        edit_components::<PointCloudViewSettings, With<Camera>, bool>(|view, enabled| {
            view.edl_enabled = enabled;
        }),
    )
}

/// Point budget (in millions of points, up to `max_budget_m`) and minimum node size sliders for
/// the [`PointCloudVisibilitySettings`] of the views matching `F` (cameras or lights).
pub fn lod_sliders<F: QueryFilter + 'static>(
    titles: (&'static str, &'static str),
    max_budget_m: f32,
    settings: &PointCloudVisibilitySettings,
) -> impl Scene + use<F> {
    let budget = settings
        .point_budget
        .map_or(max_budget_m, |budget| budget as f32 / 1e6);
    let min_radius = settings.min_radius.unwrap_or(0.0);
    // Wrapped in a column so that it can be used like a single widget.
    bsn! {
        Node {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            row_gap: px(6),
        }
        Children [
        @slider(titles.0, 0.1, max_budget_m, budget, 0.1, 1,
            edit_components_on_release::<PointCloudVisibilitySettings, F, f32>(|view, budget| {
                view.point_budget = Some((budget * 1e6) as usize);
            })
        )
        --
        @slider(titles.1, 0.0, 300.0, min_radius, 1.0, 0,
            edit_components_on_release::<PointCloudVisibilitySettings, F, f32>(|view, radius| {
                view.min_radius = Some(radius);
            })
        )
        ]
    }
}

/// [`lod_sliders`] of the cameras.
pub fn camera_lod_sliders(settings: &PointCloudVisibilitySettings) -> impl Scene + use<> {
    lod_sliders::<With<Camera>>(("Point budget (M)", "Min node size"), 30.0, settings)
}

/// [`lod_sliders`] of the directional lights (shadow casting).
pub fn shadow_lod_sliders(settings: &PointCloudVisibilitySettings) -> impl Scene + use<> {
    lod_sliders::<With<DirectionalLight>>(
        ("Shadow budget (M)", "Shadow min node size"),
        10.0,
        settings,
    )
}

/// "Level of detail" section for the cameras, starting from their `settings`.
pub fn lod_section(open: bool, settings: &PointCloudVisibilitySettings) -> impl Scene + use<> {
    section(
        "Level of detail",
        open,
        bsn_list! {
            @camera_lod_sliders(settings)
            --
            @hint("Applied when the slider is released.")
        },
    )
}

/// Frames the camera on the point clouds again.
pub fn reframe_button() -> impl Scene {
    button("Reframe", |_: On<Activate>, mut commands: Commands| {
        commands.trigger(ReframeCamera);
    })
}
