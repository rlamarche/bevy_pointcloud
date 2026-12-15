//! Small widget kit shared by the examples, built on top of `bevy_feathers` and BSN.
//!
//! Every widget takes the observer reacting to its value directly, so an example declares its
//! controls next to the code they drive:
//!
//! ```ignore
//! commands.spawn_scene(panel("My example", bsn_list! {
//!     @section("Rendering", true, bsn_list! {
//!         @slider("Point size", 0.1, 5.0, 1.0, 0.1, 1,
//!             |change: On<ValueChange<f32>>, mut q: Query<&mut SplatSettings>| { … })
//!     })
//! }));
//! ```
//!
//! Heavy settings (budgets, octree traversal parameters) should only be applied when
//! `ValueChange::is_final` is set, i.e. when the slider is released.

use std::fmt::Debug;

use bevy::{
    ecs::system::IntoObserverSystem,
    feathers::{
        containers::{pane_header, subpane, subpane_body, subpane_header},
        controls::{
            FeathersButton, FeathersCheckbox, FeathersDisclosureToggle, FeathersRadio,
            FeathersSlider,
        },
        dark_theme::create_dark_theme,
        display::{caption, label, label_small},
        theme::{ThemeBackgroundColor, ThemeTextColor, ThemedText, UiTheme},
        tokens, FeathersPlugins,
    },
    input_focus::{tab_navigation::TabGroup, InputFocus},
    picking::events::{PointerClick, PointerDrag},
    prelude::*,
    scene::{bsn, bsn_list, Scene, SceneList},
    text::EditableText,
    ui::Checked,
    ui_widgets::{
        checkbox_self_update, slider_self_update, Activate, RadioGroup, ScrollArea,
        SliderPrecision, SliderStep, SliderValue, ValueChange,
    },
};

/// Width of the settings panel, in logical pixels.
const PANEL_WIDTH: f32 = 300.0;

/// Installs `bevy_feathers` with the dark theme and the panel/section behaviors.
pub struct ExampleUiPlugin;

impl Plugin for ExampleUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeathersPlugins)
            .insert_resource(UiTheme(create_dark_theme()))
            .add_systems(
                Update,
                (
                    toggle_panels_visibility.run_if(not(is_typing)),
                    sync_sections,
                ),
            );
    }
}

/// Registers the [`Choice<T>`] event used by [`choice`] radio groups.
pub trait ChoiceAppExt {
    /// Keeps the radio buttons of every [`choice`] group of type `T` in sync with the last
    /// [`Choice<T>`] event (whether it comes from the UI, the keyboard or code).
    fn add_choice<T: ChoiceValue>(&mut self) -> &mut Self;
}

impl ChoiceAppExt for App {
    fn add_choice<T: ChoiceValue>(&mut self) -> &mut Self {
        self.add_observer(sync_choice_radios::<T>)
    }
}

/// Values selectable with a [`choice`] radio group.
pub trait ChoiceValue: Clone + PartialEq + Debug + Send + Sync + 'static {}
impl<T: Clone + PartialEq + Debug + Send + Sync + 'static> ChoiceValue for T {}

/// Global event triggered when a [`choice`] radio group selects a value. Trigger it from code to
/// change the selection (the radios follow).
#[derive(Event, Debug, Clone, Deref)]
pub struct Choice<T: ChoiceValue>(pub T);

// ---------------------------------------------------------------------------
// Containers
// ---------------------------------------------------------------------------

/// Root of a settings panel. `H` toggles the visibility of every panel.
#[derive(Component, Default, Clone)]
pub struct UiPanel;

/// A collapsible container: a header (with a [`FeathersDisclosureToggle`]) and a body.
#[derive(Component, Clone)]
struct Section {
    open: bool,
}

impl Default for Section {
    fn default() -> Self {
        Self { open: true }
    }
}

/// Body of a [`Section`], hidden when the section is collapsed. Direct child of the section.
#[derive(Component, Default, Clone)]
struct SectionBody;

/// Header of a [`Section`]. Direct child of the section.
#[derive(Component, Default, Clone)]
struct SectionHeader;

/// The disclosure toggle of a [`Section`] header.
#[derive(Component, Default, Clone)]
struct SectionToggle;

/// A draggable, collapsible settings panel anchored to the top right corner of the window.
pub fn panel(title: &str, contents: impl SceneList) -> impl Scene {
    bsn! {
        Node {
            position_type: PositionType::Absolute,
            top: px(8),
            right: px(8),
            width: px(PANEL_WIDTH),
            max_height: Val::Vh(95.0),
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            border_radius: BorderRadius::all(px(6)),
        }
        UiPanel
        Section { open: true }
        TabGroup
        UiTransform
        BoxShadow::new(
            Srgba::BLACK.with_alpha(0.8).into(),
            px(0),
            px(2),
            px(1),
            px(6),
        )
        Children [
            @pane_header()
            SectionHeader
            on(drag_panel)
            Children [
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(8),
                }
                Children [
                    @disclosure_toggle(true)
                    --
                    Text(title)
                    ThemedText
                ]
                --
                @label_small("H: hide")
            ]
            --
            Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Stretch,
                row_gap: px(6),
                padding: px(6),
                overflow: Overflow::scroll_y(),
                flex_shrink: 1.0,
                min_height: px(0),
                border_radius: BorderRadius::bottom(px(6)),
            }
            SectionBody
            ScrollArea
            ThemeBackgroundColor(tokens::PANE_BODY_BG)
            Children [
                @super::stats::perf_section(true)
                --
                {contents}
            ]
        ]
    }
}

/// A collapsible group of controls inside a [`panel`].
pub fn section(title: &str, open: bool, contents: impl SceneList) -> impl Scene {
    bsn! {
        @subpane()
        Section { open: {open} }
        Children [
            @subpane_header()
            SectionHeader
            on(toggle_section_on_click)
            Children [
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(8),
                }
                Children [
                    @disclosure_toggle(open)
                    --
                    @caption(title)
                ]
            ]
            --
            @subpane_body()
            SectionBody
            Children [
                {contents}
            ]
        ]
    }
}

/// Lays out its contents horizontally, wrapping when needed (e.g. a group of buttons).
pub fn row(contents: impl SceneList) -> impl Scene {
    bsn! {
        Node {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Wrap,
            align_items: AlignItems::Center,
            column_gap: px(4),
            row_gap: px(4),
        }
        Children [
            {contents}
        ]
    }
}

// ---------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------

/// A row with a fixed-width label on the left and the given controls on the right.
pub fn label_row(title: &str, contents: impl SceneList) -> impl Scene {
    bsn! {
        Node {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(8),
        }
        Children [
            Node {
                width: percent(42),
                flex_shrink: 0.0,
            }
            Children [ @label(title) ]
            --
            {contents}
        ]
    }
}

/// A labeled slider. The current value is displayed inside the slider.
pub fn slider<M: 'static>(
    title: &str,
    min: f32,
    max: f32,
    value: f32,
    step: f32,
    precision: i32,
    observer: impl IntoObserverSystem<ValueChange<f32>, M> + Clone + Send + Sync,
) -> impl Scene {
    label_row(
        title,
        bsn_list! {
            @FeathersSlider {
                @min: min,
                @max: max,
            }
            SliderValue({value})
            SliderStep({step})
            SliderPrecision({precision})
            on(slider_self_update)
            on(observer)
        },
    )
}

/// A labeled checkbox.
pub fn checkbox<M: 'static>(
    title: &str,
    checked: bool,
    observer: impl IntoObserverSystem<ValueChange<bool>, M> + Clone + Send + Sync,
) -> impl Scene {
    bsn! {
        @FeathersCheckbox {
            @caption: bsn! { @caption(title) }
        }
        @checked_if(checked)
        on(checkbox_self_update)
        on(observer)
    }
}

/// A push button.
pub fn button<M: 'static>(
    title: &str,
    observer: impl IntoObserverSystem<Activate, M> + Clone + Send + Sync,
) -> impl Scene {
    bsn! {
        @FeathersButton {
            @caption: bsn! { @caption(title) },
        }
        on(observer)
    }
}

/// Marks a radio button of a [`choice`] group. Values are identified by their `Debug`
/// representation, so that the component does not need to be generic (BSN templates).
#[derive(Component, Default, Clone)]
struct ChoiceRadio {
    /// `type_name` of the value type.
    group: String,
    /// `Debug` representation of the value.
    key: String,
}

fn choice_key<T: ChoiceValue>(value: &T) -> (String, String) {
    (std::any::type_name::<T>().to_owned(), format!("{value:?}"))
}

/// A group of radio buttons selecting one value of type `T`. Selecting a value triggers
/// [`Choice<T>`]; the app must call [`ChoiceAppExt::add_choice`] for `T`.
pub fn choice<T: ChoiceValue>(title: &str, options: Vec<(&str, T)>, selected: T) -> impl Scene {
    let values: Vec<T> = options.iter().map(|(_, value)| value.clone()).collect();
    let radios: Vec<Box<dyn SceneList>> = options
        .into_iter()
        .map(|(name, value)| -> Box<dyn SceneList> {
            let (group, key) = choice_key(&value);
            Box::new(bsn_list! {
                @FeathersRadio {
                    @caption: bsn! { @caption(name) }
                }
                ChoiceRadio { group: {group}, key: {key} }
                @checked_if(value == selected)
            })
        })
        .collect();

    bsn! {
        Node {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            row_gap: px(4),
        }
        Children [
            @label_small(title)
            --
            Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(12),
                row_gap: px(4),
            }
            RadioGroup
            on(
                move |change: On<ValueChange<Entity>>,
                      radios: Query<&ChoiceRadio>,
                      mut commands: Commands| {
                    let Ok(radio) = radios.get(change.value) else {
                        return;
                    };
                    if let Some(value) = values
                        .iter()
                        .find(|value| choice_key(*value) == (radio.group.clone(), radio.key.clone()))
                    {
                        commands.trigger(Choice(value.clone()));
                    }
                }
            )
            Children [
                {radios}
            ]
        ]
    }
}

/// A dimmed, small, wrapping text (help, keyboard shortcuts…).
pub fn hint(text: &str) -> impl Scene {
    bsn! {
        Text(text)
        TextFont {
            font_size: FontSize::Px(11.0),
        }
        ThemeTextColor(tokens::TEXT_DIM)
    }
}

/// A text that systems update: add a marker component after it (`@dynamic_text() MyMarker`).
pub fn dynamic_text() -> impl Scene {
    bsn! {
        Text("")
        TextFont {
            font_size: FontSize::Px(12.0),
        }
        ThemeTextColor(tokens::TEXT_MAIN)
    }
}

// ---------------------------------------------------------------------------
// Internals
// ---------------------------------------------------------------------------

fn checked_if(checked: bool) -> Box<dyn Scene> {
    if checked {
        Box::new(bsn! { Checked })
    } else {
        Box::new(bsn! {})
    }
}

fn disclosure_toggle(open: bool) -> impl Scene {
    bsn! {
        @FeathersDisclosureToggle
        SectionToggle
        @checked_if(open)
        on(toggle_section_from_toggle)
    }
}

fn find_section(
    entity: Entity,
    parents: &Query<&ChildOf>,
    sections: &Query<&mut Section>,
) -> Option<Entity> {
    parents
        .iter_ancestors(entity)
        .find(|ancestor| sections.contains(*ancestor))
}

fn toggle_section_from_toggle(
    change: On<ValueChange<bool>>,
    parents: Query<&ChildOf>,
    mut sections: Query<&mut Section>,
) {
    if let Some(entity) = find_section(change.source, &parents, &sections)
        && let Ok(mut section) = sections.get_mut(entity)
    {
        section.open = change.value;
    }
}

fn toggle_section_on_click(
    click: On<PointerClick>,
    parents: Query<&ChildOf>,
    mut sections: Query<&mut Section>,
) {
    if let Some(entity) = find_section(click.entity, &parents, &sections)
        && let Ok(mut section) = sections.get_mut(entity)
    {
        section.open = !section.open;
    }
}

/// Applies `Section::open` to the section body display and to the disclosure toggle.
fn sync_sections(
    sections: Query<(&Section, &Children), Changed<Section>>,
    children: Query<&Children>,
    mut bodies: Query<&mut Node, With<SectionBody>>,
    headers: Query<(), With<SectionHeader>>,
    toggles: Query<Has<Checked>, With<SectionToggle>>,
    mut commands: Commands,
) {
    for (section, section_children) in &sections {
        for child in section_children.iter() {
            if let Ok(mut node) = bodies.get_mut(child) {
                let display = if section.open {
                    Display::Flex
                } else {
                    Display::None
                };
                if node.display != display {
                    node.display = display;
                }
            } else if headers.contains(child) {
                for descendant in children.iter_descendants(child) {
                    if let Ok(checked) = toggles.get(descendant) {
                        if section.open && !checked {
                            commands.entity(descendant).insert(Checked);
                        } else if !section.open && checked {
                            commands.entity(descendant).remove::<Checked>();
                        }
                    }
                }
            }
        }
    }
}

fn sync_choice_radios<T: ChoiceValue>(
    choice: On<Choice<T>>,
    radios: Query<(Entity, &ChoiceRadio, Has<Checked>)>,
    mut commands: Commands,
) {
    let (group, key) = choice_key(&choice.0);
    for (entity, radio, checked) in &radios {
        if radio.group != group {
            continue;
        }
        let should_be_checked = radio.key == key;
        if should_be_checked && !checked {
            commands.entity(entity).insert(Checked);
        } else if !should_be_checked && checked {
            commands.entity(entity).remove::<Checked>();
        }
    }
}

/// Moves the whole panel when its header is dragged.
fn drag_panel(
    drag: On<PointerDrag>,
    parents: Query<&ChildOf>,
    mut panels: Query<&mut UiTransform, With<UiPanel>>,
) {
    let Some(panel) = parents
        .iter_ancestors(drag.entity)
        .find(|ancestor| panels.contains(*ancestor))
    else {
        return;
    };
    let Ok(mut transform) = panels.get_mut(panel) else {
        return;
    };
    if let Val::Px(x) = &mut transform.translation.x {
        *x += drag.delta.x;
    } else {
        transform.translation.x = px(drag.delta.x);
    }
    if let Val::Px(y) = &mut transform.translation.y {
        *y += drag.delta.y;
    } else {
        transform.translation.y = px(drag.delta.y);
    }
}

/// Run condition: a text field has the keyboard focus, so keyboard shortcuts must be ignored.
pub fn is_typing(focus: Option<Res<InputFocus>>, fields: Query<(), With<EditableText>>) -> bool {
    focus
        .and_then(|focus| focus.get())
        .is_some_and(|entity| fields.contains(entity))
}

fn toggle_panels_visibility(
    keyboard: Res<ButtonInput<KeyCode>>,
    mut panels: Query<&mut Visibility, With<UiPanel>>,
) {
    if keyboard.just_pressed(KeyCode::KeyH) {
        for mut visibility in &mut panels {
            *visibility = match *visibility {
                Visibility::Hidden => Visibility::Inherited,
                _ => Visibility::Hidden,
            };
        }
    }
}
