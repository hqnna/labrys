//! The instance settings modal (`features/instances/settings-modal`): a `TabbedModal` with the
//! instance's General, Installation, Troubleshooting, Sandboxing, Java, Window, hooks and syncing tabs.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, ClipboardItem, Context, Entity, FontWeight,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement,
    PathPromptOptions, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, prelude::FluentBuilder as _, px,
};
use theseus::prelude::*;

use crate::store::Store;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, Checkbox, Dropdown, InputEvent, InputFrame,
    MenuItem, TextInput, Toggle, close_modal, icon_sized, open_menu, open_modal,
};

/// Opens the settings modal for instance `id` on the General tab.
pub fn open(id: &str, _window: &mut Window, cx: &mut App) {
    let store = crate::shell::store(cx);
    let id = id.to_string();
    let view = cx.new(|cx| InstanceSettings::new(id, store, cx));
    open_modal(view, cx);
}

/// Opens the settings on the Installation tab (the managed content card's wrench).
pub fn open_installation(id: &str, cx: &mut App) {
    let store = crate::shell::store(cx);
    let id = id.to_string();
    let view = cx.new(|cx| {
        let mut settings = InstanceSettings::new(id, store, cx);
        settings.tab = Tab::Installation;
        settings.load_versions(cx);
        settings
    });
    open_modal(view, cx);
}

/// Prompts for an image and sets it as the instance icon.
pub fn pick_icon(id: &str, cx: &mut App) {
    let id = id.to_string();
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(fl!("instance-settings-tabs-general-edit-icon-select").into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = receiver.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        let result =
            crate::backend::run(async move { theseus::instance::edit_icon(&id, Some(&path)).await }).await;
        if let Err(error) = result {
            cx.update(|cx| super::show_error(&fl!("labrys-instance-settings-couldnt-change-the-icon"), &error, cx));
        }
    })
    .detach();
}

/// "Randomize": a random generated icon, applied right away.
pub fn randomize_icon(id: &str, cx: &mut App) {
    let (id, config) = (id.to_string(), crate::pages::icon_editor::random_config(None));
    cx.spawn(async move |cx| {
        if let Err(error) = crate::pages::icon_editor::apply_to_instance(id, config).await {
            cx.update(|cx| super::show_error(&fl!("labrys-instance-settings-couldnt-change-the-icon"), &error, cx));
        }
    })
    .detach();
}

/// "Customize": the icon editor, saving the result as the instance icon.
pub fn customize_icon(id: &str, cx: &mut App) {
    let id = id.to_string();
    let editor = cx.new(|cx| {
        crate::pages::icon_editor::IconEditorModal::new(
            None,
            move |_, config, _, cx| {
                let id = id.clone();
                cx.spawn(async move |cx| {
                    if let Err(error) = crate::pages::icon_editor::apply_to_instance(id, config).await {
                        cx.update(|cx| super::show_error(&fl!("labrys-instance-settings-couldnt-change-the-icon"), &error, cx));
                    }
                })
                .detach();
            },
            cx,
        )
    });
    crate::ui::open_modal(editor, cx);
}

/// Clears the instance icon.
pub fn remove_icon(id: &str) {
    let id = id.to_string();
    let _ = crate::backend::run(async move { theseus::instance::edit_icon(&id, None).await });
}

/// Duplicates the instance (`install_duplicate_instance`); the copy shows up in the library.
pub fn duplicate(id: &str, cx: &mut App) {
    let id = id.to_string();
    let task = crate::backend::run(async move { theseus::install::duplicate_instance(id, None, None).await });
    cx.spawn(async move |cx| {
        if let Err(error) = task.await {
            cx.update(|cx| super::show_error(&fl!("labrys-instance-settings-couldnt-duplicate-the-instance"), &error, cx));
        }
    })
    .detach();
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    General,
    Installation,
    Troubleshooting,
    Sandboxing,
    Java,
    Window,
    Hooks,
    Syncing,
}

impl Tab {
    fn label(self) -> String {
        match self {
            Tab::General => fl!("instance-settings-tabs-general"),
            Tab::Installation => fl!("instance-settings-tabs-installation"),
            Tab::Troubleshooting => fl!("app-settings-tabs-troubleshooting"),
            Tab::Sandboxing => fl!("instance-settings-tabs-sandbox"),
            Tab::Java => fl!("instance-settings-tabs-java-label"),
            Tab::Window => fl!("instance-settings-tabs-window-label"),
            Tab::Hooks => fl!("instance-settings-tabs-hooks-label"),
            Tab::Syncing => fl!("instance-settings-tabs-syncing"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Tab::General => "info",
            Tab::Installation => "wrench",
            Tab::Troubleshooting => "bug",
            Tab::Sandboxing => "shield",
            Tab::Java => "coffee",
            Tab::Window => "window",
            Tab::Hooks => "code",
            Tab::Syncing => "settings-2",
        }
    }
}

fn categories() -> [(String, &'static [Tab]); 2] {

    [
        (fl!("instance-settings-sidebar-label-instance"), &[Tab::General, Tab::Installation, Tab::Troubleshooting]),
        (fl!("instance-settings-sidebar-label-game"), &[Tab::Sandboxing, Tab::Java, Tab::Window, Tab::Hooks, Tab::Syncing]),
    ]

}

/// A group of fields saved together, with its own "app defaults vs custom" source.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Group {
    Name,
    Java,
    Window,
    Hooks,
    Sandbox,
    /// Syncing is "custom" when any option synced in the app is turned off for this instance.
    Sync,
}

/// The "Edit installation" form state.
struct InstallEdit {
    loader: ModLoader,
    game_version: Option<String>,
    loader_version: Option<String>,
    saving: bool,
}

pub struct InstanceSettings {
    id: String,
    store: Entity<Store>,
    tab: Tab,
    name: Entity<TextInput>,
    java_path: Entity<TextInput>,
    java_args: Entity<TextInput>,
    env_vars: Entity<TextInput>,
    memory_input: Entity<TextInput>,
    width: Entity<TextInput>,
    height: Entity<TextInput>,
    pre_launch: Entity<TextInput>,
    wrapper: Entity<TextInput>,
    post_exit: Entity<TextInput>,
    extra_path: Entity<TextInput>,
    memory_mb: u32,
    max_memory_mb: u32,
    fullscreen: bool,
    sandbox: SandboxSettings,
    recommended_java: Option<u32>,
    /// The app's Java for the recommended version, shown when no path is set.
    default_java: Option<String>,
    /// Whether the Java at the effective path works (`jre_get_jre`); `None` while unknown.
    java_valid: Option<bool>,
    global_sync: Option<theseus::instance::GlobalSyncedOptions>,
    groups: Vec<theseus::instance::InstanceGroup>,
    /// Groups switched to "custom" whose saved values may still all be unset.
    pinned: HashSet<Group>,
    /// Debounce generations per group; only the latest scheduled save commits.
    generations: HashMap<Group, u64>,
    /// Inputs filled programmatically whose next `Changed` event must not trigger a save.
    ignore_change: HashSet<gpui::EntityId>,
    install_edit: Option<InstallEdit>,
    game_versions: Option<Vec<String>>,
    loader_manifests: HashMap<&'static str, theseus::metadata::Manifest>,
    duplicating: bool,
    deleting: bool,
    copying_list: bool,
    copied_list: bool,
    exporting_debug: bool,
}

fn input(placeholder: &str, text: String, cx: &mut Context<InstanceSettings>) -> Entity<TextInput> {
    let placeholder = placeholder.to_string();
    cx.new(|cx| {
        let mut input = TextInput::new(placeholder, cx);
        input.set_text(text, cx);
        input
    })
}

fn join_env(vars: &[(String, String)]) -> String {
    vars.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
}

fn parse_env(text: &str) -> Vec<(String, String)> {
    text.split_whitespace()
        .filter_map(|pair| pair.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect()
}

fn parse_args(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

/// Resolves the loader versions offered for `game_version` (`resolveLoaderVersions`).
fn loader_versions(manifest: &theseus::metadata::Manifest, game_version: &str) -> Vec<String> {
    let entry = manifest.game_versions.iter().find(|v| v.id == game_version);
    if let Some(group) = entry.and_then(|e| e.version_group.as_ref()) {
        return manifest
            .version_groups
            .iter()
            .find(|g| &g.id == group)
            .map(|g| g.loaders.iter().map(|l| l.id.clone()).collect())
            .unwrap_or_default();
    }
    if let Some(placeholder) = manifest.game_versions.iter().find(|v| v.id == "${modrinth.gameVersion}") {
        return placeholder.loaders.iter().map(|l| l.id.clone()).collect();
    }
    entry.map(|e| e.loaders.iter().map(|l| l.id.clone()).collect()).unwrap_or_default()
}

impl InstanceSettings {
    fn new(id: String, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let (meta, settings) = {
            let s = store.read(cx);
            (s.instance(&id).cloned(), s.settings.clone())
        };
        let lo = meta.as_ref().map(|m| m.launch_overrides.clone());
        let lo = lo.as_ref();
        let name = meta.as_ref().map(|m| m.instance.name.clone()).unwrap_or_default();

        let app_memory = settings.as_ref().map(|s| s.memory.maximum).unwrap_or(2048);
        let memory_mb = lo.and_then(|l| l.memory).map(|m| m.maximum).unwrap_or(app_memory);
        let java_args = lo
            .and_then(|l| l.extra_launch_args.clone())
            .or_else(|| settings.as_ref().map(|s| s.extra_launch_args.clone()))
            .unwrap_or_default()
            .join(" ");
        let env = lo
            .and_then(|l| l.custom_env_vars.clone())
            .or_else(|| settings.as_ref().map(|s| s.custom_env_vars.clone()))
            .unwrap_or_default();
        let resolution = lo
            .and_then(|l| l.game_resolution)
            .or_else(|| settings.as_ref().map(|s| s.game_resolution))
            .unwrap_or(WindowSize(854, 480));
        let fullscreen = lo
            .and_then(|l| l.force_fullscreen)
            .or_else(|| settings.as_ref().map(|s| s.force_fullscreen))
            .unwrap_or(false);
        let hooks_custom = lo.is_some_and(|l| {
            l.hooks.pre_launch.is_some() || l.hooks.wrapper.is_some() || l.hooks.post_exit.is_some()
        });
        let hooks = if hooks_custom {
            lo.map(|l| l.hooks.clone()).unwrap_or_default()
        } else {
            settings.as_ref().map(|s| s.hooks.clone()).unwrap_or_default()
        };
        let sandbox_defaults = settings.as_ref().map(|s| s.sandbox.clone()).unwrap_or_default();
        let sandbox = lo.map(|l| l.sandbox.apply(sandbox_defaults.clone())).unwrap_or(sandbox_defaults);

        let this = Self {
            name: input(&fl!("labrys-instance-settings-enter-name"), name, cx),
            java_path: input(
                "/path/to/java",
                lo.and_then(|l| l.java_path.clone()).unwrap_or_default(),
                cx,
            ),
            java_args: input(&fl!("app-settings-default-instance-options-java-arguments-placeholder"), java_args, cx),
            env_vars: input(&fl!("instance-settings-tabs-java-enter-environment-variables"), join_env(&env), cx),
            memory_input: input("", memory_mb.to_string(), cx),
            width: input(&fl!("app-settings-default-instance-options-width-placeholder"), resolution.0.to_string(), cx),
            height: input(&fl!("app-settings-default-instance-options-height-placeholder"), resolution.1.to_string(), cx),
            pre_launch: input(&fl!("app-settings-default-instance-options-pre-launch-hook-placeholder"), hooks.pre_launch.clone().unwrap_or_default(), cx),
            wrapper: input(&fl!("app-settings-default-instance-options-wrapper-hook-placeholder"), hooks.wrapper.clone().unwrap_or_default(), cx),
            post_exit: input(&fl!("app-settings-default-instance-options-post-exit-hook-placeholder"), hooks.post_exit.clone().unwrap_or_default(), cx),
            extra_path: input(&fl!("app-settings-sandbox-folders-placeholder"), String::new(), cx),
            memory_mb,
            max_memory_mb: 16384,
            fullscreen,
            sandbox,
            recommended_java: None,
            default_java: None,
            java_valid: None,
            global_sync: None,
            groups: Vec::new(),
            pinned: HashSet::new(),
            generations: HashMap::new(),
            ignore_change: HashSet::new(),
            install_edit: None,
            game_versions: None,
            loader_manifests: HashMap::new(),
            duplicating: false,
            deleting: false,
            copying_list: false,
            copied_list: false,
            exporting_debug: false,
            id,
            store,
            tab: Tab::General,
        };
        this.watch(&this.name.clone(), Group::Name, cx);
        for input in [this.java_path.clone(), this.java_args.clone(), this.env_vars.clone()] {
            this.watch(&input, Group::Java, cx);
        }
        let memory = this.memory_input.clone();
        cx.subscribe(&memory, |this, input, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Changed) || this.ignore_change.remove(&input.entity_id()) {
                return;
            }
            if let Ok(value) = input.read(cx).text().trim().parse::<u32>() {
                this.memory_mb = value.clamp(512, this.max_memory_mb.max(512));
                this.schedule(Group::Java, cx);
            }
        })
        .detach();
        for input in [this.width.clone(), this.height.clone()] {
            this.watch(&input, Group::Window, cx);
        }
        for input in [this.pre_launch.clone(), this.wrapper.clone(), this.post_exit.clone()] {
            this.watch(&input, Group::Hooks, cx);
        }

        let id = this.id.clone();
        let task = crate::backend::run(async move {
            let max = theseus::jre::get_max_memory().await.ok().map(|kib| (kib / 1024) as u32);
            let java = theseus::instance::get_recommended_java_version(&id).await.ok();
            let groups = theseus::instance::list_groups().await.unwrap_or_default();
            let default_java = match java {
                Some(major) => theseus::jre::get_java_versions()
                    .await
                    .ok()
                    .and_then(|versions| versions.get(&major).map(|v| v.path.clone())),
                None => None,
            };
            let global = theseus::instance::get_global_synced_options().await.ok();
            Ok((max, java, groups, default_java, global))
        });
        cx.spawn(async move |this, cx| {
            let Ok((max, java, groups, default_java, global)) = task.await else { return Ok(()) };
            this.update(cx, |this, cx| {
                if let Some(max) = max {
                    this.max_memory_mb = max;
                }
                this.recommended_java = java;
                this.groups = groups;
                this.global_sync = global;
                if let Some(path) = &default_java {
                    let input = this.java_path.clone();
                    input.update(cx, |input, _| input.set_placeholder(path.clone()));
                }
                this.default_java = default_java;
                this.check_java(cx);
                cx.notify();
            })
        })
        .detach();
        this
    }

    fn watch(&self, input: &Entity<TextInput>, group: Group, cx: &mut Context<Self>) {
        cx.subscribe(input, move |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) && !this.ignore_change.remove(&input.entity_id()) {
                this.schedule(group, cx);
            }
        })
        .detach();
    }

    /// Sets an input's text without treating it as a user edit.
    fn set_input(&mut self, input: &Entity<TextInput>, text: String, cx: &mut Context<Self>) {
        if input.read(cx).text() == text {
            return;
        }
        self.ignore_change.insert(input.entity_id());
        input.update(cx, |input, cx| input.set_text(text, cx));
    }

    /// Saves `group` 500ms after the last change (`SAVE_DEBOUNCE_MS`).
    fn schedule(&mut self, group: Group, cx: &mut Context<Self>) {
        if group != Group::Name {
            self.pinned.insert(group);
        }
        let generation = self.generations.entry(group).or_default();
        *generation += 1;
        let generation = *generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            this.update(cx, |this, cx| {
                if this.generations.get(&group) == Some(&generation) {
                    this.commit(group, cx);
                }
            })
        })
        .detach();
    }

    fn meta<'a>(&self, cx: &'a App) -> Option<&'a InstanceMetadata> {
        self.store.read(cx).instance(&self.id)
    }

    /// Whether `group` uses per-instance values rather than the app defaults.
    fn is_custom(&self, group: Group, cx: &App) -> bool {
        if self.pinned.contains(&group) {
            return true;
        }
        let Some(lo) = self.meta(cx).map(|m| &m.launch_overrides) else { return false };
        match group {
            Group::Name => true,
            Group::Java => {
                lo.java_path.is_some()
                    || lo.extra_launch_args.is_some()
                    || lo.custom_env_vars.is_some()
                    || lo.memory.is_some()
            }
            Group::Window => lo.force_fullscreen.is_some() || lo.game_resolution.is_some(),
            Group::Hooks => lo.hooks.pre_launch.is_some() || lo.hooks.wrapper.is_some() || lo.hooks.post_exit.is_some(),
            Group::Sandbox => !lo.sandbox.is_empty(),
            Group::Sync => !self.unsynced(cx).is_empty(),
        }
    }

    /// Options synced in the app but turned off for this instance (`unsyncedOptions`).
    fn unsynced(&self, cx: &App) -> Vec<InstanceSyncedOption> {
        let (Some(global), Some(meta)) = (self.global_sync.as_ref(), self.meta(cx)) else { return Vec::new() };
        sync_rows()
            .into_iter()
            .filter(|(option, ..)| option.is_available())
            .filter(|(option, ..)| global_synced(global, *option) && !instance_synced(&meta.synced_options, *option))
            .map(|(option, ..)| option)
            .collect()
    }

    /// Writes the current field values of `group` to the instance.
    fn commit(&mut self, group: Group, cx: &mut Context<Self>) {
        let text = |input: &Entity<TextInput>, cx: &App| input.read(cx).text().trim().to_string();
        let non_empty = |s: String| if s.is_empty() { None } else { Some(s) };
        let mut patch = EditInstance::default();
        let mut overrides = InstanceLaunchOverridesPatch::default();
        match group {
            Group::Sync => return,
            Group::Name => {
                let name = text(&self.name, cx);
                if name.is_empty() {
                    return;
                }
                patch.name = Some(name);
            }
            Group::Java => {
                overrides.java_path = Some(non_empty(text(&self.java_path, cx)));
                overrides.extra_launch_args = Some(Some(parse_args(&text(&self.java_args, cx))));
                overrides.custom_env_vars = Some(Some(parse_env(&text(&self.env_vars, cx))));
                overrides.memory = Some(Some(MemorySettings { maximum: self.memory_mb }));
                self.check_java(cx);
            }
            Group::Window => {
                let width = text(&self.width, cx).parse::<u16>().unwrap_or(854);
                let height = text(&self.height, cx).parse::<u16>().unwrap_or(480);
                overrides.force_fullscreen = Some(Some(self.fullscreen));
                overrides.game_resolution = Some(Some(WindowSize(width, height)));
            }
            Group::Hooks => {
                overrides.hooks = Some(Hooks {
                    pre_launch: non_empty(text(&self.pre_launch, cx)),
                    wrapper: non_empty(text(&self.wrapper, cx)),
                    post_exit: non_empty(text(&self.post_exit, cx)),
                });
            }
            Group::Sandbox => {
                let s = &self.sandbox;
                overrides.sandbox = Some(SandboxOverrides {
                    mode: Some(s.mode),
                    allow_network: Some(s.allow_network),
                    allow_downloads: Some(s.allow_downloads),
                    allow_documents: Some(s.allow_documents),
                    extra_paths: Some(s.extra_paths.clone()),
                });
            }
        }
        if group != Group::Name {
            patch.launch_overrides = Some(overrides);
        }
        self.save(patch, cx);
    }

    fn save(&mut self, patch: EditInstance, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move { theseus::instance::edit(&id, patch).await });
        cx.spawn(async move |_, cx| {
            if let Err(error) = task.await {
                cx.update(|cx| super::show_error(&fl!("labrys-instance-settings-couldnt-save-the-instance-settings"), &error, cx));
            }
        })
        .detach();
    }

    /// "Customize": starts from the app defaults and saves them as this instance's values.
    fn customize(&mut self, group: Group, cx: &mut Context<Self>) {
        self.pinned.insert(group);
        self.commit(group, cx);
        cx.notify();
    }

    /// "Reset to app defaults": clears the overrides and shows the app values again.
    fn reset(&mut self, group: Group, cx: &mut Context<Self>) {
        self.pinned.remove(&group);
        self.generations.entry(group).and_modify(|g| *g += 1);
        let settings = self.store.read(cx).settings.clone();
        let mut overrides = InstanceLaunchOverridesPatch::default();
        match group {
            Group::Name => return,
            Group::Sync => {
                // `requestResync`: confirm first, resolving the creative hotbars if they differ.
                let options = self.unsynced(cx);
                if options.is_empty() {
                    cx.notify();
                    return;
                }
                let name = self.store.read(cx).instance(&self.id).map(|m| m.instance.name.clone()).unwrap_or_default();
                if options.contains(&InstanceSyncedOption::CreativeHotbars) {
                    check_hotbars(self.id.clone(), name, Some(options), cx);
                } else {
                    let modal = ResyncModal { instance_id: self.id.clone(), options };
                    open_modal(cx.new(|_| modal), cx);
                }
                cx.notify();
                return;
            }
            Group::Java => {
                overrides.java_path = Some(None);
                overrides.extra_launch_args = Some(None);
                overrides.custom_env_vars = Some(None);
                overrides.memory = Some(None);
                if let Some(s) = &settings {
                    self.memory_mb = s.memory.maximum;
                    let (path, args, env, mem) = (
                        self.java_path.clone(),
                        self.java_args.clone(),
                        self.env_vars.clone(),
                        self.memory_input.clone(),
                    );
                    self.set_input(&path, String::new(), cx);
                    self.set_input(&args, s.extra_launch_args.join(" "), cx);
                    self.set_input(&env, join_env(&s.custom_env_vars), cx);
                    self.set_input(&mem, s.memory.maximum.to_string(), cx);
                }
            }
            Group::Window => {
                overrides.force_fullscreen = Some(None);
                overrides.game_resolution = Some(None);
                if let Some(s) = &settings {
                    self.fullscreen = s.force_fullscreen;
                    let (w, h) = (self.width.clone(), self.height.clone());
                    self.set_input(&w, s.game_resolution.0.to_string(), cx);
                    self.set_input(&h, s.game_resolution.1.to_string(), cx);
                }
            }
            Group::Hooks => {
                overrides.hooks = Some(Hooks::default());
                let hooks = settings.as_ref().map(|s| s.hooks.clone()).unwrap_or_default();
                let (a, b, c) = (self.pre_launch.clone(), self.wrapper.clone(), self.post_exit.clone());
                self.set_input(&a, hooks.pre_launch.unwrap_or_default(), cx);
                self.set_input(&b, hooks.wrapper.unwrap_or_default(), cx);
                self.set_input(&c, hooks.post_exit.unwrap_or_default(), cx);
            }
            Group::Sandbox => {
                overrides.sandbox = Some(SandboxOverrides::default());
                self.sandbox = settings.map(|s| s.sandbox).unwrap_or_default();
            }
        }
        self.save(EditInstance { launch_overrides: Some(overrides), ..Default::default() }, cx);
        cx.notify();
    }
}

/// `text-lg font-semibold text-contrast` section heading.
fn title(text: &str, cx: &App) -> gpui::Div {
    div()
        .text_size(px(18.))
        .line_height(px(28.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().contrast)
        .child(text.to_string())
}

/// `text-secondary leading-tight` description text.
fn description(text: &str, cx: &App) -> gpui::Div {
    div().text_size(px(16.)).line_height(px(20.)).text_color(cx.theme().secondary).child(text.to_string())
}

/// A labelled field: title, optional description, and the control below (`flex-col gap-2.5`).
fn field(label: &str, desc: Option<&str>, control: impl IntoElement, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(title(label, cx))
                .when_some(desc, |el, d| el.child(description(d, cx))),
        )
        .child(control)
        .into_any_element()
}

/// A labelled toggle row: title and description on the left, `Toggle` on the right.
fn toggle_row(
    id: &'static str,
    label: &str,
    desc: &str,
    on: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .min_w_0()
                .child(title(label, cx))
                .child(para(desc, cx)),
        )
        .child(Toggle::new(id, on).disabled(disabled).on_click(on_click))
        .into_any_element()
}

/// `SegmentedControl`: a `TabFrame` of size `sm` (36px track, 32px tabs, 14px medium labels).
fn segmented(
    id: &'static str,
    options: &[&str],
    selected: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let t = cx.theme().clone();
    // color-mix(in srgb, brand 30%, surface-3)
    let active_bg: gpui::Hsla = {
        let (b, s): (gpui::Rgba, gpui::Rgba) = (t.brand.into(), t.surface_3.into());
        gpui::Rgba { r: b.r * 0.3 + s.r * 0.7, g: b.g * 0.3 + s.g * 0.7, b: b.b * 0.3 + s.b * 0.7, a: 1. }.into()
    };
    let on_select = Rc::new(on_select);
    let mut row = div()
        .flex()
        .items_center()
        .h(px(36.))
        .gap(px(2.))
        .p(px(1.))
        .rounded(px(12.))
        .border_1()
        .border_color(t.surface_5);
    for (i, label) in options.iter().enumerate() {
        let active = i == selected;
        let on_select = on_select.clone();
        row = row.child(
            div()
                .id((id, i))
                .flex()
                .items_center()
                .justify_center()
                .h(px(32.))
                .px(px(12.))
                .rounded(px(10.))
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .text_color(if active { t.brand } else { t.contrast })
                .when(active, |el| el.bg(active_bg))
                .on_click(move |_, window, cx| on_select(i, window, cx))
                .child(label.to_string()),
        );
    }
    div().flex().child(row).into_any_element()
}

impl InstanceSettings {
    /// `SettingsSourceHeader`: whether `group` uses the app defaults, with Customize / Reset.
    fn source_header(&self, group: Group, heading: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let custom = self.is_custom(group, cx);
        let buttons = if custom {
            div().flex_none().child(
                Button::new("source-reset")
                    .label(fl!("instance-settings-source-reset-to-defaults"))
                    .icon("rotate-clockwise")
                    .on_click(cx.listener(move |this, _, _, cx| this.reset(group, cx))),
            )
        } else {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .child(Button::new("source-app").label(fl!("instance-settings-source-app-settings")).icon("settings").on_click(|_, window, cx| {
                    close_modal(cx);
                    crate::pages::settings::open(window, cx);
                }))
                .child(
                    Button::new("source-customize")
                        .label(fl!("app-instance-duplicate-modal-icon-customize"))
                        .icon("edit")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .on_click(cx.listener(move |this, _, _, cx| this.customize(group, cx))),
                )
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .pb(px(24.))
            .border_b_1()
            .border_color(t.surface_5)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .min_w_0()
                    .child(title(heading, cx))
                    .child(div().text_color(t.secondary).child(if custom {
                        fl!("instance-settings-source-using-custom")
                    } else {
                        fl!("instance-settings-source-using-app-defaults")
                    })),
            )
            .child(buttons)
            .into_any_element()
    }

    /// Wraps a group's fields: dimmed to 60% and inert while using the app defaults.
    fn source_body(&self, group: Group, gap: Pixels, children: Vec<AnyElement>, cx: &App) -> AnyElement {
        let custom = self.is_custom(group, cx);
        div()
            .id("source-body")
            .flex()
            .flex_col()
            .gap(gap)
            .when(!custom, |el| el.opacity(0.6).block_mouse_except_scroll())
            .children(children)
            .into_any_element()
    }

    /// A source header followed by its fields (`flex flex-col gap-6`).
    fn sourced(
        &self,
        group: Group,
        heading: &str,
        gap: Pixels,
        children: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(self.source_header(group, heading, cx))
            .child(self.source_body(group, gap, children, cx))
            .into_any_element()
    }

    fn sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let mut nav = div()
            .id("settings-nav")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .overflow_y_scroll()
            .pr(px(12.))
            .pb(px(16.));
        for (index, (category, tabs)) in categories().into_iter().enumerate() {
            nav = nav.child(
                div()
                    .flex_none()
                    .pb(px(6.))
                    .when(index > 0, |el| el.mt(px(12.)))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_color(t.secondary)
                    .child(category.to_uppercase()),
            );
            for &tab in tabs {
                let active = tab == self.tab;
                let group = SharedString::from(format!("settings-tab-{tab:?}"));
                nav = nav.child(
                    div()
                        .id(SharedString::from(format!("settings-tab-{tab:?}")))
                        .group(group.clone())
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(8.))
                        .px(px(16.))
                        .py(px(10.))
                        .rounded(px(14.))
                        .text_size(px(16.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .when(active, |el| el.bg(crate::theme::with_alpha(t.brand, 0.3)).text_color(t.brand))
                        .when(!active, |el| el.text_color(t.base).hover(|s| s.bg(t.surface_4).text_color(t.contrast)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tab = tab;
                            if tab == Tab::Installation {
                                this.load_versions(cx);
                            }
                            cx.notify();
                        }))
                        .child(
                            icon_sized(tab.icon(), px(20.), if active { t.brand } else { t.base })
                                .when(!active, |el| el.group_hover(group.clone(), |s| s.text_color(t.contrast))),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(tab.label()))
                        .when(tab == Tab::Sandboxing, |el| {
                            el.child(
                                div()
                                    .flex_none()
                                    .rounded_full()
                                    .bg(t.brand_highlight)
                                    .px(px(6.))
                                    .py(px(2.))
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.brand)
                                    .child(fl!("instance-settings-tabs-general-update-channel-beta")),
                            )
                        }),
                );
            }
        }
        // TabbedModal's `-mr-3 pr-3`: the list reaches 12px into the sidebar's padding, so its
        // thin scrollbar sits beside the tabs instead of over them.
        div()
            .flex_none()
            .w(px(250.))
            .h_full()
            .flex()
            .flex_col()
            .px(px(16.))
            .pt(px(16.))
            .border_r_1()
            .border_color(t.surface_5)
            .child(div().relative().flex_1().min_h_0().mr(px(-12.)).child(crate::ui::with_scrollbar(
                nav,
                "settings-nav-scrollbar",
                None,
                crate::ui::ScrollbarStyle::Thin,
                window,
                cx,
            )))
            .into_any_element()
    }
}

impl Render for InstanceSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let Some(meta) = self.meta(cx).cloned() else {
            return div().into_any_element();
        };
        let viewport = window.viewport_size();
        let height = px(800.).min(viewport.height - px(96.));
        let body = match self.tab {
            Tab::General => self.general(&meta, cx),
            Tab::Installation => self.installation(&meta, cx),
            Tab::Troubleshooting => self.troubleshooting(cx),
            Tab::Sandboxing => self.sandboxing(cx),
            Tab::Java => self.java(cx),
            Tab::Window => self.window_tab(cx),
            Tab::Hooks => self.hooks(cx),
            Tab::Syncing => self.syncing(&meta, cx),
        };
        div()
            .flex()
            .flex_col()
            .w(px(1080.))
            .max_w(viewport.width - px(96.))
            .h(height)
            .bg(t.surface_3)
            .rounded(px(20.))
            .border_1()
            .border_color(t.surface_5)
            .overflow_hidden()
            .shadow(vec![
                gpui::BoxShadow::new(px(4.), px(4.), gpui::hsla(0., 0., 0., 0.08))
                    .blur_radius(px(26.))
                    .spread_radius(px(10.)),
            ])
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .p(px(24.))
                    .border_b_1()
                    .border_color(t.surface_5)
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(10.))
                            .text_size(px(24.))
                            .line_height(px(32.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.base)
                            .child(div().min_w_0().truncate().child(meta.instance.name.clone()))
                            .child(icon_sized("chevron-right", px(24.), t.base))
                            .child(div().text_color(t.contrast).child(fl!("app-library-instance-action-settings"))),
                    )
                    .child(Button::icon_button("settings-close", "x", &fl!("image-viewer-close")).on_click(|_, _, cx| close_modal(cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(window, cx))
                    .child(crate::ui::with_scrollbar(
                        div()
                            .id("settings-content")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded_br(px(19.))
                            .bg(t.surface_2)
                            .overflow_y_scroll()
                            .px(px(24.))
                            .pt(px(24.))
                            .pb(px(24.))
                            .child(body),
                        SharedString::from(format!("settings-content-scrollbar-{:?}", self.tab)),
                        None,
                        crate::ui::ScrollbarStyle::Thin,
                        window,
                        cx,
                    )),
            )
            .into_any_element()
    }
}

/// A plain `<p class="m-0">` paragraph in the primary text colour.
fn para(text: &str, cx: &App) -> gpui::Div {
    div().text_size(px(16.)).line_height(px(19.)).text_color(cx.theme().base).child(text.to_string())
}

/// `mt-6 flex flex-col gap-2.5` settings section.
fn section(children: Vec<AnyElement>) -> AnyElement {
    div().mt(px(24.)).flex().flex_col().gap(px(10.)).children(children).into_any_element()
}

const LOADERS: [ModLoader; 5] =
    [ModLoader::Vanilla, ModLoader::Fabric, ModLoader::Forge, ModLoader::NeoForge, ModLoader::Quilt];

impl InstanceSettings {
    fn general(&mut self, meta: &InstanceMetadata, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let id = self.id.clone();
        let icon = AvatarSource::from_icon(meta.instance.icon_path.as_deref());
        let has_icon = meta.instance.icon_path.is_some();
        let picker = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id("icon-preview")
                    .group("icon-preview")
                    .relative()
                    .size(px(124.))
                    .flex_none()
                    .child(Avatar::new(icon, px(124.)).tint_by(meta.instance.name.clone()))
                    .when(has_icon, |el| {
                        let id = id.clone();
                        el.child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .invisible()
                                .group_hover("icon-preview", |s| s.visible())
                                .child(
                                    Button::icon_button("icon-remove", "x", &fl!("external-files-permissions-card-editor-proof-image-remove"))
                                        .on_click(move |_, _, _| remove_icon(&id)),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child({
                        let id = id.clone();
                        Button::new("icon-upload")
                            .label(fl!("app-instance-duplicate-modal-icon-upload"))
                            .icon("upload")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(move |_, _, cx| pick_icon(&id, cx))
                    })
                    .child({
                        let id = id.clone();
                        Button::new("icon-randomize")
                            .label(fl!("app-instance-duplicate-modal-icon-randomize"))
                            .icon("refresh-cw")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(move |_, _, cx| randomize_icon(&id, cx))
                    })
                    .child({
                        let id = id.clone();
                        Button::new("icon-customize")
                            .label(fl!("app-instance-duplicate-modal-icon-customize"))
                            .icon("palette")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(move |_, _, cx| customize_icon(&id, cx))
                    }),
            );

        let installed = meta.instance.install_stage.as_str() == "installed";
        let installing = self.store.read(cx).active_job(&self.id).is_some();
        let channel = meta.instance.update_channel;
        let channel_index = match channel {
            ReleaseChannel::Release => 0,
            ReleaseChannel::Beta => 1,
            ReleaseChannel::Alpha => 2,
        };
        let weak = cx.weak_entity();

        let mut groups: Vec<AnyElement> = Vec::new();
        for group in self.groups.clone() {
            let checked = meta.group_ids.contains(&group.id);
            let weak = weak.clone();
            let gid = group.id.clone();
            groups.push(
                Checkbox::new(SharedString::from(format!("group-{}", group.id)), checked)
                    .label(group.name.clone())
                    .on_click(move |_, _, cx| {
                        let gid = gid.clone();
                        let _ = weak.update(cx, |this, cx| {
                            let Some(meta) = this.meta(cx) else { return };
                            let mut ids = meta.group_ids.clone();
                            if checked {
                                ids.retain(|g| *g != gid);
                            } else {
                                ids.push(gid);
                            }
                            this.save(EditInstance { group_ids: Some(ids), ..Default::default() }, cx);
                        });
                    })
                    .into_any_element(),
            );
        }

        let mut col = div()
            .flex_1()
            .min_w_0()
            .child(title(&fl!("app-instance-duplicate-modal-name-label"), cx))
            .child(div().flex().child(div().w_full().max_w(px(448.)).child(InputFrame::new(&self.name))));
        if !groups.is_empty() {
            col = col.child(section(vec![
                title(&fl!("labrys-instance-settings-groups"), cx).into_any_element(),
                div().flex().flex_col().gap(px(8.)).children(groups).into_any_element(),
            ]));
        }
        if installed {
            let dup_tooltip = if installing {
                Some(fl!("instance-settings-tabs-general-duplicate-button-tooltip-installing"))
            } else if meta.quarantined {
                Some(fl!("instance-settings-tabs-general-duplicate-button-tooltip-locked"))
            } else {
                None
            };
            let mut button = Button::new("duplicate")
                .label(fl!("instance-settings-tabs-general-duplicate-button"))
                .icon("copy")
                .disabled(installing || meta.quarantined || self.duplicating)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.duplicating = true;
                    cx.notify();
                    let id = this.id.clone();
                    let task = crate::backend::run(async move {
                        theseus::install::duplicate_instance(id, None, None).await
                    });
                    cx.spawn(async move |this, cx| {
                        let result = task.await;
                        this.update(cx, |this, cx| {
                            this.duplicating = false;
                            if let Err(error) = result {
                                super::show_error(&fl!("labrys-instance-settings-couldnt-duplicate-the-instance"), &error, cx);
                            }
                            cx.notify();
                        })
                    })
                    .detach();
                }));
            if let Some(tip) = dup_tooltip {
                button = button.tooltip(tip);
            }
            col = col.child(section(vec![
                title(&fl!("instance-settings-tabs-general-duplicate-button"), cx).into_any_element(),
                div().flex().child(button).into_any_element(),
                para(&fl!("instance-settings-tabs-general-duplicate-instance-description"), cx).into_any_element(),
            ]));
        }
        let channel_desc = match channel {
            ReleaseChannel::Release => fl!("instance-settings-tabs-general-update-channel-release-description"),
            ReleaseChannel::Beta => fl!("instance-settings-tabs-general-update-channel-beta-description"),
            ReleaseChannel::Alpha => fl!("instance-settings-tabs-general-update-channel-alpha-description"),
        };
        col = col.child(section(vec![
            title(&fl!("instance-settings-tabs-general-update-channel"), cx).into_any_element(),
            segmented(
                "update-channel",
                &[&fl!("instance-settings-tabs-general-update-channel-release"), &fl!("instance-settings-tabs-general-update-channel-beta"), &fl!("instance-settings-tabs-general-update-channel-alpha")],
                channel_index,
                {
                    let weak = weak.clone();
                    move |i, _, cx| {
                        let channel = [ReleaseChannel::Release, ReleaseChannel::Beta, ReleaseChannel::Alpha][i];
                        let _ = weak.update(cx, |this, cx| {
                            this.save(EditInstance { update_channel: Some(channel), ..Default::default() }, cx)
                        });
                    }
                },
                cx,
            ),
            para(&channel_desc, cx).into_any_element(),
        ]));
        let delete_id = self.id.clone();
        col = col.child(section(vec![
            title(&fl!("instance-settings-tabs-general-delete"), cx).into_any_element(),
            div()
                .flex()
                .child(
                    Button::new("delete-instance")
                        .label(if self.deleting { fl!("instance-settings-tabs-general-deleting-button") } else { fl!("instance-settings-tabs-general-delete") })
                        .icon("trash")
                        .kind(ButtonKind::Colored(ButtonColor::Red))
                        .disabled(self.deleting)
                        .on_click(move |_, window, cx| crate::pages::home::confirm_delete(&delete_id, window, cx)),
                )
                .into_any_element(),
            para(
                &fl!("instance-settings-tabs-general-delete-description"),
                cx,
            )
            .into_any_element(),
        ]));
        let _ = t;
        div().flex().items_start().child(col).child(picker.ml(px(40.))).into_any_element()
    }

    /// Loads the Minecraft version list and the current loader's manifest for the edit form.
    fn load_versions(&mut self, cx: &mut Context<Self>) {
        if self.game_versions.is_none() {
            let task = crate::backend::run(async move { theseus::metadata::get_minecraft_versions().await });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                this.update(cx, |this, cx| {
                    match result {
                        Ok(manifest) => {
                            this.game_versions = Some(
                                manifest
                                    .versions
                                    .into_iter()
                                    .filter(|v| v.ty == minecraft_meta_manifest::minecraft::VersionType::Release)
                                    .map(|v| v.id.0)
                                    .collect(),
                            )
                        }
                        Err(error) => tracing::warn!("couldn't load Minecraft versions: {error:#}"),
                    }
                    cx.notify();
                })
            })
            .detach();
        }
        let loader = self
            .install_edit
            .as_ref()
            .map(|e| e.loader)
            .or_else(|| self.meta(cx).map(|m| m.applied_content_set.loader));
        if let Some(loader) = loader {
            self.load_manifest(loader, cx);
        }
    }

    fn load_manifest(&mut self, loader: ModLoader, cx: &mut Context<Self>) {
        let key = loader.as_meta_str();
        if loader == ModLoader::Vanilla || self.loader_manifests.contains_key(key) {
            return;
        }
        let task = crate::backend::run(async move { theseus::metadata::get_loader_versions(key).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(manifest) => {
                        this.loader_manifests.insert(key, manifest);
                    }
                    Err(error) => tracing::warn!("couldn't load {key} versions: {error:#}"),
                }
                this.fix_loader_version();
                cx.notify();
            })
        })
        .detach();
    }

    /// The game versions offered for `loader`: releases that the loader supports.
    fn versions_for(&self, loader: ModLoader) -> Vec<String> {
        let all = self.game_versions.clone().unwrap_or_default();
        if loader == ModLoader::Vanilla {
            return all;
        }
        let Some(manifest) = self.loader_manifests.get(loader.as_meta_str()) else { return Vec::new() };
        all.into_iter()
            .filter(|v| manifest.game_versions.iter().any(|g| &g.id == v))
            .collect()
    }

    /// Keeps the form's loader version valid for its loader and game version.
    fn fix_loader_version(&mut self) {
        let Some(edit) = self.install_edit.as_ref() else { return };
        let (loader, game) = (edit.loader, edit.game_version.clone());
        let options = match (self.loader_manifests.get(loader.as_meta_str()), game.as_deref()) {
            (Some(manifest), Some(game)) => loader_versions(manifest, game),
            _ => Vec::new(),
        };
        let edit = self.install_edit.as_mut().unwrap();
        if loader == ModLoader::Vanilla {
            edit.loader_version = None;
        } else if !edit.loader_version.as_ref().is_some_and(|v| options.contains(v)) {
            edit.loader_version = options.first().cloned();
        }
    }

    fn save_installation(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.install_edit.as_mut() else { return };
        edit.saving = true;
        let patch = EditInstance {
            content_set_patch: Some(AppliedContentSetPatch {
                game_version: edit.game_version.clone(),
                loader: Some(edit.loader),
                loader_version: Some(edit.loader_version.clone()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            theseus::instance::edit(&id, patch).await?;
            theseus::install::install_existing_instance(id, true).await?;
            Ok::<_, anyhow::Error>(())
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.install_edit = None,
                    Err(error) => {
                        if let Some(edit) = this.install_edit.as_mut() {
                            edit.saving = false;
                        }
                        super::show_error(&fl!("labrys-instance-settings-couldnt-change-the-installation"), &error, cx);
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn info_row(label: &str, value: String, cx: &App) -> AnyElement {
        let t = cx.theme();
        div()
            .flex()
            .justify_between()
            .gap(px(16.))
            .line_height(px(18.))
            .child(div().text_color(t.base).child(label.to_string()))
            .child(div().text_color(t.contrast).font_weight(FontWeight::SEMIBOLD).child(value))
            .into_any_element()
    }

    fn installation(&mut self, meta: &InstanceMetadata, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let set = &meta.applied_content_set;
        let linked = !matches!(meta.link, InstanceLink::Unmanaged);
        let locked = meta.content_locked || self.store.read(cx).active_job(&self.id).is_some();
        let mut col = div().flex().flex_col().gap(px(24.));

        if let Some(edit) = self.install_edit.as_ref() {
            let loader = edit.loader;
            let versions = self.versions_for(loader);
            let game_index = edit.game_version.as_ref().and_then(|g| versions.iter().position(|v| v == g));
            let loader_options = match (self.loader_manifests.get(loader.as_meta_str()), edit.game_version.as_deref()) {
                (Some(manifest), Some(game)) => loader_versions(manifest, game),
                _ => Vec::new(),
            };
            let loader_index = edit.loader_version.as_ref().and_then(|l| loader_options.iter().position(|v| v == l));
            let saving = edit.saving;
            let weak = cx.weak_entity();
            let platform = segmented(
                "edit-platform",
                &[&fl!("app-instance-worlds-filter-vanilla"), &fl!("instance-icon-editor-symbol-fabric"), &fl!("instance-icon-editor-symbol-forge"), &fl!("instance-icon-editor-symbol-neoforge"), &fl!("instance-icon-editor-symbol-quilt")],
                LOADERS.iter().position(|l| *l == loader).unwrap_or(0),
                {
                    let weak = weak.clone();
                    move |i, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            let loader = LOADERS[i];
                            if let Some(edit) = this.install_edit.as_mut() {
                                edit.loader = loader;
                            }
                            this.load_manifest(loader, cx);
                            let versions = this.versions_for(loader);
                            if let Some(edit) = this.install_edit.as_mut()
                                && !edit.game_version.as_ref().is_some_and(|g| versions.contains(g))
                                && !versions.is_empty()
                            {
                                edit.game_version = versions.first().cloned();
                            }
                            this.fix_loader_version();
                            cx.notify();
                        });
                    }
                },
                cx,
            );
            let game_dropdown = {
                let weak = weak.clone();
                let options: Vec<SharedString> = versions.iter().map(|v| v.clone().into()).collect();
                Dropdown::new("edit-game-version", options, game_index)
                    .placeholder(fl!("instances-content-install-game-version-placeholder"))
                    .width(px(448.))
                    .on_select(move |i, _, cx| {
                        let version = versions.get(i).cloned();
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(edit) = this.install_edit.as_mut() {
                                edit.game_version = version;
                            }
                            this.fix_loader_version();
                            cx.notify();
                        });
                    })
            };
            let label = |text: &str, control: AnyElement| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(text.to_string()))
                    .child(control)
            };
            let mut form = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(16.))
                .rounded(px(20.))
                .border_1()
                .border_color(t.surface_5)
                .child(label(&fl!("label-platform"), platform))
                .child(label(&fl!("content-diff-modal-game-version-updated"), game_dropdown.into_any_element()));
            if loader != ModLoader::Vanilla {
                let weak = weak.clone();
                let options: Vec<SharedString> = loader_options.iter().map(|v| v.clone().into()).collect();
                let list = loader_options.clone();
                form = form.child(label(
                    &fl!("installation-settings-loader-version", loader = loader.display_name().to_string()),
                    Dropdown::new("edit-loader-version", options, loader_index)
                        .placeholder(fl!("creation-flow-modal-custom-setup-loader-version-placeholder"))
                        .width(px(448.))
                        .on_select(move |i, _, cx| {
                            let version = list.get(i).cloned();
                            let _ = weak.update(cx, |this, cx| {
                                if let Some(edit) = this.install_edit.as_mut() {
                                    edit.loader_version = version;
                                }
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                ));
            }
            let changed = edit.loader != set.loader
                || edit.game_version.as_deref() != Some(set.game_version.as_str())
                || (loader != ModLoader::Vanilla && edit.loader_version != set.loader_version);
            let can_save =
                changed && edit.game_version.is_some() && (loader == ModLoader::Vanilla || edit.loader_version.is_some());
            form = form.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        Button::new("install-save")
                            .label(if saving { fl!("app-skins-modal-saving-tooltip") } else { fl!("sharing-invite-players-modal-save-button") })
                            .icon("save")
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .disabled(saving || !can_save)
                            .on_click(cx.listener(|this, _, _, cx| this.save_installation(cx))),
                    )
                    .child(Button::new("install-cancel").label(fl!("app-library-group-create-cancel")).icon("x").kind(ButtonKind::Outlined(None)).disabled(saving).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.install_edit = None;
                            cx.notify();
                        }),
                    )),
            );
            col = col.child(
                div().flex().flex_col().gap(px(10.)).child(title(&fl!("installation-settings-edit-installation-title"), cx)).child(form),
            );
        } else {
            let mut rows = vec![
                Self::info_row(&fl!("label-platform"), set.loader.display_name().to_string(), cx),
                Self::info_row(&fl!("content-diff-modal-game-version-updated"), set.game_version.clone(), cx),
            ];
            if set.loader != ModLoader::Vanilla {
                rows.push(Self::info_row(
                    &fl!("installation-settings-loader-version", loader = set.loader.display_name().to_string()),
                    set.loader_version.clone().unwrap_or_else(|| fl!("content-diff-modal-unknown-project").into()),
                    cx,
                ));
            }
            let card = div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .p(px(16.))
                .rounded(px(20.))
                .bg(t.surface_3)
                .border_1()
                .border_color(t.surface_5)
                .children(rows);
            let mut info = div().flex().flex_col().gap(px(10.)).child(title(&fl!("label-installation-info"), cx)).child(card);
            if !linked {
                info = info
                    .child(
                        div().flex().gap(px(8.)).child(
                            Button::new("install-edit")
                                .label(fl!("app-instance-action-edit"))
                                .icon("pencil")
                                .kind(ButtonKind::Colored(ButtonColor::Orange))
                                .disabled(locked)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let Some(meta) = this.meta(cx).cloned() else { return };
                                    let set = meta.applied_content_set;
                                    this.install_edit = Some(InstallEdit {
                                        loader: set.loader,
                                        game_version: Some(set.game_version),
                                        loader_version: set.loader_version,
                                        saving: false,
                                    });
                                    this.load_versions(cx);
                                    cx.notify();
                                })),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(div().mt(px(2.)).child(icon_sized("circle-alert", px(20.), t.orange)))
                            .child(div().flex_1().min_w_0().child(para(
                                &fl!("installation-settings-edit-warning-instance"),
                                cx,
                            ))),
                    );
            }
            col = col.child(info);
        }

        if set.loader == ModLoader::Vanilla {
            return col.into_any_element();
        }
        let repairing = self.store.read(cx).active_job(&self.id).is_some();
        let repair_id = self.id.clone();
        col = col.child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(title(&fl!("installation-settings-repair-instance-title"), cx))
                .child(
                    div().flex().child(
                        Button::new("repair")
                            .label(if repairing { fl!("button-repairing") } else { fl!("app-library-instance-repair") })
                            .icon("hammer")
                            .disabled(repairing || meta.quarantined)
                            .on_click(move |_, _, cx| {
                                let id = repair_id.clone();
                                let task = crate::backend::run(async move {
                                    theseus::install::install_existing_instance(id, true).await
                                });
                                cx.spawn(async move |cx| {
                                    if let Err(error) = task.await {
                                        cx.update(|cx| super::show_error(&fl!("labrys-instance-settings-couldnt-repair-the-instance"), &error, cx));
                                    }
                                })
                                .detach();
                            }),
                    ),
                )
                .child(para(
                    &fl!("installation-settings-repair-instance-description"),
                    cx,
                )),
        );
        col.into_any_element()
    }

    fn copy_content_list(&mut self, format: theseus::instance::ContentListFormat, cx: &mut Context<Self>) {
        self.copying_list = true;
        self.copied_list = false;
        cx.notify();
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            theseus::instance::get_content_list(&id, theseus::instance::ContentListOptions { format }).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.copying_list = false;
                match result {
                    Ok(text) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        this.copied_list = true;
                    }
                    Err(error) => super::show_error(&fl!("labrys-instance-settings-couldnt-copy-the-content-list"), &error, cx),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn export_debug_info(&mut self, cx: &mut Context<Self>) {
        let name = self.meta(cx).map(|m| m.instance.name.clone()).unwrap_or_default();
        let dir = dirs_download().unwrap_or_else(std::env::temp_dir);
        let receiver = cx.prompt_for_new_path(&dir, Some(&fl!("labrys-instance-settings-debug-info-filename", name = name.clone())));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = receiver.await else { return Ok(()) };
            this.update(cx, |this, cx| {
                this.exporting_debug = true;
                cx.notify();
            })?;
            let id = this.read_with(cx, |this, _| this.id.clone())?;
            let result = crate::backend::run(async move {
                theseus::debug_info::export_instance_debug_info(
                    &id,
                    path,
                    tokio_util::sync::CancellationToken::new(),
                    |_| {},
                )
                .await
            })
            .await;
            this.update(cx, |this, cx| {
                this.exporting_debug = false;
                if let Err(error) = result {
                    super::show_error(&fl!("labrys-instance-settings-couldnt-export-debug-info"), &error, cx);
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn troubleshooting(&mut self, cx: &mut Context<Self>) -> AnyElement {
        use theseus::instance::ContentListFormat;
        let t = cx.theme().clone();
        let weak = cx.weak_entity();
        let copy_icon = if self.copied_list { "check" } else { "copy" };
        let split = div().flex().child(super::split_button(
            Button::new("copy-content-list")
                .label(fl!("instance-settings-tabs-troubleshooting-content-list-copy"))
                .icon(copy_icon)
                .disabled(self.copying_list)
                .on_click(cx.listener(|this, _, _, cx| this.copy_content_list(ContentListFormat::Detailed, cx))),
            Button::new("content-list-formats")
                .icon("chevron-down")
                .tooltip(fl!("instance-settings-tabs-troubleshooting-content-list-more-options"))
                .disabled(self.copying_list)
                .on_click(move |event: &ClickEvent, _, cx| {
                    let item = |label: &str, format: ContentListFormat| {
                        let weak = weak.clone();
                        MenuItem::new(label.to_string(), move |_, cx| {
                            let _ = weak.update(cx, |this, cx| this.copy_content_list(format, cx));
                        })
                    };
                    open_menu(
                        event.position(),
                        gpui::Anchor::TopLeft,
                        vec![
                            item(&fl!("instance-settings-tabs-troubleshooting-content-list-project-names"), ContentListFormat::Names),
                            item(&fl!("instance-settings-tabs-troubleshooting-content-list-file-names"), ContentListFormat::FileNames),
                            item(&fl!("instance-settings-tabs-troubleshooting-content-list-project-links"), ContentListFormat::Urls),
                            item(&fl!("instance-settings-tabs-troubleshooting-content-list-markdown-links"), ContentListFormat::Markdown),
                        ],
                        cx,
                    );
                }),
        ));
        let _ = t;
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(title(&fl!("instance-settings-tabs-troubleshooting-content-list-title"), cx))
                    .child(split)
                    .child(description(
                        &fl!("instance-settings-tabs-troubleshooting-content-list-description"),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(title(&fl!("app-settings-resource-management-debug-info-title"), cx))
                    .child(
                        div().flex().child(
                            Button::new("export-debug")
                                .label(fl!("app-settings-resource-management-debug-info-export"))
                                .icon(if self.exporting_debug { "spinner" } else { "download" })
                                .disabled(self.exporting_debug)
                                .on_click(cx.listener(|this, _, _, cx| this.export_debug_info(cx))),
                        ),
                    )
                    .child(description(&fl!("instance-settings-tabs-troubleshooting-debug-info-description"), cx)),
            )
            .into_any_element()
    }
}

fn dirs_download() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Downloads")).filter(|p| p.is_dir())
}

impl InstanceSettings {
    fn update_sandbox(&mut self, f: impl FnOnce(&mut SandboxSettings), cx: &mut Context<Self>) {
        f(&mut self.sandbox);
        self.pinned.insert(Group::Sandbox);
        self.commit(Group::Sandbox, cx);
        cx.notify();
    }

    fn sandboxing(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let s = self.sandbox.clone();
        let sandboxed = s.mode != SandboxMode::Never;
        let weak = cx.weak_entity();
        let toggle = |id: &'static str, label: &str, desc: &str, on: bool, f: fn(&mut SandboxSettings)| {
            let weak = weak.clone();
            toggle_row(
                id,
                label,
                desc,
                on,
                false,
                move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| this.update_sandbox(f, cx));
                },
                cx,
            )
        };
        let admonition = div()
            .flex()
            .items_start()
            .gap(px(8.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(t.blue)
            .bg(t.blue_bg)
            .child(div().mt(px(2.)).child(icon_sized("info", px(20.), t.blue)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(px(24.))
                    .text_color(t.contrast)
                    .child(
                        fl!("labrys-instance-settings-the-sandbox-isolates-minecraft-limiting-mods"),
                    )
                    .child(
                        div()
                            .id("sandbox-learn-more")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.blue)
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .on_click(|_, _, _| {
                                let _ = open::that_detached(
                                    "https://support.modrinth.com/en/articles/18689688-understanding-sandboxing",
                                );
                            })
                            .child(fl!("unknown-file-sandbox-notice-learn-more"))
                            .child(icon_sized("external", px(16.), t.blue)),
                    ),
            );
        // Turning the sandbox off asks for confirmation first (`DisableSandboxModal`).
        let mode_weak = cx.weak_entity();
        let mode = toggle_row(
            "sandbox-mode",
            &fl!("app-settings-sandbox-instance-title"),
            &fl!("app-settings-sandbox-instance-description"),
            sandboxed,
            false,
            move |_, _, cx| {
                if sandboxed {
                    let settings = mode_weak.clone();
                    open_modal(cx.new(|_| DisableSandboxModal { settings, acknowledged: [false; 3] }), cx);
                } else {
                    let _ = mode_weak.update(cx, |this, cx| this.update_sandbox(|s| s.mode = SandboxMode::Always, cx));
                }
            },
            cx,
        );

        let mut paths = div().flex().flex_col().gap(px(8.));
        for (i, path) in s.extra_paths.iter().enumerate() {
            paths = paths.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(12.))
                            .bg(t.surface_4)
                            .text_color(t.base)
                            .child(path.clone()),
                    )
                    .child(Button::icon_button(("sandbox-path-remove", i), "x", &fl!("app-synced-content-desync-remove")).on_click(cx.listener(
                        move |this, _, _, cx| this.update_sandbox(|s| { s.extra_paths.remove(i); }, cx),
                    ))),
            );
        }
        let can_add = !self.extra_path.read(cx).text().trim().is_empty();
        let add_row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().child(InputFrame::new(&self.extra_path).medium()))
            .child(
                Button::icon_button("sandbox-browse", "folder-search", &fl!("app-settings-sandbox-folders-browse"))
                    .size(crate::ui::ButtonSize::Lg)
                    .on_click(cx.listener(|_, _, _, cx| {
                        let receiver = cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: Some(fl!("app-settings-sandbox-folders-browse").into()),
                        });
                        cx.spawn(async move |this, cx| {
                            let Ok(Ok(Some(paths))) = receiver.await else { return Ok(()) };
                            let Some(path) = paths.into_iter().next() else { return Ok(()) };
                            this.update(cx, |this, cx| {
                                let input = this.extra_path.clone();
                                this.set_input(&input, path.to_string_lossy().to_string(), cx);
                                cx.notify();
                            })
                        })
                        .detach();
                    })),
            )
            .child(
                Button::new("sandbox-add")
                    .label(fl!("app-library-group-instance-add"))
                    .icon("plus")
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .size(crate::ui::ButtonSize::Lg)
                    .disabled(!can_add)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let path = this.extra_path.read(cx).text().trim().to_string();
                        if path.is_empty() {
                            return;
                        }
                        let input = this.extra_path.clone();
                        this.set_input(&input, String::new(), cx);
                        this.update_sandbox(|s| s.extra_paths.push(path), cx);
                    })),
            );
        let folders = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div().flex().flex_col().gap(px(4.)).child(title(&fl!("app-settings-sandbox-folders"), cx)).child(para(
                    &fl!("app-settings-sandbox-folders-description"),
                    cx,
                )),
            )
            .child(add_row)
            .child(paths);
        let permissions = div()
            .pt(px(24.))
            .border_t_1()
            .border_color(t.surface_5)
            .child(
                div()
                    .id("sandbox-permissions")
                    .when(!sandboxed, |el| el.opacity(0.6).block_mouse_except_scroll())
                    .child(
                        div()
                            .text_size(px(20.))
                            .line_height(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .child(fl!("app-settings-sandbox-settings-title")),
                    )
                    .child(
                        div()
                            .mt(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(24.))
                            .child(toggle(
                                "sandbox-network",
                                &fl!("app-settings-sandbox-network"),
                                &fl!("app-settings-sandbox-network-description"),
                                s.allow_network,
                                |s| s.allow_network = !s.allow_network,
                            ))
                            .child(toggle(
                                "sandbox-downloads",
                                &fl!("app-settings-sandbox-downloads"),
                                &fl!("app-settings-sandbox-downloads-description"),
                                s.allow_downloads,
                                |s| s.allow_downloads = !s.allow_downloads,
                            ))
                            .child(toggle(
                                "sandbox-documents",
                                &fl!("app-settings-sandbox-documents"),
                                &fl!("app-settings-sandbox-documents-description"),
                                s.allow_documents,
                                |s| s.allow_documents = !s.allow_documents,
                            ))
                            .child(folders),
                    ),
            );
        let fields = vec![
            div().flex().flex_col().gap(px(16.)).child(admonition).child(mode).into_any_element(),
            permissions.into_any_element(),
        ];
        self.sourced(Group::Sandbox, &fl!("instance-settings-tabs-sandbox-settings-heading"), px(24.), fields, cx)
    }

    fn set_memory(&mut self, mb: u32, cx: &mut Context<Self>) {
        let max = self.max_memory_mb.max(512);
        let mb = (512 + ((mb.saturating_sub(512) as f32 / 64.).round() as u32) * 64).clamp(512, max);
        if mb == self.memory_mb {
            return;
        }
        self.memory_mb = mb;
        let input = self.memory_input.clone();
        self.set_input(&input, mb.to_string(), cx);
        self.schedule(Group::Java, cx);
        cx.notify();
    }

    /// `MemorySlider`: "512 MB", a track up to the system memory, "<max> GB", and a number input.
    fn memory_slider(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let max = self.max_memory_mb.max(513);
        let fraction = ((self.memory_mb.saturating_sub(512)) as f32 / (max - 512) as f32).clamp(0., 1.);
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let value_at = {
            let bounds = bounds.clone();
            move |x: Pixels| {
                let b = bounds.get();
                let f = ((x - b.origin.x) / b.size.width.max(px(1.))).clamp(0., 1.);
                512 + (f * (max - 512) as f32) as u32
            }
        };
        let down = value_at.clone();
        let track = div()
            .id("memory-slider")
            .relative()
            .flex_1()
            .h(px(24.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child({
                let bounds = bounds.clone();
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full()
            })
            .child(
                div()
                    .w_full()
                    .h(px(6.))
                    .rounded_full()
                    .bg(t.surface_5)
                    .child(div().h_full().w(gpui::relative(fraction)).rounded_full().bg(t.brand)),
            )
            .child(
                div()
                    .absolute()
                    .left(gpui::relative(fraction))
                    .ml(px(-9.))
                    .size(px(18.))
                    .rounded_full()
                    .bg(t.brand),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| this.set_memory(down(e.position.x), cx)),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    this.set_memory(value_at(e.position.x), cx);
                }
            }));
        div()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(div().flex_none().whitespace_nowrap().text_color(t.secondary).child(fl!("labrys-instance-settings-512-mb")))
            .child(track)
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_color(t.secondary)
                    .child(format!("{:.1} GB", self.max_memory_mb as f32 / 1024.)),
            )
            // `Slider.vue`'s value field: `--value-chars` ch wide (the longer of min and max), not clearable.
            .child(
                div()
                    .flex_none()
                    .w(px(max.to_string().len().max(3) as f32 * 9.) + px(34.))
                    .child(InputFrame::new(&self.memory_input).medium().clearable(false)),
            )
            .into_any_element()
    }

    /// The path launches use: the instance's override, else the app's Java for the recommended version.
    fn effective_java(&self, cx: &App) -> Option<String> {
        let typed = self.java_path.read(cx).text().trim().to_string();
        if typed.is_empty() { self.default_java.clone() } else { Some(typed) }
    }

    fn check_java(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.effective_java(cx) else {
            self.java_valid = None;
            return;
        };
        let task = crate::backend::run(async move { Ok(theseus::jre::check_jre(PathBuf::from(path)).await.is_ok()) });
        cx.spawn(async move |this, cx| {
            let valid = task.await.unwrap_or(false);
            this.update(cx, |this, cx| {
                this.java_valid = Some(valid);
                cx.notify();
            })
        })
        .detach();
    }

    fn set_java_path(&mut self, path: String, cx: &mut Context<Self>) {
        let input = self.java_path.clone();
        input.update(cx, |input, cx| input.set_text(path, cx));
    }

    /// "Detect": lists the installed Java runtimes of the recommended version to pick from.
    fn detect_java(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let version = self.recommended_java;
        let task = crate::backend::run(async move { theseus::jre::find_filtered_jres(version).await });
        cx.spawn(async move |this, cx| {
            let jres = task.await.unwrap_or_default();
            this.update(cx, |_, cx| {
                let weak = cx.weak_entity();
                let mut items: Vec<MenuItem> = jres
                    .into_iter()
                    .map(|jre| {
                        let weak = weak.clone();
                        let path = jre.path.clone();
                        MenuItem::new(format!("Java {} — {}", jre.version, jre.path), move |_, cx| {
                            let path = path.clone();
                            let _ = weak.update(cx, |this, cx| this.set_java_path(path, cx));
                        })
                    })
                    .collect();
                if items.is_empty() {
                    items.push(MenuItem::new(fl!("labrys-instance-settings-no-java-installations-found"), |_, _| {}).disabled(true));
                }
                open_menu(position, gpui::Anchor::TopRight, items, cx);
            })
        })
        .detach();
    }

    fn java_menu(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let mut items = vec![MenuItem::new(fl!("app-java-selector-browse"), {
            let weak = weak.clone();
            move |_, cx| {
                let receiver = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(fl!("labrys-instance-settings-select-java").into()),
                });
                let weak = weak.clone();
                cx.spawn(async move |cx| {
                    let Ok(Ok(Some(paths))) = receiver.await else { return };
                    let Some(path) = paths.into_iter().next() else { return };
                    let _ = weak.update(cx, |this, cx| this.set_java_path(path.to_string_lossy().to_string(), cx));
                })
                .detach();
            }
        })
        .icon("folder-search")];
        if let Some(version) = self.recommended_java {
            items.push(
                MenuItem::new(fl!("app-java-selector-install-java", version = version), move |_, cx| {
                    let weak = weak.clone();
                    let task = crate::backend::run(async move { theseus::jre::auto_install_java(version).await });
                    cx.spawn(async move |cx| match task.await {
                        Ok(path) => {
                            let _ = weak.update(cx, |this, cx| this.set_java_path(path.to_string_lossy().to_string(), cx));
                        }
                        Err(error) => cx.update(|cx| super::show_error(&fl!("labrys-instance-settings-couldnt-install-java"), &error, cx)),
                    })
                    .detach();
                })
                .icon("download"),
            );
        }
        open_menu(position, gpui::Anchor::TopRight, items, cx);
    }

    fn java(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let mut install = div().flex().flex_col().gap(px(10.)).child(
            div().flex().flex_col().gap(px(4.)).child(title(&fl!("instance-settings-tabs-java-java-installation"), cx)).when_some(
                self.recommended_java,
                |el, version| {
                    el.child(description(
                        &fl!("instance-settings-tabs-java-recommended-java-version", version = version),
                        cx,
                    ))
                },
            ),
        );
        let status = match self.java_valid {
            Some(true) => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_color(t.green)
                .child(icon_sized("check-circle", px(16.), t.green))
                .child(fl!("app-java-selector-valid"))
                .into_any_element(),
            Some(false) => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_color(t.red)
                .child(icon_sized("x-circle", px(16.), t.red))
                .child(fl!("app-java-selector-invalid"))
                .into_any_element(),
            None => div().into_any_element(),
        };
        install = install.child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .p(px(16.))
                .rounded(px(16.))
                .border_1()
                .border_color(t.surface_5)
                .child(InputFrame::new(&self.java_path).medium())
                .child(
                    div().flex().items_center().justify_between().child(status).child(super::split_button(
                        Button::new("java-detect")
                            .label(fl!("app-java-selector-detect"))
                            .icon("search")
                            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                                this.detect_java(event.position(), cx)
                            })),
                        Button::new("java-more")
                            .icon("chevron-down")
                            .tooltip(fl!("app-behavior-settings-hidden-instances-more-options"))
                            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| this.java_menu(event.position(), cx))),
                    )),
                ),
        );
        let fields = vec![
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(title(&fl!("app-settings-default-instance-options-memory-allocation-title"), cx))
                .child(self.memory_slider(cx))
                .into_any_element(),
            install.into_any_element(),
            field(&fl!("app-settings-default-instance-options-java-arguments-title"), None, InputFrame::new(&self.java_args).medium(), cx),
            field(&fl!("app-settings-default-instance-options-environment-variables-title"), None, InputFrame::new(&self.env_vars).medium(), cx),
        ];
        self.sourced(Group::Java, &fl!("instance-settings-tabs-java-settings-heading"), px(24.), fields, cx)
    }

    /// A label and description on the left, `control` on the right (`flex items-center justify-between`).
    fn setting_row(label: &str, desc: &str, control: impl IntoElement, cx: &App) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .min_w_0()
                    .child(title(label, cx))
                    .child(para(desc, cx)),
            )
            .child(control)
            .into_any_element()
    }

    fn window_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let fullscreen = self.fullscreen;
        let size_input = |input: &Entity<TextInput>| {
            div()
                .id(SharedString::from(format!("size-{}", input.entity_id())))
                .flex_none()
                .w(px(233.))
                .when(fullscreen, |el| el.opacity(0.5).block_mouse_except_scroll())
                .child(InputFrame::new(input))
        };
        let fields = vec![
            toggle_row(
                "window-fullscreen",
                &fl!("app-settings-game-options-setting-fullscreen-label"),
                &fl!("instance-settings-tabs-window-fullscreen-description"),
                fullscreen,
                false,
                cx.listener(|this, _, _, cx| {
                    this.fullscreen = !this.fullscreen;
                    this.pinned.insert(Group::Window);
                    this.commit(Group::Window, cx);
                    cx.notify();
                }),
                cx,
            ),
            Self::setting_row(&fl!("app-settings-default-instance-options-width-title"), &fl!("app-settings-default-instance-options-width-description"), size_input(&self.width), cx),
            Self::setting_row(&fl!("app-settings-default-instance-options-height-title"), &fl!("app-settings-default-instance-options-height-description"), size_input(&self.height), cx),
        ];
        self.sourced(Group::Window, &fl!("instance-settings-tabs-window-settings-heading"), px(24.), fields, cx)
    }

    fn hooks(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let vars = [
            fl!("instance-settings-tabs-hooks-variables-inst-name-description"),
            fl!("instance-settings-tabs-hooks-variables-inst-id-description"),
            fl!("instance-settings-tabs-hooks-variables-inst-dir-description"),
            fl!("instance-settings-tabs-hooks-variables-inst-mc-dir-description"),
            fl!("instance-settings-tabs-hooks-variables-inst-java-description"),
            fl!("instance-settings-tabs-hooks-variables-inst-java-args-description"),
        ];
        let hook = |label: &str, input: &Entity<TextInput>, desc: &str| {
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(title(label, cx))
                .child(InputFrame::new(input).medium())
                .child(description(desc, cx))
                .into_any_element()
        };
        let fields = vec![
            hook(&fl!("instance-settings-tabs-hooks-pre-launch"), &self.pre_launch, &fl!("instance-settings-tabs-hooks-pre-launch-description")),
            hook(&fl!("instance-settings-tabs-hooks-wrapper"), &self.wrapper, &fl!("instance-settings-tabs-hooks-wrapper-description")),
            hook(&fl!("instance-settings-tabs-hooks-post-exit"), &self.post_exit, &fl!("instance-settings-tabs-hooks-post-exit-description")),
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_color(t.base)
                .child(fl!("instance-settings-tabs-hooks-variables-description"))
                .child(
                    div().flex().flex_col().pl(px(24.)).children(vars.iter().map(|v| {
                        div()
                            .flex()
                            .gap(px(8.))
                            .line_height(px(18.))
                            .text_color(t.contrast)
                            .child("•")
                            .child(v.to_string())
                    })),
                )
                .into_any_element(),
        ];
        self.sourced(Group::Hooks, &fl!("instance-settings-tabs-hooks-settings-heading"), px(24.), fields, cx)
    }

    fn syncing(&mut self, meta: &InstanceMetadata, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, (option, label, desc, off_in_app)) in sync_rows().into_iter().enumerate() {
            if !option.is_available() {
                continue;
            }
            let global = self.global_sync.as_ref().is_none_or(|g| global_synced(g, option));
            let instance = instance_synced(&meta.synced_options, option);
            let on = global && instance;
            let id = self.id.clone();
            let name = meta.instance.name.clone();
            let row = toggle_row(
                ["sync-0", "sync-1", "sync-2", "sync-3", "sync-4", "sync-5", "sync-6"][i],
                &label,
                if global { &desc } else { &off_in_app },
                on,
                !global,
                move |_, _, cx| {
                    let enable = !instance;
                    if enable && option == InstanceSyncedOption::CreativeHotbars {
                        // `setSynced`: joining hotbars may need the user to pick a side.
                        check_hotbars(id.clone(), name.clone(), None, cx);
                    } else {
                        set_synced(id.clone(), vec![option], enable, None, cx);
                    }
                },
                cx,
            );
            rows.push(row);
        }
        let _ = t;
        self.sourced(Group::Sync, &fl!("instance-settings-tabs-synced-options-heading"), px(16.), rows, cx)
    }
}

/// Turns syncing on or off for `options` (in order), with the hotbar resolution if one was chosen.
fn set_synced(
    instance_id: String,
    options: Vec<InstanceSyncedOption>,
    enabled: bool,
    resolution: Option<theseus::instance::SyncedOptionJoinResolution>,
    cx: &mut App,
) {
    let task = crate::backend::run(async move {
        for option in options {
            let resolution = if option == InstanceSyncedOption::CreativeHotbars { resolution } else { None };
            theseus::instance::set_synced_option(&instance_id, option, enabled, resolution).await?;
        }
        Ok(())
    });
    cx.spawn(async move |cx| {
        if let Err(error) = task.await {
            cx.update(|cx| super::show_error(&fl!("labrys-instance-settings-couldnt-change-syncing"), &error, cx));
        }
    })
    .detach();
}

/// `hotbarsNeedResolution`: asks for the join preview, then either syncs right away, opens the
/// resync confirmation, or opens "Choose creative hotbars". `resync` holds the options of a resync.
fn check_hotbars(instance_id: String, name: String, resync: Option<Vec<InstanceSyncedOption>>, cx: &mut App) {
    let id = instance_id.clone();
    let task = crate::backend::run(async move {
        Ok(theseus::instance::get_synced_option_join_preview(&id, InstanceSyncedOption::CreativeHotbars).await?)
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(preview) if preview.action == theseus::instance::SyncedOptionJoinAction::RequiresResolution => {
                let modal = HotbarConflictModal { instance_id, name, resync };
                open_modal(cx.new(|_| modal), cx);
            }
            Ok(_) => match resync {
                Some(options) => {
                    let modal = ResyncModal { instance_id, options };
                    open_modal(cx.new(|_| modal), cx);
                }
                None => set_synced(instance_id, vec![InstanceSyncedOption::CreativeHotbars], true, None, cx),
            },
            Err(error) => super::show_error(&fl!("labrys-instance-settings-couldnt-change-syncing"), &error, cx),
        })
    })
    .detach();
}

/// The list name of a synced option, for the resync warning.
fn sync_list_name(option: InstanceSyncedOption) -> String {
    match option {
        InstanceSyncedOption::GameOptions => fl!("instance-settings-tabs-synced-options-list-game-settings"),
        InstanceSyncedOption::MultiplayerServers => fl!("instance-settings-tabs-synced-options-list-multiplayer-servers"),
        InstanceSyncedOption::ResourcePacks => fl!("instance-settings-tabs-synced-options-list-resource-packs"),
        InstanceSyncedOption::DataPacks => fl!("instance-settings-tabs-synced-options-list-data-packs"),
        InstanceSyncedOption::CommandHistory => fl!("instance-settings-tabs-synced-options-list-command-history"),
        InstanceSyncedOption::CreativeHotbars => fl!("instance-settings-tabs-synced-options-list-creative-hotbars"),
        InstanceSyncedOption::Screenshots => "screenshots".to_string(),
    }
}

/// "Resync this instance?"
struct ResyncModal {
    instance_id: String,
    options: Vec<InstanceSyncedOption>,
}

impl Render for ResyncModal {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let names: Vec<String> = self.options.iter().map(|o| sync_list_name(*o)).collect();
        let (id, options) = (self.instance_id.clone(), self.options.clone());
        crate::ui::ModalFrame::new(fl!("instance-settings-tabs-synced-options-resync-title"))
            .width(px(500.))
            .child(
                crate::ui::Admonition::new(crate::ui::AdmonitionKind::Warning)
                    .header(fl!("instance-settings-tabs-synced-options-resync-warning-header"))
                    .child(fl!("instance-settings-tabs-synced-options-resync-warning-body", list = crate::i18n::format_list(&names))),
            )
            .actions(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("resync-cancel")
                            .label(fl!("app-library-group-create-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("resync-confirm")
                            .label(fl!("instance-settings-tabs-synced-options-resync-button"))
                            .icon("rotate-clockwise")
                            .kind(ButtonKind::Colored(ButtonColor::Orange))
                            .on_click(move |_, _, cx| {
                                close_modal(cx);
                                set_synced(id.clone(), options.clone(), true, None, cx);
                            }),
                    ),
            )
    }
}

/// "Choose creative hotbars": the instance's and the synced hotbars differ.
struct HotbarConflictModal {
    instance_id: String,
    name: String,
    resync: Option<Vec<InstanceSyncedOption>>,
}

impl Render for HotbarConflictModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let resolve = |resolution: theseus::instance::SyncedOptionJoinResolution, id: String, resync: Option<Vec<InstanceSyncedOption>>| {
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                close_modal(cx);
                let options = resync.clone().unwrap_or_else(|| vec![InstanceSyncedOption::CreativeHotbars]);
                set_synced(id.clone(), options, true, Some(resolution), cx);
            }
        };
        crate::ui::ModalFrame::new(fl!("instance-settings-tabs-synced-options-hotbars-conflict-title"))
            .width(px(560.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .text_color(t.base)
                    .child(fl!("instance-settings-tabs-synced-options-hotbars-conflict-description", instance = self.name.to_string()))
                    .child(
                        div()
                            .text_color(t.secondary)
                            .child(fl!("instance-settings-tabs-synced-options-hotbars-conflict-backup-description")),
                    ),
            )
            .actions(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("hotbars-cancel")
                            .label(fl!("app-library-group-create-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("hotbars-use-instance")
                            .label(fl!("instance-settings-tabs-synced-options-hotbars-conflict-use-instance"))
                            .icon("edit")
                            .kind(ButtonKind::Colored(ButtonColor::Orange))
                            .on_click(resolve(
                                theseus::instance::SyncedOptionJoinResolution::UseInstance,
                                self.instance_id.clone(),
                                self.resync.clone(),
                            )),
                    )
                    .child(
                        Button::new("hotbars-use-synced")
                            .label(fl!("instance-settings-tabs-synced-options-hotbars-conflict-use-synced"))
                            .icon("rotate-counter-clockwise")
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .on_click(resolve(
                                theseus::instance::SyncedOptionJoinResolution::UseSynced,
                                self.instance_id.clone(),
                                self.resync.clone(),
                            )),
                    ),
            )
    }
}

/// `DisableSandboxModal`: every risk has to be acknowledged before the sandbox can be turned off.
struct DisableSandboxModal {
    settings: gpui::WeakEntity<InstanceSettings>,
    acknowledged: [bool; 3],
}

impl Render for DisableSandboxModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let risk_items: [(String, String); 3] = [
            (fl!("app-settings-sandbox-disable-risk-files-title"), fl!("app-settings-sandbox-disable-risk-files-description")),
            (fl!("app-settings-sandbox-disable-risk-passwords-title"), fl!("app-settings-sandbox-disable-risk-passwords-description")),
            (fl!("app-settings-sandbox-disable-risk-account-title"), fl!("app-settings-sandbox-disable-risk-account-description")),
        ];
        let mut risks = div().flex().flex_col().gap(px(10.)).child(
            div().font_weight(FontWeight::SEMIBOLD).line_height(px(24.)).text_color(t.contrast).child(fl!("app-settings-sandbox-disable-risks-title")),
        );
        for (i, (title, desc)) in risk_items.into_iter().enumerate() {
            let checked = self.acknowledged[i];
            risks = risks.child(
                div()
                    .id(("sandbox-risk", i))
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .p(px(12.))
                    .rounded(px(18.))
                    .border_1()
                    .border_color(t.surface_5)
                    .bg(t.surface_4)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.acknowledged[i] = !this.acknowledged[i];
                        cx.notify();
                    }))
                    .child(div().mt(px(2.)).child(Checkbox::new(("sandbox-risk-check", i), checked).on_click({
                        let weak = cx.weak_entity();
                        move |_, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.acknowledged[i] = !this.acknowledged[i];
                                cx.notify();
                            });
                        }
                    })))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).line_height(px(24.)).text_color(t.contrast).child(title))
                            .child(div().text_size(px(14.)).line_height(px(20.)).text_color(t.base).child(desc)),
                    ),
            );
        }
        let blue = t.blue;
        let all = self.acknowledged.iter().all(|a| *a);
        let settings = self.settings.clone();
        crate::ui::ModalFrame::new(fl!("app-settings-sandbox-disable-header"))
            .width(px(544.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(div().line_height(px(24.)).text_color(t.base).child(
                        fl!("app-settings-sandbox-disable-description"),
                    ))
                    .child(risks)
                    .child(div().line_height(px(24.)).text_color(t.base).child(crate::i18n::rich_text(
                        "sandbox-disable-help",
                        crate::i18n::rich(&fl!("app-settings-sandbox-disable-help")),
                        move |_| gpui::HighlightStyle { font_weight: Some(FontWeight::MEDIUM), color: Some(blue), ..Default::default() },
                        |tag, _, _| {
                            let _ = open::that_detached(match tag {
                                "article" => "https://support.modrinth.com/en/articles/18689688-understanding-sandboxing",
                                _ => "https://support.modrinth.com",
                            });
                        },
                    ))),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("sandbox-keep")
                            .label(fl!("app-library-group-create-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("sandbox-disable")
                            .label(fl!("app-settings-sandbox-disable-confirm"))
                            .icon("shield-off")
                            .kind(ButtonKind::Colored(ButtonColor::Red))
                            .disabled(!all)
                            .on_click(move |_, _, cx| {
                                close_modal(cx);
                                let _ = settings.update(cx, |this, cx| this.update_sandbox(|s| s.mode = SandboxMode::Never, cx));
                            }),
                    ),
            )
    }
}

/// The syncing rows in the original's order: option, label, description, "off in app settings" note.
fn sync_rows() -> [(InstanceSyncedOption, String, String, String); 6] {
    [
        (
            InstanceSyncedOption::GameOptions,
            fl!("app-settings-synced-options-game-settings-sync-title"),
            fl!("instance-settings-tabs-synced-options-sync-game-settings-description"),
            fl!("instance-settings-tabs-synced-options-game-settings-disabled-in-app"),
        ),
        (
            InstanceSyncedOption::MultiplayerServers,
            fl!("instance-settings-tabs-synced-options-sync-multiplayer-servers"),
            fl!("instance-settings-tabs-synced-options-sync-multiplayer-servers-description"),
            fl!("instance-settings-tabs-synced-options-multiplayer-servers-disabled-in-app"),
        ),
        (
            InstanceSyncedOption::ResourcePacks,
            fl!("instance-settings-tabs-synced-options-sync-resource-packs"),
            fl!("instance-settings-tabs-synced-options-sync-resource-packs-description"),
            fl!("instance-settings-synced-options-resource-packs-disabled"),
        ),
        (
            InstanceSyncedOption::DataPacks,
            fl!("instance-settings-tabs-synced-options-sync-data-packs"),
            fl!("instance-settings-tabs-synced-options-sync-data-packs-description"),
            fl!("instance-settings-synced-options-data-packs-disabled"),
        ),
        (
            InstanceSyncedOption::CommandHistory,
            fl!("instance-settings-tabs-synced-options-sync-command-history"),
            fl!("instance-settings-tabs-synced-options-sync-command-history-description"),
            fl!("instance-settings-tabs-synced-options-command-history-disabled-in-app"),
        ),
        (
            InstanceSyncedOption::CreativeHotbars,
            fl!("instance-settings-tabs-synced-options-sync-creative-hotbars"),
            fl!("instance-settings-tabs-synced-options-sync-creative-hotbars-description"),
            fl!("instance-settings-tabs-synced-options-creative-hotbars-disabled-in-app"),
        ),
    ]
}

fn global_synced(global: &theseus::instance::GlobalSyncedOptions, option: InstanceSyncedOption) -> bool {
    match option {
        InstanceSyncedOption::GameOptions => global.game_options,
        InstanceSyncedOption::CommandHistory => global.command_history,
        InstanceSyncedOption::MultiplayerServers => global.multiplayer_servers,
        InstanceSyncedOption::CreativeHotbars => global.creative_hotbars,
        InstanceSyncedOption::Screenshots => global.screenshots,
        InstanceSyncedOption::ResourcePacks => global.resource_packs,
        InstanceSyncedOption::DataPacks => global.data_packs,
    }
}

fn instance_synced(synced: &InstanceSyncedOptions, option: InstanceSyncedOption) -> bool {
    match option {
        InstanceSyncedOption::GameOptions => synced.game_options,
        InstanceSyncedOption::CommandHistory => synced.command_history,
        InstanceSyncedOption::MultiplayerServers => synced.multiplayer_servers,
        InstanceSyncedOption::CreativeHotbars => synced.creative_hotbars,
        InstanceSyncedOption::Screenshots => synced.screenshots,
        InstanceSyncedOption::ResourcePacks => synced.resource_packs,
        InstanceSyncedOption::DataPacks => synced.data_packs,
    }
}
