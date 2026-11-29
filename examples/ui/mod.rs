use bevy::{
    feathers::{
        controls::{FeathersButton, FeathersCheckbox, FeathersRadio, FeathersSlider},
        display::caption,
        theme::{ThemeBackgroundColor, ThemedText},
        tokens,
    },
    input_focus::tab_navigation::TabGroup,
    log::info,
    picking::prelude::*,
    prelude::*,
    ui::Checked,
    ui_widgets::{
        checkbox_self_update, slider_self_update, Activate, RadioGroup, SliderPrecision,
        SliderStep, SliderValue, ValueChange,
    },
};
use bevy_pointcloud::SplatOrientation;

// --- MATERIAL PRESETS ---

/// Available point cloud material presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PointCloudMaterialKind {
    #[default]
    Standard,
    Simple,
}

impl PointCloudMaterialKind {
    /// Cycles to the next material preset.
    pub fn next(self) -> Self {
        match self {
            Self::Standard => Self::Simple,
            Self::Simple => Self::Standard,
        }
    }
}

// ---------------------------------------------------------------------------
// Plugin
// ---------------------------------------------------------------------------

pub struct MyUiPlugin;

impl Plugin for MyUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UiState>()
            .init_resource::<UiSettings>()
            .add_systems(Startup, spawn_ui_root)
            .add_systems(Update, sync_radio_checked_state)
            .add_observer(on_hovering)
            .add_observer(on_dragging)
            .add_observer(on_change_visibility_setting)
            .add_observer(on_change_view_setting)
            .add_observer(on_change_material_mode_setting)
            .add_observer(on_select_material);
    }
}

// ---------------------------------------------------------------------------
// Resources & Events
// ---------------------------------------------------------------------------

#[derive(Resource, Default)]
pub struct UiState {
    pub hovering: bool,
    pub dragging: bool,
}

/// Shared render, visibility, and clipping settings mirrored into the UI.
#[derive(Resource)]
pub struct UiSettings {
    pub min_node_size: f32,
    pub point_budget: usize,
    pub light_min_node_size: f32,
    pub light_point_budget: usize,
    pub plane_distance_0: f32,
    pub plane_distance_1: f32,
    pub xray: bool,
    pub edl_enabled: bool,
    pub weighted_splats: bool,
    pub material: PointCloudMaterialKind,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            min_node_size: 30.0,
            point_budget: 10_000_000,
            light_min_node_size: 30.0,
            light_point_budget: 1_000_000,
            plane_distance_0: 20.0,
            plane_distance_1: 20.0,
            xray: false,
            edl_enabled: false,
            weighted_splats: false,
            material: PointCloudMaterialKind::default(),
        }
    }
}

#[derive(Event)]
pub struct UiHoveringEvent(pub bool);

#[derive(Event)]
pub struct UiDraggingEvent(pub bool);

#[derive(Event)]
pub struct UiClickDespawnEvent;

#[derive(Event)]
pub struct UiClickSpawnEvent;

#[derive(Event, Deref)]
pub struct UiClickSetSplatOrientation(pub SplatOrientation);

#[derive(Event, Deref)]
pub struct UiSelectMaterialEvent(pub PointCloudMaterialKind);

#[derive(Event)]
pub enum UiChangeVisibilitySetting {
    MinNodeSize(f32),
    PointBudget(usize),
    LightMinNodeSize(f32),
    LightPointBudget(usize),
}

#[derive(Event)]
pub enum UiChangeViewSetting {
    EdlEnabled(bool),
    PlaneDistance0(f32),
    PlaneDistance1(f32),
}

#[derive(Event)]
pub enum UiChangeMaterialModeSetting {
    XRay(bool),
    WeightedSplats(bool),
}

// ---------------------------------------------------------------------------
// Markers & Control Bindings
// ---------------------------------------------------------------------------

/// Marks a UI node that can be dragged by its handle.
#[derive(Component, Clone, Default)]
struct DraggablePanel;

/// Binds a slider widget to a typed setting change event.
#[derive(Component, Clone, Copy)]
enum SliderBinding {
    MinNodeSize,
    PointBudget,
    LightMinNodeSize,
    LightPointBudget,
    PlaneDistance0,
    PlaneDistance1,
}

/// Binds a checkbox widget to a typed boolean setting change event.
#[derive(Component, Clone, Copy)]
enum CheckboxBinding {
    XRay,
    EdlEnabled,
    WeightedSplats,
}

/// Marks a radio button associated with a specific point cloud material preset.
#[derive(Component, Clone, Copy, Default)]
struct MaterialRadio(PointCloudMaterialKind);

// ---------------------------------------------------------------------------
// UI Scene Construction
// ---------------------------------------------------------------------------

fn spawn_ui_root(ui_settings: Res<UiSettings>, mut commands: Commands) {
    commands.spawn_scene(settings_root(&ui_settings));
}

fn settings_root(ui_settings: &UiSettings) -> impl Scene {
    bsn! {
        Node {
            width: percent(100),
            height: percent(100),
            align_items: AlignItems::Start,
            justify_content: JustifyContent::Start,
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            row_gap: px(10),
        }
        TabGroup
        Children [
            @settings_panel(ui_settings)
        ]
    }
}

fn settings_panel(ui_settings: &UiSettings) -> impl Scene {
    bsn! {
        DraggablePanel
        Node {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            justify_content: JustifyContent::Start,
            padding: UiRect::all(px(8)),
            row_gap: px(8),
            width: percent(30),
            min_width: px(220),
            border_radius: BorderRadius::all(Val::Px(10.0)),
        }
        ThemeBackgroundColor(tokens::WINDOW_BG)
        @ui_drag_observer()
        @ui_hover_observer()
        Children [
            @settings_title()
            --
            @section_label("Use <space> to toggle sun movement | <M> to cycle material")
            --
            @material_radio_group(ui_settings.material)
            --
            @slider_section(
                "Min Node Size",
                30.0,
                1000.0,
                ui_settings.min_node_size,
                10.0,
                0,
                SliderBinding::MinNodeSize,
            )
            --
            @slider_section(
                "Point Budget",
                100_000.0,
                10_000_000.0,
                ui_settings.point_budget as f32,
                100.0,
                -2,
                SliderBinding::PointBudget,
            )
            --
            @slider_section(
                "Light Min Node Size",
                30.0,
                1000.0,
                ui_settings.light_min_node_size,
                10.0,
                0,
                SliderBinding::LightMinNodeSize,
            )
            --
            @slider_section(
                "Light Point Budget",
                100_000.0,
                10_000_000.0,
                ui_settings.light_point_budget as f32,
                100.0,
                -2,
                SliderBinding::LightPointBudget,
            )
            --
            @checkbox_row("X-Ray", ui_settings.xray, CheckboxBinding::XRay)
            --
            @checkbox_row("Eye Dome Lighting", ui_settings.edl_enabled, CheckboxBinding::EdlEnabled)
            --
            @checkbox_row("Weighted Splats", ui_settings.weighted_splats, CheckboxBinding::WeightedSplats)
            --
            @slider_section(
                "Plane Distance 1",
                -20.0,
                20.0,
                ui_settings.plane_distance_0,
                0.01,
                2,
                SliderBinding::PlaneDistance0,
            )
            --
            @slider_section(
                "Plane Distance 2",
                -20.0,
                20.0,
                ui_settings.plane_distance_1,
                0.01,
                2,
                SliderBinding::PlaneDistance1,
            )
            --
            @FeathersButton {
                @caption: bsn! { Text("Despawn") ThemedText },
            }
            on(|_activate: On<Activate>, mut commands: Commands| {
                commands.trigger(UiClickDespawnEvent);
            })
            --
            @FeathersButton {
                @caption: bsn! { Text("Spawn") ThemedText },
            }
            on(|_activate: On<Activate>, mut commands: Commands| {
                commands.trigger(UiClickSpawnEvent);
            })
            --
            @FeathersButton {
                @caption: bsn! { Text("Splat Orientation: Billboard") ThemedText },
            }
            on(|_activate: On<Activate>, mut commands: Commands| {
                commands.trigger(UiClickSetSplatOrientation(SplatOrientation::Billboard));
            })
            --
            @FeathersButton {
                @caption: bsn! { Text("Splat Orientation: Face Normal") ThemedText },
            }
            on(|_activate: On<Activate>, mut commands: Commands| {
                commands.trigger(UiClickSetSplatOrientation(SplatOrientation::FaceNormal));
            })
        ]
    }
}

fn material_radio_group(selected: PointCloudMaterialKind) -> impl Scene {
    bsn! {
        Node {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            row_gap: px(4),
        }
        // RadioGroup coordinates child FeathersRadio widgets and emits ValueChange<Entity> on selection.
        RadioGroup
        on(
            |change: On<ValueChange<Entity>>,
             radios: Query<&MaterialRadio>,
             mut commands: Commands| {
                if let Ok(radio) = radios.get(change.value) {
                    commands.trigger(UiSelectMaterialEvent(radio.0));
                }
            }
        )
        Children [
            @section_label("Material")
            --
            @material_radio_button("Standard", PointCloudMaterialKind::Standard, selected)
            --
            @material_radio_button("Simple", PointCloudMaterialKind::Simple, selected)
        ]
    }
}

fn material_radio_button(
    label: &str,
    kind: PointCloudMaterialKind,
    selected: PointCloudMaterialKind,
) -> impl Scene {
    let checked_scene: Box<dyn Scene> = if kind == selected {
        Box::new(bsn! { Checked })
    } else {
        Box::new(bsn! {})
    };

    bsn! {
        @FeathersRadio {
            @caption: bsn! { @caption(label) }
        }
        MaterialRadio(kind)
        @{checked_scene}
        on(prevent_drag_parent)
    }
}

fn checkbox_row(label: &str, checked: bool, binding: CheckboxBinding) -> impl Scene {
    let checked_scene: Box<dyn Scene> = if checked {
        Box::new(bsn! { Checked })
    } else {
        Box::new(bsn! {})
    };

    bsn! {
        @FeathersCheckbox {
            @caption: bsn! { @caption(label) }
        }
        binding
        @{checked_scene}
        on(
            move |change: On<ValueChange<bool>>, mut commands: Commands| {
                dispatch_checkbox_event(binding, change.value, &mut commands);
            }
        )
        on(checkbox_self_update)
        on(prevent_drag_parent)
    }
}

fn slider_section(
    title: &str,
    min: f32,
    max: f32,
    value: f32,
    step: f32,
    precision: i32,
    binding: SliderBinding,
) -> impl Scene {
    bsn! {
        Node {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
        }
        Children [
            @section_label(title)
            --
            @FeathersSlider {
                @min: min,
                @max: max,
            }
            SliderValue({value})
            SliderStep({step})
            SliderPrecision({precision})
            binding
            on(
                move |change: On<ValueChange<f32>>, mut commands: Commands| {
                    dispatch_slider_event(binding, change.value, &mut commands);
                }
            )
            on(slider_self_update)
            @ui_drag_observer()
        ]
    }
}

fn settings_title() -> impl Scene {
    bsn! {
        Node {
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
        }
        Children [
            Text("Settings")
        ]
        @drag_handle()
    }
}

fn section_label(title: &str) -> impl Scene {
    bsn! {
        Text(title)
        TextFont {
            font_size: FontSize::Px(12.0)
        }
    }
}

// ---------------------------------------------------------------------------
// Event Dispatch & State Synchronization
// ---------------------------------------------------------------------------

fn dispatch_checkbox_event(binding: CheckboxBinding, value: bool, commands: &mut Commands) {
    match binding {
        CheckboxBinding::XRay => commands.trigger(UiChangeMaterialModeSetting::XRay(value)),
        CheckboxBinding::EdlEnabled => commands.trigger(UiChangeViewSetting::EdlEnabled(value)),
        CheckboxBinding::WeightedSplats => {
            commands.trigger(UiChangeMaterialModeSetting::WeightedSplats(value));
        }
    }
}

fn dispatch_slider_event(binding: SliderBinding, value: f32, commands: &mut Commands) {
    match binding {
        SliderBinding::MinNodeSize => {
            commands.trigger(UiChangeVisibilitySetting::MinNodeSize(value));
        }
        SliderBinding::PointBudget => {
            commands.trigger(UiChangeVisibilitySetting::PointBudget(value as usize));
        }
        SliderBinding::LightMinNodeSize => {
            commands.trigger(UiChangeVisibilitySetting::LightMinNodeSize(value));
        }
        SliderBinding::LightPointBudget => {
            commands.trigger(UiChangeVisibilitySetting::LightPointBudget(value as usize));
        }
        SliderBinding::PlaneDistance0 => {
            commands.trigger(UiChangeViewSetting::PlaneDistance0(value));
        }
        SliderBinding::PlaneDistance1 => {
            commands.trigger(UiChangeViewSetting::PlaneDistance1(value));
        }
    }
}

/// Keeps radio `Checked` markers synchronized when `UiSettings.material` changes from code or keyboard.
fn sync_radio_checked_state(
    ui_settings: Res<UiSettings>,
    radios: Query<(Entity, &MaterialRadio, Has<Checked>)>,
    mut commands: Commands,
) {
    if !ui_settings.is_changed() {
        return;
    }

    for (entity, radio, is_checked) in &radios {
        let should_be_checked = radio.0 == ui_settings.material;
        if should_be_checked && !is_checked {
            commands.entity(entity).insert(Checked);
        } else if !should_be_checked && is_checked {
            commands.entity(entity).remove::<Checked>();
        }
    }
}

fn on_hovering(event: On<UiHoveringEvent>, mut ui_state: ResMut<UiState>) {
    ui_state.hovering = event.0;
}

fn on_dragging(event: On<UiDraggingEvent>, mut ui_state: ResMut<UiState>) {
    ui_state.dragging = event.0;
}

fn on_select_material(event: On<UiSelectMaterialEvent>, mut ui_settings: ResMut<UiSettings>) {
    ui_settings.material = **event;
    info!("Selected point cloud material: {:?}", ui_settings.material);
}

fn on_change_visibility_setting(
    event: On<UiChangeVisibilitySetting>,
    mut ui_settings: ResMut<UiSettings>,
) {
    match *event {
        UiChangeVisibilitySetting::MinNodeSize(v) => ui_settings.min_node_size = v,
        UiChangeVisibilitySetting::PointBudget(v) => ui_settings.point_budget = v,
        UiChangeVisibilitySetting::LightMinNodeSize(v) => ui_settings.light_min_node_size = v,
        UiChangeVisibilitySetting::LightPointBudget(v) => ui_settings.light_point_budget = v,
    }
}

fn on_change_view_setting(event: On<UiChangeViewSetting>, mut ui_settings: ResMut<UiSettings>) {
    match *event {
        UiChangeViewSetting::EdlEnabled(v) => ui_settings.edl_enabled = v,
        UiChangeViewSetting::PlaneDistance0(v) => ui_settings.plane_distance_0 = v,
        UiChangeViewSetting::PlaneDistance1(v) => ui_settings.plane_distance_1 = v,
    }
}

fn on_change_material_mode_setting(
    event: On<UiChangeMaterialModeSetting>,
    mut ui_settings: ResMut<UiSettings>,
) {
    match *event {
        UiChangeMaterialModeSetting::XRay(v) => ui_settings.xray = v,
        UiChangeMaterialModeSetting::WeightedSplats(v) => ui_settings.weighted_splats = v,
    }
}

// ---------------------------------------------------------------------------
// Pointer & Drag Helpers
// ---------------------------------------------------------------------------

fn ui_hover_observer() -> impl Scene {
    bsn! {
        on(|_: On<PointerOver>, mut commands: Commands| {
            commands.trigger(UiHoveringEvent(true));
        })
        on(|_: On<PointerOut>, mut commands: Commands| {
            commands.trigger(UiHoveringEvent(false));
        })
    }
}

fn ui_drag_observer() -> impl Scene {
    bsn! {
        on(|_: On<PointerDragStart>, mut commands: Commands| {
            commands.trigger(UiDraggingEvent(true));
        })
        on(|_: On<PointerDragEnd>, mut commands: Commands| {
            commands.trigger(UiDraggingEvent(false));
        })
    }
}

fn find_ancestor<C: Component>(
    mut entity: Entity,
    parent_query: Query<(&ChildOf, Has<C>)>,
) -> Option<Entity> {
    while let Ok((ChildOf(parent), has_marker)) = parent_query.get(entity) {
        if has_marker {
            return Some(entity);
        }
        entity = *parent;
    }
    None
}

fn drag_handle() -> impl Scene {
    bsn! {
        on(
            |trigger: On<PointerDrag>,
             mut query: Query<&mut UiTransform>,
             parent_query: Query<(&ChildOf, Has<DraggablePanel>)>| {
                if let Some(panel_entity) = find_ancestor(trigger.entity, parent_query)
                    && let Ok(mut transform) = query.get_mut(panel_entity)
                {
                    let delta = trigger.event().delta;
                    if let Val::Px(x) = &mut transform.translation.x {
                        *x += delta.x;
                    }
                    if let Val::Px(y) = &mut transform.translation.y {
                        *y += delta.y;
                    }
                }
            }
        )
    }
}

fn prevent_drag_parent(mut trigger: On<PointerDrag>) {
    trigger.propagate(false);
}
