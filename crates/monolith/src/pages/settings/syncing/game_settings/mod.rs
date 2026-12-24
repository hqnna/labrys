//! The game settings editor (`game-settings-modal/`): synced options.txt settings by category,
//! each with an editor (slider, On/Off, dropdown, language picker, key binding or text field) and,
//! in the synced editor, a link button that turns syncing on or off for that setting. With an
//! instance id it edits that instance's own options instead (`isLocalEditor`).
//!
//! Edits are saved like `use-editor.ts`: applied right away, then sent one request at a time with
//! the revisions last read; typed and dragged values wait 500ms first.

mod keybinds;
mod labels;

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, canvas, div, prelude::FluentBuilder as _, px,
};
use theseus::instance::{
    EditableGameSetting, GameOptionCanonicalValue as Value, GameOptionKind, GameOptionValidationIssue,
    GameOptionValueState, GameSettingChange, GameSettingsEditorState, UpdateGameSettingsRequest,
};

use crate::router::{InstanceTab, ProjectTab, Route};
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, ComboOption, Combobox, ComboboxEvent,
    Dropdown, InputEvent, InputFrame, ModalTab, SegmentedControl, Slider, SliderEvent, TabbedModal, TextInput,
    Toast, ToastKind, TooltipExt as _, icon_sized, open_modal,
};

pub type OnSaved = Box<dyn Fn(&mut App)>;

/// Opens the synced editor (`instance_id: None`) or an instance's own settings.
pub fn open(instance_id: Option<String>, on_saved: Option<OnSaved>, cx: &mut App) {
    let modal = cx.new(|cx| GameSettingsModal::new(instance_id, on_saved, cx));
    open_modal(modal, cx);
}

/// One change to a setting (`GameSettingEdit`).
#[derive(Clone)]
struct Edit {
    option_id: String,
    sync_enabled: Option<bool>,
    value: Option<Value>,
}

/// `applyGameSettingEdits`.
fn apply_edits(state: &GameSettingsEditorState, edits: &[Edit]) -> GameSettingsEditorState {
    let mut state = state.clone();
    if edits.is_empty() {
        return state;
    }
    let mut merged: HashMap<&str, (Option<bool>, Option<Option<Value>>)> = HashMap::new();
    for edit in edits {
        let entry = merged.entry(edit.option_id.as_str()).or_default();
        if edit.sync_enabled.is_some() {
            entry.0 = edit.sync_enabled;
        }
        if edit.sync_enabled.is_none() || edit.value.is_some() {
            entry.1 = Some(edit.value.clone());
        }
    }
    for setting in &mut state.settings {
        let Some((sync, value)) = merged.get(setting.option_id.as_str()) else { continue };
        if let Some(sync) = sync {
            setting.sync_enabled = *sync;
        }
        if let Some(value) = value {
            setting.value_state = if value.is_some() { GameOptionValueState::Canonical } else { GameOptionValueState::Unset };
            setting.canonical_value = value.clone();
        }
        setting.validation_error = None;
    }
    state
}

/// `gameSettingNumberScale`: percent settings are edited as 0–100 (sensitivity as 0–200).
fn number_scale(setting: &EditableGameSetting) -> f64 {
    if setting.editor.unit.as_deref() != Some("percent") {
        return 1.;
    }
    if setting.option_id == "sensitivity" { 200. } else { 100. }
}

fn round8(value: f64) -> f64 {
    (value * 1e8).round() / 1e8
}

fn is_percent(setting: &EditableGameSetting) -> bool {
    setting.editor.unit.as_deref() == Some("percent")
}

/// `canonicalValueText`.
fn value_text(setting: &EditableGameSetting) -> String {
    let Some(value) = &setting.canonical_value else { return String::new() };
    match value {
        Value::Bool(b) => b.to_string(),
        Value::Integer(i) if is_percent(setting) => round8(*i as f64 * number_scale(setting)).to_string(),
        Value::Integer(i) => i.to_string(),
        Value::Decimal(d) if is_percent(setting) => {
            d.parse::<f64>().map(|v| round8(v * number_scale(setting)).to_string()).unwrap_or_else(|_| d.clone())
        }
        Value::Decimal(d) => d.clone(),
        Value::StringList(list) => list.join(", "),
        Value::Enum(s) | Value::Text(s) | Value::KeyBinding(s) | Value::ExternalRaw(s) => s.clone(),
    }
}

/// `isKeybindSetting`.
fn is_keybind(setting: &EditableGameSetting) -> bool {
    setting.editor.type_ == "key_binding"
        || (setting.editor.type_ == "external_raw" && setting.raw_key.as_deref().is_some_and(|k| k.starts_with("key_")))
}

fn is_number(setting: &EditableGameSetting) -> bool {
    matches!(setting.editor.type_.as_str(), "integer" | "decimal")
}

fn is_slider(setting: &EditableGameSetting) -> bool {
    is_number(setting) && setting.editor.min.is_some() && setting.editor.max.is_some()
}

/// `canonicalValueFromInput` for text (fields, sliders, choices).
fn value_from_text(setting: &EditableGameSetting, text: &str) -> Option<Value> {
    if text.is_empty() {
        return None;
    }
    Some(match setting.editor.type_.as_str() {
        "bool" => Value::Bool(!text.is_empty()),
        "integer" => {
            let parsed = text.trim().parse::<f64>().ok()?;
            if parsed.fract() != 0. || parsed.abs() > 9_007_199_254_740_991. {
                return None;
            }
            Value::Integer(parsed as i64)
        }
        "decimal" => {
            let parsed = text.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
            Value::Decimal(if is_percent(setting) { round8(parsed / number_scale(setting)).to_string() } else { text.to_string() })
        }
        "enum" => Value::Enum(text.to_string()),
        "string_list" => Value::StringList(text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()),
        "key_binding" => Value::KeyBinding(text.to_string()),
        "external_raw" => Value::ExternalRaw(text.to_string()),
        _ => Value::Text(text.to_string()),
    })
}

/// `settingCanBeEnabled`.
fn can_be_enabled(setting: &EditableGameSetting) -> bool {
    !setting.controlled
        && setting.validation_error.is_none()
        && !matches!(
            setting.value_state,
            GameOptionValueState::Mixed | GameOptionValueState::Unset | GameOptionValueState::Invalid
        )
        && (setting.compatibility.total_participating == 0 || setting.compatibility.will_receive > 0)
}

fn validation_message(issue: Option<GameOptionValidationIssue>) -> Option<String> {
    Some(match issue? {
        GameOptionValidationIssue::MissingValue => labels::validation_missing_value(),
        GameOptionValidationIssue::NoCompatibleInstances => labels::validation_no_compatible_instances(),
        GameOptionValidationIssue::InvalidValue => labels::validation_invalid_value(),
        GameOptionValidationIssue::ChangedSinceOpened => labels::validation_changed_since_opened(),
    })
}

fn category_icon(id: &str) -> &'static str {
    match id {
        "skin_customization" => "shirt",
        "video" | "video_settings" => "monitor",
        "language" => "languages",
        "music_and_sound" => "tags/categories/audio",
        "controls" => "tags/categories/gamepad-2",
        "chat" | "chat_settings" => "message",
        "accessibility" => "eye",
        "custom" | "custom_settings" => "wrench",
        _ => "settings",
    }
}

/// A mod's setting label from its language files (`GameSettingLocaleLabel`).
#[derive(Clone)]
struct LocaleLabel {
    label: String,
    choices: BTreeMap<String, String>,
    source: Option<LabelSource>,
}

#[derive(Clone)]
struct LabelSource {
    instance_id: String,
    file_name: String,
    project: Option<(String, String, Option<String>)>,
}

/// `Intl.ListFormat` (conjunction) over quoted names.
fn list_format(names: &[String]) -> String {
    let quoted: Vec<String> = names.iter().map(|n| format!("‘{n}’")).collect();
    crate::i18n::format_list(&quoted)
}

struct InFlight {
    id: u64,
    edits: Vec<Edit>,
}

pub struct GameSettingsModal {
    instance_id: Option<String>,
    on_saved: Option<OnSaved>,
    /// The editor state last read from the backend.
    server: Option<GameSettingsEditorState>,
    loading: bool,
    load_error: bool,
    load_generation: u64,
    in_flight: Vec<InFlight>,
    next_edit: u64,
    saving: bool,
    saved_since_idle: bool,
    /// Typed or dragged values waiting for the 500ms debounce (`None` = not a valid value).
    pending: BTreeMap<String, Option<Value>>,
    debounce: Option<Task<()>>,
    active_category: String,
    search: Entity<TextInput>,
    labels: BTreeMap<String, LocaleLabel>,
    label_request: Option<(Vec<String>, u64)>,
    labels_refreshed: bool,
    locale_events: u64,
    inputs: HashMap<String, Entity<TextInput>>,
    /// Each slider and the value last pushed into it.
    sliders: HashMap<String, (Entity<Slider>, i64)>,
    language: Option<(Entity<Combobox>, String)>,
    recording: Option<String>,
    recording_subscription: Option<Subscription>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl GameSettingsModal {
    fn new(instance_id: Option<String>, on_saved: Option<OnSaved>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("app-settings-synced-options-game-settings-search"), cx));
        let store = crate::shell::store(cx);
        let locale_events = store.read(cx).game_option_locales_seen;
        let subscriptions = vec![
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.observe(&store, |this: &mut Self, store, cx| {
                let seen = store.read(cx).game_option_locales_seen;
                if seen != this.locale_events {
                    this.locale_events = seen;
                    this.label_request = None;
                    this.request_labels(cx);
                }
            }),
            cx.on_release(|this: &mut Self, cx| this.flush_on_close(cx)),
        ];
        let mut this = Self {
            instance_id,
            on_saved,
            server: None,
            loading: true,
            load_error: false,
            load_generation: 0,
            in_flight: Vec::new(),
            next_edit: 0,
            saving: false,
            saved_since_idle: false,
            pending: BTreeMap::new(),
            debounce: None,
            active_category: String::new(),
            search,
            labels: BTreeMap::new(),
            label_request: None,
            labels_refreshed: false,
            locale_events,
            inputs: HashMap::new(),
            sliders: HashMap::new(),
            language: None,
            recording: None,
            recording_subscription: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.load(cx);
        this
    }

    fn is_local(&self) -> bool {
        self.instance_id.is_some()
    }

    /// `load`: reads the editor state, keeping what's shown while it reloads.
    fn load(&mut self, cx: &mut Context<Self>) {
        self.load_generation += 1;
        let generation = self.load_generation;
        if self.server.is_none() {
            self.loading = true;
            self.load_error = false;
        }
        cx.notify();
        let instance_id = self.instance_id.clone();
        let task = crate::backend::run(async move {
            match instance_id {
                Some(id) => theseus::instance::get_local_game_options_config(&id).await,
                None => theseus::instance::get_synced_game_options_config().await,
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if generation != this.load_generation {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(state) => {
                        this.server = Some(state);
                        this.load_error = false;
                        this.request_labels(cx);
                    }
                    Err(error) => {
                        if this.server.is_none() {
                            this.load_error = true;
                        }
                        crate::ui::notify_error(cx, &error);
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// `savedState`: the backend state with the edits still being saved.
    fn saved_state(&self) -> Option<GameSettingsEditorState> {
        let server = self.server.as_ref()?;
        let edits: Vec<Edit> = self.in_flight.iter().flat_map(|e| e.edits.iter().cloned()).collect();
        Some(apply_edits(server, &edits))
    }

    /// `state`: `savedState` with the values waiting for the debounce.
    fn state(&self) -> Option<GameSettingsEditorState> {
        let saved = self.saved_state()?;
        let edits: Vec<Edit> = self
            .pending
            .iter()
            .map(|(id, value)| Edit { option_id: id.clone(), sync_enabled: None, value: value.clone() })
            .collect();
        Some(apply_edits(&saved, &edits))
    }

    /// `useGameSettingLabels`: labels for settings added by mods, read from their language files.
    fn request_labels(&mut self, cx: &mut Context<Self>) {
        let Some(server) = &self.server else { return };
        let mut ids: Vec<String> =
            server.settings.iter().filter(|s| matches!(s.kind, GameOptionKind::External)).map(|s| s.option_id.clone()).collect();
        ids.sort();
        if ids.is_empty() || self.label_request.as_ref().is_some_and(|(requested, _)| *requested == ids) {
            return;
        }
        let generation = self.label_request.as_ref().map_or(0, |(_, g)| g + 1);
        self.label_request = Some((ids.clone(), generation));
        let refresh = !self.labels_refreshed;
        self.labels_refreshed = true;
        let instance_id = self.instance_id.clone();
        let task = crate::backend::run(async move {
            let result =
                theseus::instance::get_game_setting_locale_labels(instance_id.as_deref(), "en-US", ids, refresh).await?;
            Ok(result
                .settings
                .into_iter()
                .map(|(id, label)| {
                    let source = label.source.map(|s| LabelSource {
                        instance_id: s.instance_id,
                        file_name: s.file_name,
                        project: s.project.map(|p| (p.id, p.title, p.icon_url)),
                    });
                    (id, LocaleLabel { label: label.label, choices: label.choices, source })
                })
                .collect::<BTreeMap<_, _>>())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.label_request.as_ref().is_some_and(|(_, g)| *g == generation) {
                    match result {
                        Ok(labels) => this.labels = labels,
                        Err(error) => tracing::debug!("Could not load game setting labels: {error:#}"),
                    }
                    cx.notify();
                }
            })
        })
        .detach();
    }

    fn label(&self, setting: &EditableGameSetting) -> String {
        if matches!(setting.kind, GameOptionKind::External) {
            if let Some(label) = self.labels.get(&setting.option_id) {
                return label.label.clone();
            }
            return setting.raw_key.clone().unwrap_or_else(|| setting.option_id.clone());
        }
        labels::known_setting(&setting.option_id).map_or_else(|| setting.option_id.clone(), |(label, _)| label)
    }

    fn description(setting: &EditableGameSetting) -> String {
        if matches!(setting.kind, GameOptionKind::External) {
            return String::new();
        }
        labels::known_setting(&setting.option_id).and_then(|(_, d)| d).unwrap_or_default()
    }

    fn choice_label(&self, setting: &EditableGameSetting, value: &str) -> String {
        if matches!(setting.kind, GameOptionKind::External) {
            return self
                .labels
                .get(&setting.option_id)
                .and_then(|l| l.choices.get(value).cloned())
                .unwrap_or_else(|| value.to_string());
        }
        labels::choice_label(&format!("{}:{value}", setting.option_id)).unwrap_or_else(|| value.to_string())
    }

    /// `persist`: shows the edits now and queues them for saving.
    fn persist(&mut self, edits: Vec<Edit>, cx: &mut Context<Self>) {
        if edits.is_empty() {
            return;
        }
        self.next_edit += 1;
        self.in_flight.push(InFlight { id: self.next_edit, edits });
        self.run_queue(cx);
        cx.notify();
    }

    fn request(&self, edits: &[Edit]) -> Option<UpdateGameSettingsRequest> {
        let server = self.server.as_ref()?;
        let revisions: HashMap<&str, u64> = server.settings.iter().map(|s| (s.option_id.as_str(), s.option_revision)).collect();
        Some(UpdateGameSettingsRequest {
            expected_summary_revision: server.summary_revision.clone(),
            expected_canonical_revision: server.canonical_revision,
            expected_catalog_revision: server.catalog_revision,
            changes: edits
                .iter()
                .filter_map(|edit| {
                    revisions.get(edit.option_id.as_str()).map(|revision| GameSettingChange {
                        option_id: edit.option_id.clone(),
                        base_option_revision: *revision,
                        sync_enabled: edit.sync_enabled,
                        canonical_value: edit.value.clone().map(Some),
                    })
                })
                .collect(),
        })
    }

    /// The save mutation (`scope: game-settings`): one request at a time, in order.
    fn run_queue(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(first) = self.in_flight.first() else { return };
        let id = first.id;
        let Some(request) = self.request(&first.edits) else {
            self.in_flight.remove(0);
            return;
        };
        self.saving = true;
        let instance_id = self.instance_id.clone();
        let task = crate::backend::run(async move {
            let result = match &instance_id {
                Some(id) => theseus::instance::save_local_game_option_changes(id, request).await?,
                None => theseus::instance::save_synced_game_option_changes(request).await?,
            };
            let refreshed = match result.state {
                Some(state) => state,
                None => match &instance_id {
                    Some(id) => theseus::instance::get_local_game_options_config(id).await?,
                    None => theseus::instance::get_synced_game_options_config().await?,
                },
            };
            Ok((result.conflicts, refreshed))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.saving = false;
                this.in_flight.retain(|e| e.id != id);
                match result {
                    Ok((conflicts, refreshed)) => {
                        this.server = Some(refreshed);
                        this.saved_since_idle = true;
                        if !conflicts.is_empty() {
                            crate::ui::notify(
                                cx,
                                Toast::new(ToastKind::Warning, fl!("app-settings-synced-options-game-settings-conflict-title"))
                                    .text(fl!("app-settings-synced-options-game-settings-conflict-text")),
                            );
                        }
                    }
                    Err(error) => crate::ui::notify_error(cx, &error),
                }
                if this.in_flight.is_empty() {
                    this.load(cx);
                    if std::mem::take(&mut this.saved_since_idle)
                        && let Some(on_saved) = &this.on_saved
                    {
                        on_saved(cx);
                    }
                } else {
                    this.run_queue(cx);
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// `valueEdits`: drops invalid values and ones that wouldn't change anything.
    fn value_edits(&self, values: Vec<(String, Option<Value>)>) -> Vec<Edit> {
        let Some(saved) = self.saved_state() else { return Vec::new() };
        values
            .into_iter()
            .filter_map(|(id, value)| {
                let value = value?;
                let setting = saved.settings.iter().find(|s| s.option_id == id)?;
                let unchanged = setting.value_state == GameOptionValueState::Canonical
                    && setting.canonical_value.as_ref() == Some(&value);
                (!unchanged).then_some(Edit { option_id: id, sync_enabled: None, value: Some(value) })
            })
            .collect()
    }

    /// `flushPendingValues`: saves the waiting values; invalid ones stay shown as unset.
    fn flush_pending(&mut self, cx: &mut Context<Self>) {
        self.debounce = None;
        if self.pending.is_empty() {
            return;
        }
        let entries: Vec<(String, Option<Value>)> = std::mem::take(&mut self.pending).into_iter().collect();
        self.pending = entries.iter().filter(|(_, v)| v.is_none()).cloned().collect();
        let edits = self.value_edits(entries);
        self.persist(edits, cx);
    }

    /// Saves waiting values when the modal goes away, without updating it.
    fn flush_on_close(&mut self, cx: &mut App) {
        let entries: Vec<(String, Option<Value>)> = std::mem::take(&mut self.pending).into_iter().collect();
        let edits = self.value_edits(entries);
        if edits.is_empty() || !self.in_flight.is_empty() {
            return;
        }
        let Some(request) = self.request(&edits) else { return };
        let instance_id = self.instance_id.clone();
        let task = crate::backend::run(async move {
            match instance_id {
                Some(id) => theseus::instance::save_local_game_option_changes(&id, request).await.map(|_| ()),
                None => theseus::instance::save_synced_game_option_changes(request).await.map(|_| ()),
            }
        });
        cx.background_spawn(async move {
            if let Err(error) = task.await {
                tracing::error!("Could not save game settings: {error:#}");
            }
        })
        .detach();
    }

    /// `setSyncEnabled`.
    fn set_sync(&mut self, ids: &[String], enabled: bool, cx: &mut Context<Self>) {
        self.flush_pending(cx);
        let Some(saved) = self.saved_state() else { return };
        let edits = saved
            .settings
            .iter()
            .filter(|s| ids.contains(&s.option_id) && s.sync_enabled != enabled)
            .map(|s| Edit { option_id: s.option_id.clone(), sync_enabled: Some(enabled), value: None })
            .collect();
        self.persist(edits, cx);
    }

    /// `setCanonicalValue`: saves a chosen value right away.
    fn set_value(&mut self, id: &str, value: Option<Value>, cx: &mut Context<Self>) {
        self.pending.remove(id);
        self.flush_pending(cx);
        let edits = self.value_edits(vec![(id.to_string(), value)]);
        self.persist(edits, cx);
    }

    /// `queueCanonicalValue`: shows a typed or dragged value and saves it after 500ms.
    fn queue_value(&mut self, id: &str, value: Option<Value>, cx: &mut Context<Self>) {
        self.pending.insert(id.to_string(), value);
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let _ = this.update(cx, |this, cx| this.flush_pending(cx));
        }));
        cx.notify();
    }

    fn categories(&self, state: &GameSettingsEditorState) -> Vec<(String, bool)> {
        let mut visible: Vec<(String, bool)> = state
            .categories
            .iter()
            .filter(|c| c.is_custom || state.settings.iter().any(|s| s.category_id == c.id))
            .map(|c| (c.id.clone(), c.is_custom))
            .collect();
        if !visible.iter().any(|(id, custom)| *custom || id == "custom_settings") {
            visible.push(("custom_settings".into(), true));
        }
        visible
    }

    /// `openSource`: closes the settings modals and opens the mod (or its instance).
    fn open_source(&mut self, source: &LabelSource, cx: &mut Context<Self>) {
        self.flush_pending(cx);
        let route = match &source.project {
            Some((id, ..)) => Route::Project { id: id.clone().into(), tab: ProjectTab::Description, instance: None },
            None => Route::Instance { id: source.instance_id.clone(), tab: InstanceTab::Content },
        };
        crate::ui::overlay(cx).update(cx, |layer, cx| {
            layer.modals.clear();
            cx.notify();
        });
        crate::shell::navigate(route, cx);
    }

    fn start_recording(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.recording = Some(id);
        window.focus(&self.focus, cx);
        let weak = cx.weak_entity();
        self.recording_subscription = Some(cx.intercept_keystrokes(move |event, _, cx| {
            let keystroke = event.keystroke.clone();
            let _ = weak.update(cx, |this, cx| {
                if this.recording.is_none() {
                    return;
                }
                cx.stop_propagation();
                if keystroke.key == "escape" {
                    this.assign("key.keyboard.unknown".into(), cx);
                } else if let Some(token) = keybinds::token_from_keystroke(&keystroke) {
                    this.assign(token, cx);
                }
            });
        }));
        cx.notify();
    }

    fn stop_recording(&mut self, cx: &mut Context<Self>) {
        self.recording = None;
        self.recording_subscription = None;
        cx.notify();
    }

    fn assign(&mut self, token: String, cx: &mut Context<Self>) {
        let Some(id) = self.recording.clone() else { return };
        self.stop_recording(cx);
        let Some(state) = self.saved_state() else { return };
        if let Some(setting) = state.settings.iter().find(|s| s.option_id == id) {
            let value = value_from_text(setting, &token);
            self.set_value(&id, value, cx);
        }
    }

    fn text_input(&mut self, setting: &EditableGameSetting, placeholder: Option<&str>, window: &Window, cx: &mut Context<Self>) -> Entity<TextInput> {
        let id = setting.option_id.clone();
        let text = value_text(setting);
        if let Some(input) = self.inputs.get(&id).cloned() {
            input.update(cx, |input, cx| {
                input.set_placeholder(placeholder.unwrap_or("").to_string());
                if !input.is_focused(window) && input.text() != text {
                    input.set_text(text, cx);
                }
            });
            return input;
        }
        let number = is_number(setting);
        let input = cx.new(|cx| {
            let mut input = TextInput::new(placeholder.unwrap_or("").to_string(), cx);
            if number {
                input = input.with_filter(|c| c.is_ascii_digit() || c == '-' || c == '.');
            }
            input.set_text(text, cx);
            input
        });
        let option_id = id.clone();
        cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Changed) {
                return;
            }
            let Some(state) = this.state() else { return };
            let Some(setting) = state.settings.iter().find(|s| s.option_id == option_id) else { return };
            let text = input.read(cx).text().to_string();
            if text == value_text(setting) {
                return;
            }
            let value = value_from_text(setting, &text);
            this.queue_value(&option_id, value, cx);
        })
        .detach();
        self.inputs.insert(id, input.clone());
        input
    }

    fn slider(&mut self, setting: &EditableGameSetting, value: f64, cx: &mut Context<Self>) -> Entity<Slider> {
        let scale = number_scale(setting);
        let min = (setting.editor.min.unwrap_or(0.) * scale).round() as i64;
        let max = (setting.editor.max.unwrap_or(100.) * scale).round() as i64;
        let step = (setting.editor.step.unwrap_or(1.) * scale).round().max(1.) as i64;
        let current = value.round() as i64;
        if let Some((slider, shown)) = self.sliders.get_mut(&setting.option_id) {
            if *shown != current {
                *shown = current;
                slider.update(cx, |slider, cx| slider.set_value(current, cx));
            }
            return slider.clone();
        }
        let snaps = if setting.category_id == "music_and_sound" { vec![0, 50, 100] } else { Vec::new() };
        let percent = is_percent(setting);
        let slider = cx.new(|cx| {
            let slider = Slider::new(min, max, step, current, cx).snap_points(snaps, 5);
            if percent { slider.unit("%") } else { slider }
        });
        let option_id = setting.option_id.clone();
        cx.subscribe(&slider, move |this, _, SliderEvent::Changed(v), cx| {
            let Some(state) = this.state() else { return };
            let Some(setting) = state.settings.iter().find(|s| s.option_id == option_id) else { return };
            let value = value_from_text(setting, &v.to_string());
            this.queue_value(&option_id, value, cx);
        })
        .detach();
        self.sliders.insert(setting.option_id.clone(), (slider.clone(), current));
        slider
    }

    fn language(&mut self, setting: &EditableGameSetting, placeholder: Option<&str>, cx: &mut Context<Self>) -> Entity<Combobox> {
        let current = value_text(setting);
        if let Some((combobox, shown)) = self.language.as_mut() {
            if *shown != current {
                *shown = current.clone();
                combobox.update(cx, |combobox, cx| combobox.set_selected((!current.is_empty()).then(|| current.into()), cx));
            }
            return combobox.clone();
        }
        // `minecraftLanguageOptions`, sorted by name, with an unknown current value first.
        let mut options: Vec<ComboOption> = labels::LANGUAGES.iter().map(|(code, name)| ComboOption::new(*code, *name)).collect();
        options.sort_by_key(|o| o.label.to_lowercase());
        if !current.is_empty() && !options.iter().any(|o| o.value.as_ref() == current) {
            options.insert(0, ComboOption::new(current.clone(), current.clone()));
        }
        let placeholder = placeholder.unwrap_or("").to_string();
        let selected: Option<SharedString> = (!current.is_empty()).then(|| current.clone().into());
        let combobox = cx.new(|cx| {
            let mut combobox = Combobox::new(placeholder, "", cx);
            combobox.set_options(options, cx);
            combobox.set_selected(selected, cx);
            combobox
        });
        let option_id = setting.option_id.clone();
        cx.subscribe(&combobox, move |this, _, event: &ComboboxEvent, cx| {
            if let ComboboxEvent::Selected(value) = event {
                let Some(state) = this.state() else { return };
                let Some(setting) = state.settings.iter().find(|s| s.option_id == option_id) else { return };
                let value = value_from_text(setting, value);
                this.set_value(&option_id, value, cx);
            }
        })
        .detach();
        self.language = Some((combobox.clone(), current));
        combobox
    }

    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        index: usize,
        setting: &EditableGameSetting,
        conflicts: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme().clone();
        let show_sync = !self.is_local();
        let label = self.label(setting);
        let description = Self::description(setting);
        let source = (matches!(setting.kind, GameOptionKind::External))
            .then(|| self.labels.get(&setting.option_id).and_then(|l| l.source.clone()))
            .flatten();
        let text = value_text(setting);
        let slider = is_slider(setting);
        let editor_disabled = setting.controlled || (show_sync && !setting.sync_enabled);
        let sync_disabled = setting.controlled || (!setting.sync_enabled && !can_be_enabled(setting));
        let placeholder: Option<String> = match setting.value_state {
            GameOptionValueState::Mixed => Some(fl!("app-settings-synced-options-game-settings-value-mixed")),
            GameOptionValueState::Unset => Some(fl!("app-settings-synced-options-game-settings-value-unset")),
            _ if setting.editor.type_ == "external_raw" => Some(labels::custom_value_placeholder()),
            _ => None,
        };
        let validation = validation_message(setting.validation_error);
        let sync_reason = validation.clone().or(match () {
            _ if setting.value_state == GameOptionValueState::Invalid => Some(labels::validation_invalid_value()),
            _ if matches!(setting.value_state, GameOptionValueState::Mixed | GameOptionValueState::Unset) => {
                Some(labels::validation_missing_value())
            }
            _ if setting.controlled => Some(labels::bucket_launcher_controlled()),
            _ if setting.compatibility.total_participating > 0 && setting.compatibility.will_receive == 0 => {
                Some(labels::compatibility_none())
            }
            _ => None,
        });
        let id = setting.option_id.clone();
        let disabled_overlay = |el: AnyElement, disabled: bool| -> AnyElement {
            if !disabled {
                return el;
            }
            div()
                .relative()
                .w_full()
                .opacity(0.5)
                .child(el)
                .child(div().id("disabled-editor").absolute().inset_0().occlude().cursor_not_allowed())
                .into_any_element()
        };

        let editor: AnyElement = if slider {
            match text.parse::<f64>().ok().filter(|_| !text.is_empty()) {
                Some(value) => {
                    let slider = self.slider(setting, value, cx);
                    disabled_overlay(div().w_full().child(slider).into_any_element(), editor_disabled)
                }
                None => {
                    let input = self.text_input(setting, placeholder.as_deref(), window, cx);
                    div().w_full().child(InputFrame::new(&input).clearable(false).disabled(editor_disabled)).into_any_element()
                }
            }
        } else if setting.editor.type_ == "bool" {
            let selected = match setting.canonical_value {
                Some(Value::Bool(true)) => Some(0),
                Some(Value::Bool(false)) => Some(1),
                _ => None,
            };
            let option_id = id.clone();
            let weak = cx.weak_entity();
            let control = SegmentedControl::new(("game-setting-bool", index), vec![fl!("app-settings-synced-options-game-settings-value-on").into(), fl!("app-settings-synced-options-game-settings-value-off").into()], selected)
                .neutral_items(vec![1])
                .disabled(editor_disabled)
                .on_select(move |i, _, cx| {
                    let option_id = option_id.clone();
                    let _ = weak.update(cx, |this, cx| this.set_value(&option_id, Some(Value::Bool(i == 0)), cx));
                });
            match placeholder.filter(|_| selected.is_none()) {
                Some(tip) => div().id(("game-setting-bool-tip", index)).tooltip_text(tip).child(control).into_any_element(),
                None => control.into_any_element(),
            }
        } else if setting.option_id == "language" {
            let combobox = self.language(setting, placeholder.as_deref(), cx);
            disabled_overlay(div().w_full().min_w_0().child(combobox).into_any_element(), editor_disabled)
        } else if setting.editor.type_ == "enum" {
            let choices: Vec<String> = setting.editor.choices.iter().map(|c| c.value.clone()).collect();
            let labels: Vec<SharedString> = choices.iter().map(|c| self.choice_label(setting, c).into()).collect();
            let selected = choices.iter().position(|c| *c == text);
            let option_id = id.clone();
            let weak = cx.weak_entity();
            let dropdown = Dropdown::new(SharedString::from(format!("game-setting-enum-{id}")), labels, selected)
                .placeholder(placeholder.clone().unwrap_or_else(|| fl!("monolith-ui-dropdown-select-an-option")))
                .width(px(192.))
                .on_select(move |i, _, cx| {
                    let (option_id, choice) = (option_id.clone(), choices[i].clone());
                    let _ = weak.update(cx, |this, cx| this.set_value(&option_id, Some(Value::Enum(choice)), cx));
                });
            disabled_overlay(dropdown.into_any_element(), editor_disabled)
        } else if is_keybind(setting) {
            let recording = self.recording.as_deref() == Some(id.as_str());
            let binding = if setting.value_state == GameOptionValueState::Mixed {
                fl!("app-settings-synced-options-game-settings-value-mixed").to_string()
            } else if text.is_empty() {
                fl!("app-settings-game-options-keybind-choose").to_string()
            } else {
                keybinds::format_keybind(&text)
            };
            let conflict = (!conflicts.is_empty()).then(|| fl!("app-settings-game-options-keybind-conflict-description", settings = list_format(conflicts)));
            let kind = if recording {
                ButtonKind::Outlined(Some(ButtonColor::Brand))
            } else if conflict.is_some() {
                ButtonKind::Outlined(Some(ButtonColor::Orange))
            } else {
                ButtonKind::Base
            };
            let option_id = id.clone();
            let mut button = Button::new(("game-setting-key", index))
                .label(if recording { fl!("app-settings-game-options-keybind-listen").to_string() } else { binding })
                .kind(kind)
                .full_width()
                .disabled(editor_disabled)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.recording.is_none() {
                        this.start_recording(option_id.clone(), window, cx);
                    }
                }));
            if conflict.is_some() && !recording {
                button = button.icon("triangle-alert");
            }
            let wrap = div().id(("game-setting-key-wrap", index)).flex().w_full().min_w_0().child(button);
            match conflict.filter(|_| !recording) {
                Some(tip) => wrap.tooltip_text(tip).into_any_element(),
                None => wrap.into_any_element(),
            }
        } else {
            let input = self.text_input(setting, placeholder.as_deref(), window, cx);
            div().w_full().child(InputFrame::new(&input).clearable(false).disabled(editor_disabled)).into_any_element()
        };

        let label_el = div()
            .min_w_0()
            .pr(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id(("game-setting-label", index))
                            .min_w_0()
                            .truncate()
                            .text_size(px(18.))
                            .line_height(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .tooltip_text(label.clone())
                            .child(label.clone()),
                    )
                    .when_some(validation, |el, message| {
                        el.child(
                            div()
                                .id(("game-setting-invalid", index))
                                .flex()
                                .flex_none()
                                .tooltip_text(message)
                                .child(icon_sized("unknown", px(16.), t.orange)),
                        )
                    }),
            )
            .map(|el| match source.clone() {
                Some(source) => {
                    let name = source.project.as_ref().map(|(_, title, _)| title.clone()).unwrap_or_else(|| source.file_name.clone());
                    let icon = source.project.as_ref().map(|(_, _, icon)| icon.clone());
                    el.child(
                        div()
                            .id(("game-setting-source", index))
                            .mt(px(8.))
                            .flex()
                            .max_w_full()
                            .items_center()
                            .gap(px(6.))
                            .text_color(t.base)
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .on_click(cx.listener(move |this, _, _, cx| this.open_source(&source, cx)))
                            .when_some(icon, |el, icon| el.child(Avatar::new(AvatarSource::from_icon(icon.as_deref()), px(20.))))
                            .child(div().truncate().child(name)),
                    )
                }
                None if !description.is_empty() => {
                    el.child(div().mt(px(2.)).line_height(px(18.)).text_color(t.base).child(description))
                }
                None => el,
            });

        let sync_button = show_sync.then(|| {
            let synced = setting.sync_enabled;
            let tooltip = if sync_disabled && sync_reason.is_some() {
                sync_reason.unwrap_or_default().to_string()
            } else if synced {
                fl!("app-settings-synced-options-game-settings-synced-across-instances").into()
            } else {
                fl!("app-settings-synced-options-game-settings-not-being-synced").into()
            };
            let option_id = id.clone();
            div()
                .id(("game-setting-sync-wrap", index))
                .flex()
                .flex_none()
                .w(px(36.))
                .justify_center()
                .tooltip_text(tooltip)
                .child(
                    div().rounded_full().when(synced, |el| el.bg(t.blue_highlight)).child(
                        Button::new(("game-setting-sync", index))
                            .icon(if synced { "link" } else { "unlink" })
                            .circular(true)
                            .kind(if synced { ButtonKind::Outlined(Some(ButtonColor::Blue)) } else { ButtonKind::Base })
                            .disabled(sync_disabled)
                            .on_click(cx.listener(move |this, _, _, cx| this.set_sync(std::slice::from_ref(&option_id), !synced, cx))),
                    ),
                )
        });

        let grow = |mut el: gpui::Div, factor: f32| {
            el.style().flex_grow = Some(factor);
            el.style().flex_shrink = Some(1.);
            el.flex_basis(px(0.))
        };
        let (label_col, editor_col) = if slider {
            (grow(div(), 0.65).min_w(px(160.)), grow(div(), 1.35).min_w_0())
        } else {
            (div().flex_1().min_w_0(), div().flex_none().w(px(192.)))
        };
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(px(54.))
            .min_w_0()
            .child(label_col.child(label_el))
            .child(editor_col.flex().min_w_0().items_center().justify_end().child(editor))
            .children(sync_button)
            .into_any_element()
    }
}

impl Render for GameSettingsModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let state = self.state();
        let categories = state.as_ref().map(|s| self.categories(s)).unwrap_or_default();
        if !categories.iter().any(|(id, _)| *id == self.active_category) {
            self.active_category = categories.first().map_or_else(|| "custom_settings".into(), |(id, _)| id.clone());
        }
        let selected = categories.iter().position(|(id, _)| *id == self.active_category).unwrap_or(0);
        let query = self.search.read(cx).text().trim().to_lowercase();
        let searching = !query.is_empty();

        let settings: Vec<EditableGameSetting> = state
            .as_ref()
            .map(|state| {
                state
                    .settings
                    .iter()
                    .filter(|s| {
                        if !searching {
                            return s.category_id == self.active_category;
                        }
                        let secondary = if matches!(s.kind, GameOptionKind::External) {
                            self.labels
                                .get(&s.option_id)
                                .and_then(|l| l.source.as_ref())
                                .map(|src| src.project.as_ref().map(|(_, title, _)| title.clone()).unwrap_or_else(|| src.file_name.clone()))
                                .unwrap_or_default()
                        } else {
                            Self::description(s).to_string()
                        };
                        let haystack = [self.label(s), secondary, s.option_id.clone(), s.raw_key.clone().unwrap_or_default()]
                            .into_iter()
                            .filter(|p| !p.is_empty())
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_lowercase();
                        haystack.contains(&query)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        // `keybindConflicts`: other keybinds bound to the same key, by label.
        let mut conflicts: HashMap<String, Vec<String>> = HashMap::new();
        if let Some(state) = &state {
            let mut bindings: BTreeMap<String, Vec<&EditableGameSetting>> = BTreeMap::new();
            for s in state.settings.iter().filter(|s| is_keybind(s)) {
                if let Some(key) = keybinds::conflict_key(&s.option_id, &value_text(s)) {
                    bindings.entry(key).or_default().push(s);
                }
            }
            for group in bindings.values().filter(|g| g.len() > 1) {
                for s in group {
                    conflicts.insert(
                        s.option_id.clone(),
                        group.iter().filter(|c| c.option_id != s.option_id).map(|c| self.label(c)).collect(),
                    );
                }
            }
        }

        let enable_ids: Vec<String> =
            settings.iter().filter(|s| !s.sync_enabled && can_be_enabled(s)).map(|s| s.option_id.clone()).collect();
        let disable_ids: Vec<String> =
            settings.iter().filter(|s| s.sync_enabled && !s.controlled).map(|s| s.option_id.clone()).collect();
        let toggleable: Vec<&EditableGameSetting> = settings.iter().filter(|s| !s.controlled).collect();
        let all_synced = !toggleable.is_empty() && toggleable.iter().all(|s| s.sync_enabled);
        let active_custom = categories.iter().find(|(id, _)| *id == self.active_category).is_some_and(|(_, custom)| *custom);

        let mut content = div().flex().flex_col().min_h_full().min_w_0();
        if !self.is_local() && (self.loading || self.load_error || !settings.is_empty()) {
            let (ids, enable) = if all_synced { (disable_ids.clone(), false) } else { (enable_ids.clone(), true) };
            content = content.child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap(px(16.))
                    .mb(px(16.))
                    .pb(px(16.))
                    .border_b_1()
                    .border_color(t.surface_4)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(240.))
                            .line_height(px(18.))
                            .text_color(t.base)
                            .child(fl!("app-settings-synced-options-game-settings-sync-description")),
                    )
                    .child(
                        div().ml_auto().flex().w(px(192.)).justify_end().child(
                            Button::new("game-settings-sync-all")
                                .label(if all_synced { fl!("app-settings-synced-options-game-settings-disable-all") } else { fl!("app-settings-synced-options-game-settings-enable-all") })
                                .icon(if all_synced { "link" } else { "unlink" })
                                .size(ButtonSize::Lg)
                                .disabled(ids.is_empty())
                                .on_click(cx.listener(move |this, _, _, cx| this.set_sync(&ids, enable, cx))),
                        ),
                    ),
            );
        }
        if state.is_none() && self.loading {
            content = content.child(
                div()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .gap(px(16.))
                    .children((0..5).map(|_| div().h(px(80.)).rounded(px(12.)).bg(t.surface_3))),
            );
        } else if state.is_none() && self.load_error {
            content = content.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(160.))
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .text_color(t.secondary)
                    .child(fl!("app-settings-synced-options-game-settings-load-failed"))
                    .child(
                        Button::new("game-settings-retry")
                            .label(fl!("app-settings-synced-options-game-settings-retry"))
                            .icon("refresh-cw")
                            .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                    ),
            );
        } else if settings.is_empty() {
            content = content.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(160.))
                    .items_center()
                    .justify_center()
                    .px(px(32.))
                    .text_center()
                    .text_color(t.secondary)
                    .child(if active_custom && !searching {
                        fl!("monolith-settings-syncing-game-settings-settings-added-by-mods-will-appear")
                    } else {
                        fl!("app-settings-synced-options-game-settings-empty")
                    }),
            );
        } else {
            let rows: Vec<AnyElement> = settings
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let conflicts = conflicts.get(&s.option_id).cloned().unwrap_or_default();
                    self.row(i, s, &conflicts, window, cx)
                })
                .collect();
            content = content.child(div().flex().flex_col().gap(px(16.)).children(rows));
        }

        if self.recording.is_some() {
            let weak = cx.weak_entity();
            content = content.child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let weak = weak.clone();
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                            if phase != gpui::DispatchPhase::Capture {
                                return;
                            }
                            let button: MouseButton = event.button;
                            let _ = weak.update(cx, |this, cx| {
                                if this.recording.is_some() {
                                    cx.stop_propagation();
                                    this.assign(keybinds::token_from_mouse(button), cx);
                                }
                            });
                        });
                    },
                )
                .absolute()
                .size_0(),
            );
        }

        let tabs: Vec<ModalTab> = categories
            .iter()
            .map(|(id, _)| ModalTab {
                name: labels::category_label(id).unwrap_or_else(|| id.clone()).into(),
                icon: category_icon(id).into(),
                category: None,
                badge: None,
            })
            .collect();
        let ids: Vec<String> = categories.iter().map(|(id, _)| id.clone()).collect();
        let weak = cx.weak_entity();
        let search = self.search.clone();
        let title = if self.is_local() { fl!("app-settings-synced-options-game-settings-title") } else { fl!("app-settings-synced-options-game-settings-sync-title") };
        div().track_focus(&self.focus).child(
            TabbedModal::new(title, tabs, selected)
                .width(px(1080.))
                .hide_selection(searching)
                .sidebar_header(div().pb(px(16.)).child(InputFrame::new(&self.search).icon("search")))
                .on_select(move |index, _, cx| {
                    let Some(id) = ids.get(index).cloned() else { return };
                    search.update(cx, |input, cx| input.set_text("", cx));
                    let _ = weak.update(cx, |this, cx| {
                        this.active_category = id;
                        cx.notify();
                    });
                })
                .content(content),
        )
    }
}
