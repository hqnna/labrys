//! The app settings modal (`features/settings/app-settings-modal`): a `TabbedModal` with the
//! Display, Account, Instance defaults and System tabs. Telemetry, ads, Modrinth+, Hosting, the
//! updater and developer feature flags are left out.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Render, SharedString,
    Focusable as _, StatefulInteractiveElement, Styled, StyledImage as _, Subscription, Window, div, img, prelude::FluentBuilder as _, px,
};
use theseus::instance::GlobalSyncedOptions;
use theseus::prelude::{JavaVersion, SandboxMode, Settings, Theme as ThemeSetting};
use theseus::settings::StoreUsage;

use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::TooltipExt as _;
use crate::ui::{
    Admonition, AdmonitionKind, Button, ButtonColor, ButtonKind, ButtonSize, InputFrame, MenuItem,
    ModalFrame, ModalTab, Slider, SliderEvent, TabbedModal, TextInput, InputEvent, Toggle, close_modal,
    icon_sized, open_menu, open_modal,
};

mod account;
mod app_directory;
mod syncing;

pub fn open(_window: &mut Window, cx: &mut App) {
    let modal = cx.new(SettingsModal::new);
    open_modal(modal, cx);
}

/// `showProfile`: opens the modal on its Profile tab.
pub fn open_profile(_window: &mut Window, cx: &mut App) {
    let modal = cx.new(|cx| {
        let mut modal = SettingsModal::new(cx);
        modal.tab = tabs().iter().position(|(tab, ..)| *tab == Tab::Profile).unwrap_or(0);
        modal
    });
    open_modal(modal, cx);
}

/// Sets the UI theme for a saved theme setting and redraws every window.
pub fn apply_theme(setting: &ThemeSetting, cx: &mut App) {
    let theme = match setting {
        ThemeSetting::System => match cx.window_appearance() {
            gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight => Theme::light(),
            _ => Theme::dark(),
        },
        other => Theme::from_setting(other),
    };
    cx.set_global(theme);
    cx.refresh_windows();
}

const JAVA_MAJORS: [u32; 4] = [25, 21, 17, 8];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Appearance,
    Features,
    Behavior,
    Language,
    Profile,
    Social,
    Privacy,
    Sandboxing,
    JavaMemory,
    Window,
    LaunchHooks,
    Syncing,
    Resources,
    Troubleshooting,
}

fn tabs() -> [(Tab, String, &'static str, String); 14] {
    [
        (Tab::Appearance, fl!("app-settings-tabs-appearance"), "paintbrush", fl!("settings-sidebar-label-display")),
        (Tab::Features, fl!("app-settings-tabs-features"), "light-bulb", fl!("settings-sidebar-label-display")),
        (Tab::Behavior, fl!("app-settings-tabs-behavior"), "settings-2", fl!("settings-sidebar-label-display")),
        (Tab::Language, fl!("app-settings-tabs-language"), "languages", fl!("settings-sidebar-label-display")),
        (Tab::Profile, fl!("settings-profile-navigation-title"), "user", fl!("settings-sidebar-label-account")),
        (Tab::Social, fl!("settings-social-title"), "heart-handshake", fl!("settings-sidebar-label-account")),
        (Tab::Privacy, fl!("app-settings-tabs-privacy"), "eye-off", fl!("settings-sidebar-label-account")),
        (Tab::Sandboxing, fl!("app-settings-tabs-sandbox"), "shield", fl!("app-settings-sidebar-label-instance-defaults")),
        (Tab::JavaMemory, fl!("app-settings-tabs-java-and-memory"), "coffee", fl!("app-settings-sidebar-label-instance-defaults")),
        (Tab::Window, fl!("app-settings-tabs-window"), "window", fl!("app-settings-sidebar-label-instance-defaults")),
        (Tab::LaunchHooks, fl!("app-settings-tabs-launch-hooks"), "code", fl!("app-settings-sidebar-label-instance-defaults")),
        (Tab::Syncing, fl!("app-settings-tabs-syncing"), "refresh-cw", fl!("app-settings-sidebar-label-instance-defaults")),
        (Tab::Resources, fl!("app-settings-tabs-resources"), "gauge", fl!("app-settings-sidebar-label-system")),
        (Tab::Troubleshooting, fl!("app-settings-tabs-troubleshooting"), "wrench", fl!("app-settings-sidebar-label-system")),
    ]
}

/// Text fields bound to a settings value.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    Width,
    Height,
    JavaArgs,
    EnvVars,
    PreLaunch,
    Wrapper,
    PostExit,
    CacheLimit,
}

enum JavaStatus {
    Valid,
    Invalid,
}

pub struct SettingsModal {
    tab: usize,
    settings: Option<Settings>,
    fields: HashMap<Field, Entity<TextInput>>,
    /// Set while inputs are filled from loaded settings, so the writes aren't saved back.
    filling: bool,
    memory: Entity<Slider>,
    downloads: Entity<Slider>,
    writes: Entity<Slider>,
    folder_path: Entity<TextInput>,
    java: HashMap<u32, JavaVersion>,
    java_status: HashMap<u32, JavaStatus>,
    java_installing: HashSet<u32>,
    java_editing: Option<u32>,
    java_path_input: Entity<TextInput>,
    usage: Option<StoreUsage>,
    clearing: bool,
    notice: Option<SharedString>,
    app_directory: Option<Entity<app_directory::AppDirectory>>,
    synced: Option<GlobalSyncedOptions>,
    sandbox_unavailable: Option<String>,
    exporting: bool,
    /// The Profile and Social tabs while shown; dropped when another tab is picked.
    profile: Option<Entity<account::ProfileSettings>>,
    social: Option<Entity<account::SocialSettings>>,
    /// The Syncing tab, kept while the modal is open.
    syncing: Option<Entity<syncing::SyncingSettings>>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsModal {
    fn new(cx: &mut Context<Self>) -> Self {
        let numeric = |c: char| c.is_ascii_digit();
        let mut fields = HashMap::new();
        let mut subscriptions = Vec::new();
        for (field, placeholder, digits) in [
            (Field::Width, fl!("app-settings-default-instance-options-width-placeholder"), true),
            (Field::Height, fl!("app-settings-default-instance-options-height-placeholder"), true),
            (Field::JavaArgs, fl!("app-settings-default-instance-options-java-arguments-placeholder"), false),
            (Field::EnvVars, fl!("app-settings-default-instance-options-environment-variables-placeholder"), false),
            (Field::PreLaunch, fl!("app-settings-default-instance-options-pre-launch-hook-placeholder"), false),
            (Field::Wrapper, fl!("app-settings-default-instance-options-wrapper-hook-placeholder"), false),
            (Field::PostExit, fl!("app-settings-default-instance-options-post-exit-hook-placeholder"), false),
            (Field::CacheLimit, String::new(), true),
        ] {
            let input = cx.new(|cx| {
                let input = TextInput::new(placeholder, cx);
                if digits { input.with_filter(numeric) } else { input }
            });
            subscriptions.push(cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Changed) && !this.filling {
                    let text = input.read(cx).text().to_string();
                    this.field_changed(field, text, cx);
                }
            }));
            fields.insert(field, input);
        }

        let memory = cx.new(|cx| {
            let snaps = (0..8).map(|n| 2048_i64 << n).collect();
            Slider::new(512, 16384, 64, 2048, cx).snap_points(snaps, 512).unit("MB")
        });
        let downloads = cx.new(|cx| Slider::new(1, 10, 1, 10, cx).labels("1", "10"));
        let writes = cx.new(|cx| Slider::new(1, 50, 1, 10, cx).labels("1", "50"));
        subscriptions.push(cx.subscribe(&memory, |this, _, SliderEvent::Changed(v), cx| {
            let v = *v as u32;
            this.update(|s| s.memory.maximum = v, cx);
        }));
        subscriptions.push(cx.subscribe(&downloads, |this, _, SliderEvent::Changed(v), cx| {
            let v = *v as usize;
            this.update(|s| s.max_concurrent_downloads = v, cx);
        }));
        subscriptions.push(cx.subscribe(&writes, |this, _, SliderEvent::Changed(v), cx| {
            let v = *v as usize;
            this.update(|s| s.max_concurrent_writes = v, cx);
        }));

        let folder_path = cx.new(|cx| TextInput::new(fl!("app-settings-sandbox-folders-placeholder"), cx));
        subscriptions.push(cx.subscribe(&folder_path, |_, _, _: &InputEvent, cx| cx.notify()));
        let java_path_input = cx.new(|cx| TextInput::new("/path/to/java", cx));
        subscriptions.push(cx.subscribe(&java_path_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Submit)
                && let Some(major) = this.java_editing.take()
            {
                let path = input.read(cx).text().trim().to_string();
                if !path.is_empty() {
                    this.select_java_path(major, PathBuf::from(path), cx);
                }
                cx.notify();
            }
        }));

        let mut this = Self {
            tab: 0,
            settings: None,
            fields,
            filling: false,
            memory,
            downloads,
            writes,
            folder_path,
            java: HashMap::new(),
            java_status: HashMap::new(),
            java_installing: HashSet::new(),
            java_editing: None,
            java_path_input,
            usage: None,
            clearing: false,
            notice: None,
            app_directory: None,
            synced: None,
            sandbox_unavailable: None,
            exporting: false,
            profile: None,
            social: None,
            syncing: None,
            _subscriptions: subscriptions,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(async {
            let settings = theseus::settings::get().await?;
            let max_memory = theseus::jre::get_max_memory().await.unwrap_or(16 * 1024 * 1024);
            let synced = theseus::instance::get_global_synced_options().await.ok();
            let sandbox = theseus::settings::sandbox_unavailable_reason().await.ok().flatten();
            Ok((settings, max_memory, synced, sandbox))
        });
        cx.spawn(async move |this, cx| {
            let Ok((settings, max_memory, synced, sandbox)) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.synced = synced;
                this.sandbox_unavailable = sandbox;
                this.fill(&settings, (max_memory / 1024) as i64, cx);
                this.settings = Some(settings);
                cx.notify();
            });
        })
        .detach();
        self.load_java(cx);
        self.load_usage(cx);
    }

    fn fill(&mut self, s: &Settings, max_memory_mb: i64, cx: &mut Context<Self>) {
        self.filling = true;
        let values = [
            (Field::Width, s.game_resolution.0.to_string()),
            (Field::Height, s.game_resolution.1.to_string()),
            (Field::JavaArgs, s.extra_launch_args.join(" ")),
            (
                Field::EnvVars,
                s.custom_env_vars.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" "),
            ),
            (Field::PreLaunch, s.hooks.pre_launch.clone().unwrap_or_default()),
            (Field::Wrapper, s.hooks.wrapper.clone().unwrap_or_default()),
            (Field::PostExit, s.hooks.post_exit.clone().unwrap_or_default()),
        ];
        for (field, value) in values {
            self.fields[&field].update(cx, |input, cx| input.set_text(value, cx));
        }
        self.filling = false;
        let memory = s.memory.maximum as i64;
        self.memory.update(cx, |slider, cx| {
            slider.set_range(512, max_memory_mb.max(1024), cx);
            slider.set_value(memory, cx);
        });
        let downloads = s.max_concurrent_downloads as i64;
        let writes = s.max_concurrent_writes as i64;
        self.downloads.update(cx, |slider, cx| slider.set_value(downloads, cx));
        self.writes.update(cx, |slider, cx| slider.set_value(writes, cx));
    }

    fn load_java(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(async {
            let versions = theseus::jre::get_java_versions().await?;
            let mut out = Vec::new();
            for (major, version) in versions.into_iter() {
                let valid = theseus::jre::test_jre(PathBuf::from(&version.path), major).await.unwrap_or(false);
                out.push((major, version, valid));
            }
            Ok(out)
        });
        cx.spawn(async move |this, cx| {
            let Ok(versions) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                for (major, version, valid) in versions {
                    this.java_status
                        .insert(major, if valid { JavaStatus::Valid } else { JavaStatus::Invalid });
                    this.java.insert(major, version);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_usage(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(theseus::settings::store_usage());
        cx.spawn(async move |this, cx| {
            let Ok(usage) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                let gib = (usage.cache_limit_bytes as f64 / GIB).round() as u64;
                this.filling = true;
                this.fields[&Field::CacheLimit].update(cx, |input, cx| input.set_text(gib.to_string(), cx));
                this.filling = false;
                this.usage = Some(usage);
                cx.notify();
            });
        })
        .detach();
    }

    /// Applies `f` to the settings and saves them.
    fn update(&mut self, f: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let Some(settings) = self.settings.as_mut() else { return };
        f(settings);
        let snapshot = settings.clone();
        let task = crate::backend::run(theseus::settings::set(snapshot));
        cx.spawn(async move |_, cx| {
            if let Err(error) = task.await {
                tracing::error!("Could not save settings: {error:#}");
            }
            cx.update(|cx| crate::shell::store(cx).update(cx, |store, cx| store.refresh_settings(cx)));
        })
        .detach();
        cx.notify();
    }

    fn field_changed(&mut self, field: Field, text: String, cx: &mut Context<Self>) {
        let optional = |t: &str| (!t.trim().is_empty()).then(|| t.to_string());
        match field {
            Field::Width => {
                if let Ok(v) = text.parse::<u16>() {
                    self.update(|s| s.game_resolution.0 = v, cx);
                }
            }
            Field::Height => {
                if let Ok(v) = text.parse::<u16>() {
                    self.update(|s| s.game_resolution.1 = v, cx);
                }
            }
            Field::JavaArgs => {
                let args = text.split_whitespace().map(str::to_string).collect();
                self.update(|s| s.extra_launch_args = args, cx);
            }
            Field::EnvVars => {
                let vars = text
                    .split_whitespace()
                    .filter_map(|pair| pair.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
                    .collect();
                self.update(|s| s.custom_env_vars = vars, cx);
            }
            Field::PreLaunch => {
                let v = optional(&text);
                self.update(|s| s.hooks.pre_launch = v, cx);
            }
            Field::Wrapper => {
                let v = optional(&text);
                self.update(|s| s.hooks.wrapper = v, cx);
            }
            Field::PostExit => {
                let v = optional(&text);
                self.update(|s| s.hooks.post_exit = v, cx);
            }
            Field::CacheLimit => {
                if let Ok(gib) = text.parse::<u64>() {
                    let bytes = gib * GIB as u64;
                    crate::backend::run(theseus::settings::store_set_cache_limit(bytes)).detach_logged(cx);
                }
            }
        }
    }

    fn set_theme(&mut self, theme: ThemeSetting, cx: &mut Context<Self>) {
        apply_theme(&theme, cx);
        self.update(|s| s.theme = theme, cx);
    }

    fn select_java_path(&mut self, major: u32, path: PathBuf, cx: &mut Context<Self>) {
        let task = crate::backend::run(async move {
            let version = theseus::jre::check_jre(path.clone()).await?;
            let valid = theseus::jre::test_jre(path, major).await.unwrap_or(false);
            theseus::jre::set_java_version(JavaVersion { parsed_version: major, ..version.clone() }).await?;
            Ok((JavaVersion { parsed_version: major, ..version }, valid))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((version, valid)) => {
                        this.java_status
                            .insert(major, if valid { JavaStatus::Valid } else { JavaStatus::Invalid });
                        this.java.insert(major, version);
                    }
                    Err(error) => {
                        tracing::error!("Invalid Java installation: {error:#}");
                        this.java_status.insert(major, JavaStatus::Invalid);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_java(&mut self, major: u32, cx: &mut Context<Self>) {
        self.java_installing.insert(major);
        cx.notify();
        let task = crate::backend::run(async move { theseus::jre::auto_install_java(major).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.java_installing.remove(&major);
                match result {
                    Ok(path) => this.select_java_path(major, path, cx),
                    Err(error) => tracing::error!("Could not install Java {major}: {error:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn detect_java(&mut self, major: u32, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let current = self.java.get(&major).map(|v| v.path.clone());
        let modal = cx.new(|cx| JavaDetectionModal::new(major, current, weak, cx));
        open_modal(modal, cx);
    }

    fn browse_java(&mut self, major: u32, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| this.select_java_path(major, path, cx));
        })
        .detach();
    }

    fn set_synced(&mut self, option: theseus::prelude::InstanceSyncedOption, enabled: bool, cx: &mut Context<Self>) {
        let task = crate::backend::run(async move {
            theseus::instance::set_global_synced_option(option, enabled, None).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(options) => this.synced = Some(options),
                    Err(error) => tracing::error!("Could not change syncing: {error:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn clear_unused(&mut self, cx: &mut Context<Self>) {
        self.clearing = true;
        cx.notify();
        let task = crate::backend::run(theseus::settings::store_cleanup());
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.clearing = false;
                this.notice = Some(match result {
                    Ok(0) => fl!("app-settings-resource-management-store-nothing-to-clear").into(),
                    Ok(freed) => fl!("app-settings-resource-management-store-cleared", size = format_bytes(freed)).into(),
                    Err(error) => format!("{error:#}").into(),
                });
                this.load_usage(cx);
            });
        })
        .detach();
    }

    fn export_debug_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let name = format!("monolith-debug-info-{}.zip", chrono::Local::now().format("%Y-%m-%d-%H%M%S"));
        let path = cx.prompt_for_new_path(&home, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.exporting = true;
                cx.notify();
            });
            let result = crate::backend::run(async move {
                theseus::debug_info::export_debug_info(path, Default::default(), |_| {}).await
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.exporting = false;
                if let Err(error) = result {
                    this.notice = Some(format!("{error:#}").into());
                }
                cx.notify();
            });
        })
        .detach();
    }
}

const GIB: f64 = 1024. * 1024. * 1024.;

fn format_bytes(bytes: u64) -> String {
    crate::i18n::format_bytes(bytes, 1)
}

trait DetachLogged {
    fn detach_logged(self, cx: &mut App);
}

impl<F: std::future::Future<Output = anyhow::Result<()>> + 'static> DetachLogged for F {
    fn detach_logged(self, cx: &mut App) {
        cx.spawn(async move |_| {
            if let Err(error) = self.await {
                tracing::error!("{error:#}");
            }
        })
        .detach();
    }
}

// ---- Rendering helpers --------------------------------------------------------------------------

fn h2(text: impl Into<SharedString>, t: &Theme) -> gpui::Div {
    div()
        .text_size(px(20.))
        .line_height(px(28.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.contrast)
        .child(text.into())
}

fn h3(text: impl Into<SharedString>, t: &Theme) -> gpui::Div {
    div()
        .text_size(px(18.))
        .line_height(px(28.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.contrast)
        .child(text.into())
}

fn description(text: impl Into<SharedString>, t: &Theme) -> gpui::Div {
    div().text_size(px(16.)).line_height(px(20.)).text_color(t.secondary).child(text.into())
}

/// A titled row with a control on the right (`AppearanceSettingRow` and friends).
fn setting_row(title: &str, desc: Option<&str>, control: impl IntoElement, t: &Theme) -> AnyElement {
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
                .flex_1()
                .child(h3(title.to_string(), t))
                .when_some(desc, |el, d| el.child(description(d.to_string(), t))),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

/// A section after the first: `border-t border-surface-5 mt-8 pt-6`.
fn section_divider(t: &Theme) -> gpui::Div {
    div().mt(px(32.)).pt(px(24.)).border_t_1().border_color(t.surface_5)
}

fn copy_field(id: &'static str, text: Option<String>, placeholder: &str, t: &Theme) -> AnyElement {
    let has = text.is_some();
    let value = text.clone().unwrap_or_else(|| placeholder.to_string());
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .h(px(40.))
        .px(px(16.))
        .rounded(px(12.))
        .bg(t.surface_4)
        .when(has, |el| {
            el.cursor_pointer().hover(|s| s.bg(t.hover(t.surface_4))).on_click(move |_, _, cx| {
                if let Some(text) = &text {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }
            })
        })
        .when(!has, |el| el.opacity(0.5))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if has { t.base } else { t.secondary })
                .child(value),
        )
        .child(icon_sized("clipboard-copy", px(20.), t.secondary))
        .into_any_element()
}

type Setter = fn(&mut Settings, bool);

impl SettingsModal {
    fn toggle(&self, id: &'static str, on: bool, disabled: bool, set: Setter, cx: &mut Context<Self>) -> Toggle {
        Toggle::new(id, on).disabled(disabled || self.settings.is_none()).on_click(cx.listener(
            move |this, _, _, cx| {
                this.update(|s| set(s, !on), cx);
            },
        ))
    }

    fn toggle_row(
        &self,
        id: &'static str,
        title: &str,
        desc: Option<&str>,
        get: fn(&Settings) -> bool,
        set: Setter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme().clone();
        let on = self.settings.as_ref().is_some_and(get);
        setting_row(title, desc, self.toggle(id, on, false, set, cx), &t)
    }

    fn signed_in(&self, cx: &App) -> bool {
        crate::shell::store(cx).read(cx).modrinth.is_some()
    }

    fn sync_row(
        &self,
        id: &'static str,
        title: &str,
        desc: &str,
        get: fn(&Settings) -> bool,
        set: Setter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme().clone();
        let signed_in = self.signed_in(cx);
        let on = signed_in && self.settings.as_ref().is_some_and(get);
        let toggle = div()
            .id(id)
            .child(self.toggle(id, on, !signed_in, set, cx))
            .when(!signed_in, |el| el.tooltip_text(fl!("app-behavior-settings-sync-across-devices-signed-out-tooltip")));
        setting_row(title, Some(desc), toggle, &t)
    }

    // ---- Display ----------------------------------------------------------------------------

    fn appearance(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        // `.theme-options`: `repeat(auto-fit, minmax(12rem, 1fr))` with a 16px gap, in the tabbed
        // modal's content column (modal up to 1200px, viewport − 96px; minus the 250px tab list
        // and 24px padding on each side).
        let content_width = f32::from(px(1200.).min(window.viewport_size().width - px(96.))) - 2. - 250. - 48.;
        let columns = (((content_width + 16.) / (192. + 16.)).floor() as u16).clamp(1, 4);
        let current = self.settings.as_ref().map(|s| s.theme);
        // The moon marks the preferred dark theme: OLED once chosen, otherwise Dark.
        let oled_preferred = matches!(current, Some(ThemeSetting::Oled));
        let options: [(ThemeSetting, String, Theme, Option<&str>); 4] = [
            (ThemeSetting::Dark, fl!("settings-display-theme-dark"), Theme::dark(), (!oled_preferred).then_some("moon")),
            (ThemeSetting::Light, fl!("settings-display-theme-light"), Theme::light(), Some("sun")),
            (ThemeSetting::Oled, "OLED".to_string(), Theme::oled(), oled_preferred.then_some("moon")),
            (ThemeSetting::System, fl!("settings-display-theme-system"), Theme::dark(), None),
        ];
        let cards = options.into_iter().enumerate().map(|(i, (setting, label, preview, badge))| {
            let selected = current.is_some_and(|c| std::mem::discriminant(&c) == std::mem::discriminant(&setting));
            let p = preview;
            div()
                .id(("theme-option", i))
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(192.))
                .rounded(px(12.))
                .overflow_hidden()
                .border_1()
                .border_color(t.divider)
                .bg(t.surface_4)
                .cursor_pointer()
                .hover(|s| s.opacity(0.9))
                .on_click(cx.listener(move |this, _, _, cx| this.set_theme(setting, cx)))
                .child(
                    div().p(px(24.)).rounded_t(px(11.)).bg(p.surface_1).child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .p(px(16.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(p.surface_4)
                            .bg(p.surface_3)
                            .child(div().flex_none().size(px(32.)).rounded(px(8.)).bg(p.surface_4))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .gap(px(8.))
                                    .pt(px(4.))
                                    .child(div().h(px(8.)).w_full().rounded(px(8.)).bg(p.base))
                                    .child(div().h(px(8.)).w(gpui::relative(0.6)).rounded(px(8.)).bg(p.secondary)),
                            ),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .px(px(16.))
                        .py(px(11.))
                        .line_height(px(20.))
                        .text_color(if selected { t.contrast } else { t.base })
                        .child(
                            icon_sized(
                                if selected { "radio-button-checked" } else { "radio-button" },
                                px(16.),
                                if selected { t.brand } else { t.base },
                            )
                            .flex_none()
                            .mr(px(8.)),
                        )
                        .child(div().min_w_0().child(label))
                        .when_some(badge, |el, icon| {
                            el.child(icon_sized(icon, px(16.), if selected { t.base } else { t.secondary }).ml(px(4.)))
                        }),
                )
        });
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(h2(fl!("settings-display-theme-title"), &t))
                    .child(description(fl!("settings-display-theme-description"), &t)),
            )
            .child(div().mt(px(16.)).grid().grid_cols(columns).gap(px(16.)).children(cards))
            .child(div().mt(px(24.)).child(self.sync_row(
                "sync-theme",
                &fl!("settings-display-theme-sync-across-devices"),
                &fl!("settings-display-theme-sync-across-devices-description"),
                |s| s.sync_theme_across_devices,
                |s, v| s.sync_theme_across_devices = v,
                cx,
            )))
            .child(
                section_divider(&t)
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(self.toggle_row(
                        "advanced-rendering",
                        &fl!("settings-display-sidebar-advanced-rendering-title"),
                        Some(&fl!("settings-display-sidebar-advanced-rendering-description")),
                        |s| s.advanced_rendering,
                        |s, v| s.advanced_rendering = v,
                        cx,
                    ))
                    .child(self.toggle_row(
                        "native-decorations",
                        &fl!("app-appearance-settings-native-decorations-title"),
                        Some(&fl!("app-appearance-settings-native-decorations-description")),
                        |s| s.native_decorations,
                        |s, v| s.native_decorations = v,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn features(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let screenshots = self.synced.is_some_and(|o| o.screenshots);
        let screenshots_toggle = Toggle::new("show-all-screenshots", screenshots).disabled(self.synced.is_none()).on_click(
            cx.listener(move |this, _, _, cx| {
                this.set_synced(theseus::prelude::InstanceSyncedOption::Screenshots, !screenshots, cx)
            }),
        );
        div()
            .flex()
            .flex_col()
            .child(self.sync_row(
                "sync-features",
                &fl!("app-features-settings-sync-across-devices-title"),
                &fl!("app-features-settings-sync-across-devices-description"),
                |s| s.sync_features_across_devices,
                |s, v| s.sync_features_across_devices = v,
                cx,
            ))
            .child(
                section_divider(&t)
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(h2(fl!("app-features-settings-instance-pages-title"), &t))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(24.))
                            .child(self.toggle_row("show-worlds-tab", &fl!("app-features-settings-show-quickplay-tab-title"), None, |s| s.show_worlds_tab_in_instances, |s, v| s.show_worlds_tab_in_instances = v, cx))
                            .child(self.toggle_row("show-files-tab", &fl!("app-features-settings-show-files-tab-title"), None, |s| s.show_files_tab_in_instances, |s, v| s.show_files_tab_in_instances = v, cx))
                            .child(self.toggle_row("show-screenshots-tab", &fl!("app-features-settings-show-screenshots-tab-title"), None, |s| s.show_screenshots_tab_in_instances, |s, v| s.show_screenshots_tab_in_instances = v, cx)),
                    ),
            )
            .child(
                section_divider(&t)
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(h2(fl!("app-features-settings-sidebar-title"), &t))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(24.))
                            .child(setting_row(
                                &fl!("app-features-settings-show-all-screenshots-title"),
                                Some(&fl!("app-features-settings-show-all-screenshots-description")),
                                screenshots_toggle,
                                &t,
                            ))
                            .child(self.toggle_row(
                                "show-skin-selector",
                                &fl!("app-features-settings-show-skin-selector-title"),
                                Some(&fl!("app-features-settings-show-skin-selector-description")),
                                |s| s.show_skin_selector_in_sidebar,
                                |s, v| s.show_skin_selector_in_sidebar = v,
                                cx,
                            )),
                    ),
            )
            .child(
                section_divider(&t)
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(h2(fl!("app-features-settings-play-page-title"), &t))
                    .child(self.toggle_row(
                        "show-jump-in",
                        &fl!("app-features-settings-show-jump-in-title"),
                        Some(&fl!("app-features-settings-show-jump-in-description")),
                        |s| s.show_jump_in,
                        |s, v| s.show_jump_in = v,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn behavior(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let group = |title: &str, rows: Vec<AnyElement>| {
            section_divider(&t)
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(h2(title.to_string(), &t))
                .child(div().flex().flex_col().gap(px(24.)).children(rows))
        };
        let startup = vec![
            self.toggle_row("minimize", &fl!("app-appearance-settings-minimize-launcher-title"), Some(&fl!("app-appearance-settings-minimize-launcher-description")), |s| s.hide_on_process_start, |s, v| s.hide_on_process_start = v, cx),
            self.toggle_row("refocus", &fl!("app-behavior-settings-refocus-on-game-close-title"), Some(&fl!("app-behavior-settings-refocus-on-game-close-description")), |s| s.refocus_on_game_close, |s, v| s.refocus_on_game_close = v, cx),
            self.toggle_row("toggle-sidebar", &fl!("app-appearance-settings-toggle-sidebar-title"), Some(&fl!("app-appearance-settings-toggle-sidebar-description")), |s| s.toggle_sidebar, |s, v| s.toggle_sidebar = v, cx),
        ];
        let content = vec![
            self.toggle_row("compact", &fl!("app-appearance-settings-compact-mode-title"), Some(&fl!("app-appearance-settings-compact-mode-description")), |s| s.compact_instance_cards, |s, v| s.compact_instance_cards = v, cx),
            self.toggle_row("play-time", &fl!("app-appearance-settings-show-play-time-title"), Some(&fl!("app-appearance-settings-show-play-time-description")), |s| s.show_play_time, |s, v| s.show_play_time = v, cx),
            self.toggle_row("hide-nametag", &fl!("app-appearance-settings-hide-nametag-title"), Some(&fl!("app-appearance-settings-hide-nametag-description")), |s| s.hide_nametag_skins_page, |s, v| s.hide_nametag_skins_page = v, cx),
        ];
        let confirmations = vec![
            self.toggle_row("unknown-packs", &fl!("app-appearance-settings-unknown-pack-warning-title"), Some(&fl!("app-appearance-settings-unknown-pack-warning-description")), |s| s.warn_on_unknown_modpacks, |s, v| s.warn_on_unknown_modpacks = v, cx),
            self.toggle_row("skip-warnings", &fl!("app-appearance-settings-skip-non-essential-warnings-title"), Some(&fl!("app-appearance-settings-skip-non-essential-warnings-description")), |s| s.skip_non_essential_warnings, |s, v| s.skip_non_essential_warnings = v, cx),
        ];
        div()
            .flex()
            .flex_col()
            .child(self.sync_row(
                "sync-behavior",
                &fl!("app-behavior-settings-sync-across-devices-title"),
                &fl!("app-behavior-settings-sync-across-devices-description"),
                |s| s.sync_behavior_across_devices,
                |s, v| s.sync_behavior_across_devices = v,
                cx,
            ))
            .child(group(&fl!("app-behavior-settings-startup-and-navigation-title"), startup))
            .child(group(&fl!("app-behavior-settings-content-title"), content))
            .child(group(&fl!("app-behavior-settings-confirmations-title"), confirmations))
            .into_any_element()
    }

    /// `LanguageSettings` (`packages/ui/src/layouts/wrapped/settings/language-settings`).
    fn language(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let search = window.use_keyed_state("language-search", cx, |_, cx| {
            TextInput::new(fl!("settings-language-languages-search-field-placeholder"), cx)
        });
        let placeholder = fl!("settings-language-languages-search-field-placeholder");
        search.update(cx, |input, _| input.set_placeholder(placeholder));
        let query = search.read(cx).text().trim().to_string();
        let active = self.settings.as_ref().map(|s| s.locale.clone()).unwrap_or_else(|| crate::i18n::current_code().to_string());
        let platform = fl!("settings-language-platform-app");

        struct Entry {
            code: &'static str,
            display_name: String,
            translated_name: String,
            coverage: u8,
        }
        let mut locales: Vec<Entry> = crate::i18n::available()
            .iter()
            .map(|code| {
                let display_name = crate::i18n::native_name(code);
                Entry {
                    code: code.as_str(),
                    translated_name: crate::i18n::translated_name(code).unwrap_or_else(|| display_name.clone()),
                    display_name,
                    coverage: crate::i18n::coverage(code),
                }
            })
            .collect();
        locales.sort_by_key(|l| std::cmp::Reverse(l.coverage));
        let (category, shown): (String, Vec<&Entry>) = if query.is_empty() {
            (fl!("settings-language-categories-default"), locales.iter().collect())
        } else {
            let mut scored: Vec<(f64, &Entry)> = locales
                .iter()
                .filter_map(|l| {
                    std::iter::once(l.code)
                        .chain([l.display_name.as_str(), l.translated_name.as_str()])
                        .filter_map(|key| crate::i18n::fuzzy_score(&query, key))
                        .min_by(|a, b| a.total_cmp(b))
                        .map(|score| (score, l))
                })
                .collect();
            scored.sort_by(|a, b| a.0.total_cmp(&b.0));
            (fl!("settings-language-categories-search-result"), scored.into_iter().map(|(_, l)| l).collect())
        };

        let link = t.link;
        let description = crate::i18n::rich_text(
            "language-description",
            crate::i18n::rich(&fl!("settings-language-description", platform = platform.clone())),
            move |_| gpui::HighlightStyle { color: Some(link), ..Default::default() },
            |_, _, cx| cx.open_url("https://translate.modrinth.com"),
        );

        let mut list = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().pt(px(12.)).pb(px(4.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(category));
        if !query.is_empty() && shown.is_empty() {
            list = list.child(
                div().p(px(16.)).text_color(t.secondary).child(fl!("settings-language-languages-search-no-results")),
            );
        }
        for entry in shown {
            let checked = entry.code == active;
            let code = entry.code;
            let show_translated = entry.translated_name.to_lowercase() != entry.display_name.to_lowercase();
            let region = match code {
                "es-419" => Some("mx".to_string()),
                "sr-CS" => Some("rs".to_string()),
                _ => code.rsplit('-').next().filter(|r| r.len() == 2 && r.chars().all(|c| c.is_ascii_alphabetic())).map(str::to_lowercase),
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!("language-{code}")))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .h(px(40.))
                    .px(px(8.))
                    .rounded(px(14.))
                    .border_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.contrast)
                    .map(|el| {
                        if checked {
                            el.border_color(t.brand).bg(t.brand_highlight)
                        } else {
                            el.border_color(gpui::transparent_black()).cursor_pointer().hover(|s| s.bg(t.surface_3))
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_locale(code, cx)))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(8.))
                            .when_some(region, |el, region| {
                                el.child(img(format!("https://flagcdn.com/{region}.svg")).w(px(24.)).h(px(16.)).flex_shrink_0().rounded(px(2.)).object_fit(gpui::ObjectFit::Cover))
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_baseline()
                                    .gap(px(8.))
                                    .overflow_hidden()
                                    .child(div().truncate().text_size(px(16.)).child(entry.display_name.clone()))
                                    .when(show_translated, |el| {
                                        el.child(
                                            div()
                                                .truncate()
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::NORMAL)
                                                .text_color(t.secondary)
                                                .child(entry.translated_name.clone()),
                                        )
                                    }),
                            )
                            .when_some(Some(entry.coverage), |el, percentage| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("language-coverage-{code}")))
                                        .ml_auto()
                                        .flex_shrink_0()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(t.secondary)
                                        .tooltip_text(fl!("settings-language-coverage-app-tooltip", percentage = percentage))
                                        .child(format!("{percentage}%")),
                                )
                            }),
                    )
                    .child(if checked {
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(24.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(t.brand)
                            .child(icon_sized("check", px(16.), t.accent_contrast))
                    } else {
                        div().size(px(24.)).flex_shrink_0().rounded_full().border_1().border_color(t.surface_5)
                    }),
            );
        }

        div()
            .flex()
            .flex_col()
            .child(h2(fl!("settings-language-title"), &t))
            .child(
                div().mt(px(8.)).mb(px(16.)).child(Admonition::new(AdmonitionKind::Warning).child(fl!("settings-language-warning", platform = platform))),
            )
            .child(div().mb(px(16.)).text_size(px(16.)).line_height(px(20.)).text_color(t.secondary).child(description))
            .child(div().flex().flex_col().gap(px(16.)).child(div().mb(px(-16.)).child(InputFrame::new(&search).icon("search"))).child(list))
            .into_any_element()
    }

    fn set_locale(&mut self, code: &'static str, cx: &mut Context<Self>) {
        crate::i18n::set_locale(code, cx);
        if self.settings.as_ref().is_some_and(|s| s.locale != code) {
            self.update(|s| s.locale = code.to_string(), cx);
        }
    }
}

impl SettingsModal {
    // ---- Account ----------------------------------------------------------------------------

    fn account_page(&mut self, social: bool, cx: &mut Context<Self>) -> AnyElement {
        if !self.signed_in(cx) {
            self.profile = None;
            self.social = None;
            return account::signed_out(social, cx);
        }
        if social {
            self.social.get_or_insert_with(|| cx.new(account::SocialSettings::new)).clone().into_any_element()
        } else {
            self.profile.get_or_insert_with(|| cx.new(account::ProfileSettings::new)).clone().into_any_element()
        }
    }

    fn privacy(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.toggle_row(
            "discord-rpc",
            &fl!("app-settings-privacy-discord-rich-presence-title"),
            Some(&fl!("app-settings-privacy-discord-rich-presence-description")),
            |s| s.discord_rpc,
            |s, v| s.discord_rpc = v,
            cx,
        )
    }

    // ---- Instance defaults ------------------------------------------------------------------

    fn sandboxing(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let Some(settings) = self.settings.as_ref() else { return div().into_any_element() };
        let sandbox = settings.sandbox.clone();
        let unavailable = self.sandbox_unavailable.clone();
        let sandboxed = sandbox.mode != SandboxMode::Never;
        let mode_toggle = Toggle::new("sandbox-mode", sandboxed).disabled(unavailable.is_some()).on_click(cx.listener(
            move |this, _, _, cx| {
                if sandboxed {
                    let weak = cx.entity().downgrade();
                    open_modal(cx.new(|_| DisableSandboxModal { settings: weak }), cx);
                } else {
                    this.update(|s| s.sandbox.mode = SandboxMode::Always, cx);
                }
            },
        ));
        let network = self.toggle("sandbox-network", sandbox.allow_network, false, |s, v| s.sandbox.allow_network = v, cx);
        let downloads = self.toggle("sandbox-downloads", sandbox.allow_downloads, false, |s, v| s.sandbox.allow_downloads = v, cx);
        let documents = self.toggle("sandbox-documents", sandbox.allow_documents, false, |s, v| s.sandbox.allow_documents = v, cx);
        let permission = |title: &str, desc: &str, toggle: Toggle| setting_row(title, Some(desc), toggle, &t);
        let can_add = {
            let path = self.folder_path.read(cx).text().trim().to_string();
            !path.is_empty() && !sandbox.extra_paths.contains(&path)
        };
        let folders = sandbox.extra_paths.iter().enumerate().map(|(i, folder)| {
            let folder = folder.clone();
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().child(copy_field("sandbox-folder", Some(folder.clone()), "", &t)))
                .child(
                    Button::icon_button(("remove-folder", i), "trash", fl!("app-synced-content-desync-remove"))
                        .kind(ButtonKind::QuietFilled(ButtonColor::Red))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let folder = folder.clone();
                            this.update(|s| s.sandbox.extra_paths.retain(|p| p != &folder), cx);
                        })),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                Admonition::new(AdmonitionKind::Info).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .line_height(px(24.))
                        .child(
                            fl!("monolith-settings-the-sandbox-isolates-minecraft-limiting-mods"),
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
                                .on_click(|_, _, cx| {
                                    cx.open_url("https://support.modrinth.com/en/articles/18689688-understanding-sandboxing")
                                })
                                .child(fl!("servers-list-empty-learn-more-link"))
                                .child(icon_sized("external", px(16.), t.blue)),
                        ),
                ),
            )
            .when_some(unavailable, |el, reason| {
                el.child(Admonition::new(AdmonitionKind::Warning).child(fl!("app-settings-sandbox-unavailable", reason = reason)))
            })
            .child(setting_row(
                &fl!("app-settings-sandbox-title"),
                Some(&fl!("app-settings-sandbox-description")),
                mode_toggle,
                &t,
            ))
            .child(
                section_divider(&t)
                    .mt(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .when(!sandboxed, |el| el.opacity(0.6))
                    .child(h2(fl!("app-settings-sandbox-settings-title"), &t))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .gap(px(24.))
                            .child(permission(
                                &fl!("app-settings-sandbox-network"),
                                &fl!("app-settings-sandbox-network-description"),
                                network,
                            ))
                            .child(permission(
                                &fl!("app-settings-sandbox-downloads"),
                                &fl!("app-settings-sandbox-downloads-description"),
                                downloads,
                            ))
                            .child(permission(
                                &fl!("app-settings-sandbox-documents"),
                                &fl!("app-settings-sandbox-documents-description"),
                                documents,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.))
                                            .child(h3(fl!("app-settings-sandbox-folders"), &t))
                                            .child(description(fl!("app-settings-sandbox-folders-description"), &t)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(8.))
                                            .child(div().flex_1().child(InputFrame::new(&self.folder_path).medium()))
                                            .child(
                                                Button::icon_button("browse-folder", "folder-search", fl!("app-settings-sandbox-folders-browse"))
                                                    .size(ButtonSize::Lg)
                                                    .on_click(cx.listener(|_, _, window, cx| {
                                                        let paths = cx.prompt_for_paths(PathPromptOptions {
                                                            files: false,
                                                            directories: true,
                                                            multiple: false,
                                                            prompt: None,
                                                        });
                                                        cx.spawn_in(window, async move |this, cx| {
                                                            let Ok(Ok(Some(paths))) = paths.await else { return };
                                                            let Some(path) = paths.into_iter().next() else { return };
                                                            let _ = this.update(cx, |this, cx| {
                                                                this.folder_path.update(cx, |input, cx| {
                                                                    input.set_text(path.to_string_lossy().to_string(), cx)
                                                                });
                                                            });
                                                        })
                                                        .detach();
                                                    })),
                                            )
                                            .child(
                                                Button::new("add-folder")
                                                    .label(fl!("app-settings-sandbox-folders-add"))
                                                    .icon("plus")
                                                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                                                    .size(ButtonSize::Lg)
                                                    .disabled(!can_add)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        let path = this.folder_path.read(cx).text().trim().to_string();
                                                        this.update(|s| s.sandbox.extra_paths.push(path), cx);
                                                        this.folder_path.update(cx, |input, cx| input.set_text("", cx));
                                                    })),
                                            ),
                                    )
                                    .children(folders),
                            )
                            .when(!sandboxed, |el| {
                                el.child(div().id("sandbox-inert").absolute().inset_0().occlude())
                            }),
                    ),
            )
            .into_any_element()
    }

    fn java_selector(&mut self, major: u32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let path = self.java.get(&major).map(|v| v.path.clone()).filter(|p| !p.is_empty());
        let status = self.java_status.get(&major);
        let installing = self.java_installing.contains(&major);
        let editing = self.java_editing == Some(major);
        let show_install = path.is_none() || matches!(status, Some(JavaStatus::Invalid));
        let status_label = match (path.is_some(), status) {
            (true, Some(JavaStatus::Valid)) => Some(("check-circle", fl!("app-java-selector-valid"), t.green)),
            (true, Some(JavaStatus::Invalid)) => Some(("x-circle", fl!("app-java-selector-invalid"), t.red)),
            _ => None,
        };
        let id = ("java-selector", major as usize);
        let field = if editing {
            let focus = self.java_path_input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            InputFrame::new(&self.java_path_input).into_any_element()
        } else {
            copy_field(match major {
                25 => "java-path-25",
                21 => "java-path-21",
                17 => "java-path-17",
                _ => "java-path-8",
            }, path.clone(), &fl!("app-java-selector-not-set"), &t)
        };
        div()
            .id(id)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_3)
            .child(field)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .map(|el| if status_label.is_some() { el.justify_between() } else { el.justify_end() })
                    .when_some(status_label, |el, (icon, label, color)| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color)
                                .child(icon_sized(icon, px(16.), color))
                                .child(label),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .when(show_install, |el| {
                                el.child(
                                    Button::new(("install-java", major as usize))
                                        .label(if installing { fl!("app-java-selector-installing") } else { fl!("app-java-selector-install-java", version = major) })
                                        .icon(if installing { "spinner" } else { "download" })
                                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                                        .disabled(installing)
                                        .on_click(cx.listener(move |this, _, _, cx| this.install_java(major, cx))),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .rounded(px(12.))
                                    .bg(t.surface_4)
                                    .child(
                                        Button::new(("detect-java", major as usize))
                                            .label(fl!("app-java-selector-detect"))
                                            .icon("search")
                                            .on_click(cx.listener(move |this, _, _, cx| this.detect_java(major, cx))),
                                    )
                                    .child(div().w(px(1.)).h(px(20.)).bg(t.surface_5))
                                    .child(
                                        Button::new(("java-more", major as usize))
                                            .icon("chevron-down")
                                            .tooltip(fl!("app-java-selector-more-options"))
                                            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                                                let weak = cx.entity().downgrade();
                                                let weak2 = weak.clone();
                                                let current = this.java.get(&major).map(|v| v.path.clone()).unwrap_or_default();
                                                open_menu(
                                                    event.position(),
                                                    gpui::Anchor::TopRight,
                                                    vec![
                                                        MenuItem::new(fl!("app-java-selector-browse"), move |window, cx| {
                                                            let _ = weak.update(cx, |this, cx| this.browse_java(major, window, cx));
                                                        })
                                                        .icon("folder-search"),
                                                        MenuItem::new(fl!("app-java-selector-edit-path"), move |_, cx| {
                                                            let current = current.clone();
                                                            let _ = weak2.update(cx, |this, cx| {
                                                                this.java_editing = Some(major);
                                                                this.java_path_input.update(cx, |input, cx| input.set_text(current, cx));
                                                                cx.notify();
                                                            });
                                                        })
                                                        .icon("edit"),
                                                    ],
                                                    cx,
                                                );
                                            })),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn java_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let selectors: Vec<AnyElement> = JAVA_MAJORS
            .iter()
            .map(|major| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(h3(fl!("app-settings-java-installations-location-title", version = u64::from(*major)), &t))
                    .child(self.java_selector(*major, window, cx))
                    .into_any_element()
            })
            .collect();
        let labelled = |title: &str, control: AnyElement, desc: &str| {
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(h3(title.to_string(), &t))
                .child(control)
                .child(div().mt(px(4.)).line_height(px(20.)).text_color(t.base).child(desc.to_string()))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(div().flex().flex_col().gap(px(16.)).child(h2(fl!("app-settings-tabs-java-installations"), &t)).child(div().flex().flex_col().gap(px(16.)).children(selectors)))
            .child(
                div()
                    .pt(px(24.))
                    .border_t_1()
                    .border_color(t.surface_5)
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(labelled(
                        &fl!("app-settings-default-instance-options-memory-allocation-title"),
                        self.memory.clone().into_any_element(),
                        &fl!("app-settings-default-instance-options-memory-allocation-description"),
                    ))
                    .child(labelled(
                        &fl!("app-settings-default-instance-options-java-arguments-title"),
                        InputFrame::new(&self.fields[&Field::JavaArgs]).into_any_element(),
                        &fl!("app-settings-default-instance-options-java-arguments-description"),
                    ))
                    .child(labelled(
                        &fl!("app-settings-default-instance-options-environment-variables-title"),
                        InputFrame::new(&self.fields[&Field::EnvVars]).into_any_element(),
                        &fl!("app-settings-default-instance-options-environment-variables-description"),
                    )),
            )
            .into_any_element()
    }

    fn window_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(self.toggle_row(
                "fullscreen",
                &fl!("app-settings-game-options-setting-fullscreen-label"),
                Some(&fl!("app-settings-default-instance-options-fullscreen-description")),
                |s| s.force_fullscreen,
                |s, v| s.force_fullscreen = v,
                cx,
            ))
            .child(setting_row(
                &fl!("app-settings-default-instance-options-width-title"),
                Some(&fl!("app-settings-default-instance-options-width-description")),
                InputFrame::new(&self.fields[&Field::Width]).clearable(false).width(px(233.)),
                &t,
            ))
            .child(setting_row(
                &fl!("app-settings-default-instance-options-height-title"),
                Some(&fl!("app-settings-default-instance-options-height-description")),
                InputFrame::new(&self.fields[&Field::Height]).clearable(false).width(px(233.)),
                &t,
            ))
            .into_any_element()
    }

    fn launch_hooks(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let hook = |title: &str, field: Field, desc: &str| {
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(h3(title.to_string(), &t))
                .child(InputFrame::new(&self.fields[&field]))
                .child(div().line_height(px(20.)).text_color(t.base).child(desc.to_string()))
        };
        let variables = [
            fl!("instance-settings-tabs-hooks-variables-inst-name-description"),
            fl!("instance-settings-tabs-hooks-variables-inst-id-description"),
            fl!("instance-settings-tabs-hooks-variables-inst-dir-description"),
            fl!("instance-settings-tabs-hooks-variables-inst-mc-dir-description"),
            fl!("instance-settings-tabs-hooks-variables-inst-java-description"),
            fl!("instance-settings-tabs-hooks-variables-inst-java-args-description"),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(hook(&fl!("app-settings-default-instance-options-pre-launch-hook-title"), Field::PreLaunch, &fl!("app-settings-default-instance-options-pre-launch-hook-description")))
            .child(hook(&fl!("app-settings-default-instance-options-wrapper-hook-title"), Field::Wrapper, &fl!("app-settings-default-instance-options-wrapper-hook-description")))
            .child(hook(&fl!("app-settings-default-instance-options-post-exit-hook-title"), Field::PostExit, &fl!("app-settings-default-instance-options-post-exit-hook-description")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .text_color(t.base)
                    .child(fl!("instance-settings-tabs-hooks-variables-description"))
                    .child(div().flex().flex_col().pl(px(24.)).children(variables.map(|v| {
                        div().flex().gap(px(10.)).line_height(px(20.)).child("\u{2022}").child(v)
                    }))),
            )
            .into_any_element()
    }

    fn syncing(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.syncing.get_or_insert_with(|| cx.new(syncing::SyncingSettings::new)).clone().into_any_element()
    }

    // ---- System -----------------------------------------------------------------------------

    fn resources(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let usage = self.usage.as_ref();
        let stored = usage
            .map(|u| fl!("app-settings-resource-management-store-total", size = format_bytes(u.unique_bytes + u.shared_bytes + u.unused_cache_bytes)))
            .unwrap_or_else(|| fl!("app-settings-resource-management-store-calculating"));
        let (unique, shared, unused) =
            usage.map(|u| (u.unique_bytes, u.shared_bytes, u.unused_cache_bytes)).unwrap_or_default();
        let total = (unique + shared + unused).max(1) as f32;
        // The bar clips to a rectangle in GPUI, so the end segments round their own outer ends.
        let first = if unique > 0 { 0 } else if shared > 0 { 1 } else { 2 };
        let last = if unused > 0 { 2 } else if shared > 0 { 1 } else { 0 };
        let segment = |i: usize, bytes: u64, color: Hsla| {
            div()
                .h_full()
                .w(gpui::relative(bytes as f32 / total))
                .when(i == first, |el| el.rounded_l(px(6.)))
                .when(i == last, |el| el.rounded_r(px(6.)))
                .bg(color)
        };
        let legend = |label: &str, bytes: u64, color: Hsla| {
            div()
                .flex()
                .flex_1()
                .items_center()
                .gap(px(8.))
                .child(div().size(px(10.)).rounded_full().bg(color))
                .child(div().text_color(t.secondary).child(label.to_string()))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(format_bytes(bytes)))
        };
        let app_directory = self.app_directory.clone().unwrap_or_else(|| {
            let entity = cx.new(app_directory::AppDirectory::new);
            // `update` saves whole snapshots, so keep the directory fields in step with the section.
            self._subscriptions.push(cx.observe(&entity, |this, dir, cx| {
                if let Some(settings) = this.settings.as_mut() {
                    settings.custom_dir.clone_from(&dir.read(cx).custom_dir);
                    settings.prev_custom_dir.clone_from(&dir.read(cx).prev_custom_dir);
                }
            }));
            self.app_directory = Some(entity.clone());
            entity
        });
        let clearing = self.clearing;
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .items_start()
                                    .gap(px(16.))
                                    .child(h3(fl!("app-settings-resource-management-store-title"), &t))
                                    .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(stored)),
                            )
                            .child(description(fl!("app-settings-resource-management-store-description"), &t)),
                    )
                    .child(
                        div()
                            .flex()
                            .h(px(12.))
                            .w_full()
                            .rounded_full()
                            .overflow_hidden()
                            .bg(t.surface_4)
                            .child(segment(0, unique, t.blue))
                            .child(segment(1, shared, t.purple))
                            .child(segment(2, unused, t.gray)),
                    )
                    .child(
                        div()
                            .flex()
                            .child(legend(&fl!("app-settings-resource-management-store-unique-label"), unique, t.blue))
                            .child(legend(&fl!("app-settings-resource-management-store-shared-label"), shared, t.purple))
                            .child(legend(&fl!("app-settings-resource-management-store-unused-label"), unused, t.gray)),
                    )
                    .child(
                        div().flex().items_center().gap(px(12.)).child(
                            Button::new("clear-unused")
                                .label(if clearing { fl!("app-settings-resource-management-store-clearing") } else { fl!("app-settings-resource-management-store-clear") })
                                .icon("trash")
                                .kind(ButtonKind::Colored(ButtonColor::Red))
                                .tooltip(fl!("app-settings-resource-management-store-clear-description"))
                                .disabled(clearing || unused == 0)
                                .on_click(cx.listener(|this, _, _, cx| this.clear_unused(cx))),
                        )
                        .when_some(self.notice.clone(), |el, notice| {
                            el.child(div().text_color(t.secondary).child(notice))
                        }),
                    )
                    .child(setting_row(
                        &fl!("app-settings-resource-management-store-cache-limit-label"),
                        Some(&fl!("app-settings-resource-management-store-cache-limit-description")),
                        InputFrame::new(&self.fields[&Field::CacheLimit]).clearable(false).trailing(fl!("app-settings-resource-management-store-cache-limit-unit")).width(px(371.)),
                        &t,
                    )),
            )
            .child(
                section_divider(&t)
                    .mt(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(h3(fl!("app-settings-resource-management-app-directory-title"), &t))
                            .child(description(fl!("app-settings-resource-management-app-directory-description"), &t)),
                    )
                    .child(app_directory),
            )
            .child(
                div()
                    .mt(px(40.))
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(h3(fl!("app-settings-resource-management-maximum-concurrent-downloads-title"), &t))
                            .child(self.downloads.clone())
                            .child(description(fl!("app-settings-resource-management-maximum-concurrent-downloads-description"), &t)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(h3(fl!("app-settings-resource-management-maximum-concurrent-writes-title"), &t))
                            .child(self.writes.clone())
                            .child(description(fl!("app-settings-resource-management-maximum-concurrent-writes-description"), &t)),
                    ),
            )
            .into_any_element()
    }

    fn troubleshooting(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let block = |title: &str, button: Button, desc: &str| {
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(h3(title.to_string(), &t))
                .child(div().flex().child(button))
                .child(div().line_height(px(20.)).text_color(t.secondary).child(desc.to_string()))
        };
        let exporting = self.exporting;
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(block(
                &fl!("app-settings-resource-management-app-cache-title"),
                Button::new("clear-cache").label(fl!("app-settings-troubleshooting-clear-cache")).icon("trash").on_click(|_, _, cx| {
                    open_modal(cx.new(|_| ClearCacheModal), cx);
                }),
                &fl!("app-settings-resource-management-app-cache-description"),
            ))
            .child(block(
                &fl!("app-settings-resource-management-app-database-backups-title"),
                Button::new("open-backups").label(fl!("app-settings-resource-management-app-database-backups-open-folder")).icon("folder-open").on_click(|_, _, cx| {
                    if let Ok(dir) = theseus::prelude::app_db_backup_dir() {
                        let _ = std::fs::create_dir_all(&dir);
                        cx.open_with_system(&dir);
                    }
                }),
                &fl!("app-settings-resource-management-app-database-backups-description"),
            ))
            .child(block(
                &fl!("app-settings-resource-management-debug-info-title"),
                Button::new("export-debug")
                    .label(fl!("app-settings-resource-management-debug-info-export"))
                    .icon(if exporting { "spinner" } else { "download" })
                    .disabled(exporting)
                    .on_click(cx.listener(|this, _, window, cx| this.export_debug_info(window, cx))),
                &fl!("app-settings-resource-management-debug-info-description"),
            ))
            .child(self.toggle_row(
                "always-show-copy-details",
                &fl!("app-settings-resource-management-always-show-copy-details-title"),
                Some(&fl!("app-settings-resource-management-always-show-copy-details-description")),
                |s| s.always_show_copy_details,
                |s, v| s.always_show_copy_details = v,
                cx,
            ))
            .when_some(self.notice.clone().filter(|_| tabs()[self.tab].0 == Tab::Troubleshooting), |el, notice| {
                el.child(div().text_color(t.red).child(notice))
            })
            .into_any_element()
    }
}

impl Render for SettingsModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let content = match tabs()[self.tab].0 {
            Tab::Appearance => self.appearance(window, cx),
            Tab::Features => self.features(cx),
            Tab::Behavior => self.behavior(cx),
            Tab::Language => self.language(window, cx),
            Tab::Profile => self.account_page(false, cx),
            Tab::Social => self.account_page(true, cx),
            Tab::Privacy => self.privacy(cx),
            Tab::Sandboxing => self.sandboxing(cx),
            Tab::JavaMemory => self.java_memory(window, cx),
            Tab::Window => self.window_tab(cx),
            Tab::LaunchHooks => self.launch_hooks(cx),
            Tab::Syncing => self.syncing(cx),
            Tab::Resources => self.resources(cx),
            Tab::Troubleshooting => self.troubleshooting(cx),
        };
        let tabs = tabs()
            .iter()
            .map(|(tab, _, icon, _)| {
                let name = match tab {
                    Tab::Appearance => fl!("app-settings-tabs-appearance"),
                    Tab::Features => fl!("app-settings-tabs-features"),
                    Tab::Behavior => fl!("app-settings-tabs-behavior"),
                    Tab::Language => fl!("app-settings-tabs-language"),
                    Tab::Profile => fl!("settings-profile-navigation-title"),
                    Tab::Social => fl!("settings-social-title"),
                    Tab::Privacy => fl!("app-settings-tabs-privacy"),
                    Tab::Sandboxing => fl!("app-settings-tabs-sandbox"),
                    Tab::JavaMemory => fl!("app-settings-tabs-java-and-memory"),
                    Tab::Window => fl!("app-settings-tabs-window"),
                    Tab::LaunchHooks => fl!("app-settings-tabs-launch-hooks"),
                    Tab::Syncing => fl!("app-settings-tabs-syncing"),
                    Tab::Resources => fl!("app-settings-tabs-resources"),
                    Tab::Troubleshooting => fl!("app-settings-tabs-troubleshooting"),
                };
                let category = match tab {
                    Tab::Appearance | Tab::Features | Tab::Behavior | Tab::Language => fl!("settings-sidebar-label-display"),
                    Tab::Profile | Tab::Social | Tab::Privacy => fl!("settings-sidebar-label-account"),
                    Tab::Sandboxing | Tab::JavaMemory | Tab::Window | Tab::LaunchHooks | Tab::Syncing => {
                        fl!("app-settings-sidebar-label-instance-defaults")
                    }
                    Tab::Resources | Tab::Troubleshooting => fl!("app-settings-sidebar-label-system"),
                };
                let tab_entry = ModalTab::new(name, icon, category);
                if *tab == Tab::Sandboxing { tab_entry.badge(fl!("badge-beta")) } else { tab_entry }
            })
            .collect();
        let weak = cx.entity().downgrade();
        let footer = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(t.secondary)
            .child(img("brand/monolith.svg").size(px(24.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(format!("Monolith {}", env!("CARGO_PKG_VERSION")))
                    .child(std::env::consts::OS.chars().next().map(|c| c.to_uppercase().collect::<String>() + &std::env::consts::OS[1..]).unwrap_or_default()),
            );
        TabbedModal::new(fl!("label-settings"), tabs, self.tab)
            .on_select(move |index, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.tab = index;
                    this.profile = None;
                    this.social = None;
                    this.notice = None;
                    this.java_editing = None;
                    cx.notify();
                });
            })
            .footer(footer)
            .content(content)
    }
}

/// `JavaDetectionModal`: pick one of the Java installations found on the system.
struct JavaDetectionModal {
    major: u32,
    current: Option<String>,
    found: Option<Vec<JavaVersion>>,
    settings: gpui::WeakEntity<SettingsModal>,
}

impl JavaDetectionModal {
    fn new(major: u32, current: Option<String>, settings: gpui::WeakEntity<SettingsModal>, cx: &mut Context<Self>) -> Self {
        let task = crate::backend::run(async move { theseus::jre::find_filtered_jres(Some(major)).await });
        cx.spawn(async move |this, cx| {
            let found = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.found = Some(found);
                cx.notify();
            });
        })
        .detach();
        Self { major, current, found: None, settings }
    }
}

impl Render for JavaDetectionModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let major = self.major;
        let header = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(16.))
            .h(px(48.))
            .rounded_t(px(15.))
            .bg(t.surface_4)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.contrast)
            .child(div().w(px(120.)).child(fl!("app-java-detection-columns-version")))
            .child(div().flex_1().child(fl!("app-java-detection-columns-path")))
            .child(div().w(px(100.)).child(fl!("app-java-detection-columns-actions")));
        let rows: Vec<AnyElement> = match &self.found {
            None => vec![div().p(px(16.)).text_color(t.secondary).child(fl!("label-loading")).into_any_element()],
            Some(found) if found.is_empty() => {
                vec![div().p(px(16.)).text_color(t.secondary).child(fl!("app-java-detection-no-installations-found")).into_any_element()]
            }
            Some(found) => found
                .iter()
                .enumerate()
                .map(|(i, jre)| {
                    let selected = self.current.as_deref() == Some(jre.path.as_str());
                    let path = PathBuf::from(&jre.path);
                    let settings = self.settings.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .px(px(16.))
                        .h(px(52.))
                        .border_t_1()
                        .border_color(t.surface_4)
                        .child(div().w(px(120.)).font_weight(FontWeight::SEMIBOLD).text_color(t.base).child(jre.version.clone()))
                        .child(div().flex_1().min_w_0().truncate().text_color(t.base).child(jre.path.clone()))
                        .child(
                            div().w(px(100.)).child(
                                Button::new(("select-jre", i))
                                    .label(if selected { fl!("app-java-detection-selected") } else { fl!("app-java-detection-select") })
                                    .icon(if selected { "check" } else { "plus" })
                                    .disabled(selected)
                                    .on_click(move |_, _, cx| {
                                        let path = path.clone();
                                        let _ = settings.update(cx, |this, cx| this.select_java_path(major, path, cx));
                                        close_modal(cx);
                                    }),
                            ),
                        )
                        .into_any_element()
                })
                .collect(),
        };
        ModalFrame::new(fl!("app-java-detection-title")).width(px(720.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .rounded(px(16.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(t.surface_5)
                        .bg(t.surface_3)
                        .child(header)
                        .children(rows),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .child(Button::new("cancel-detect").label(fl!("app-java-detection-cancel")).icon("x").on_click(|_, _, cx| close_modal(cx))),
                ),
        )
    }
}

/// "Disable the sandbox?" confirmation.
struct DisableSandboxModal {
    settings: gpui::WeakEntity<SettingsModal>,
}

impl Render for DisableSandboxModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let risk = |title: &str, desc: &str| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(title.to_string()))
                .child(div().text_color(t.secondary).child(desc.to_string()))
        };
        let settings = self.settings.clone();
        ModalFrame::new(fl!("app-settings-sandbox-disable-header")).width(px(544.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(div().line_height(px(24.)).text_color(t.base).child(
                    fl!("app-settings-sandbox-disable-description"),
                ))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("app-settings-sandbox-disable-risks-title")))
                .child(risk(&fl!("app-settings-sandbox-disable-risk-files-title"), &fl!("app-settings-sandbox-disable-risk-files-description")))
                .child(risk(&fl!("app-settings-sandbox-disable-risk-passwords-title"), &fl!("app-settings-sandbox-disable-risk-passwords-description")))
                .child(risk(&fl!("app-settings-sandbox-disable-risk-account-title"), &fl!("app-settings-sandbox-disable-risk-account-description")))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(Button::new("keep-sandbox").label(fl!("app-java-detection-cancel")).icon("x").on_click(|_, _, cx| close_modal(cx)))
                        .child(
                            Button::new("disable-sandbox")
                                .label(fl!("app-settings-sandbox-disable-confirm"))
                                .icon("shield")
                                .kind(ButtonKind::Colored(ButtonColor::Red))
                                .on_click(move |_, _, cx| {
                                    let _ = settings.update(cx, |this, cx| {
                                        this.update(|s| s.sandbox.mode = SandboxMode::Never, cx)
                                    });
                                    close_modal(cx);
                                }),
                        ),
                ),
        )
    }
}

/// "Clear the app cache?" confirmation.
struct ClearCacheModal;

impl Render for ClearCacheModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        ModalFrame::new(fl!("app-settings-troubleshooting-clear-cache-confirm-title")).width(px(544.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(24.))
                .child(div().text_color(t.base).child(fl!("app-settings-resource-management-app-cache-confirm-description")))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(Button::new("cancel-clear").label(fl!("app-java-detection-cancel")).icon("x").on_click(|_, _, cx| close_modal(cx)))
                        .child(
                            Button::new("confirm-clear")
                                .label(fl!("app-settings-troubleshooting-clear-cache"))
                                .icon("trash")
                                .kind(ButtonKind::Colored(ButtonColor::Red))
                                .on_click(|_, _, cx| {
                                    use theseus::prelude::CacheValueType as C;
                                    let types = vec![
                                        C::Project, C::ProjectV3, C::Version, C::User, C::Team, C::Organization,
                                        C::File, C::LoaderManifest, C::MinecraftManifest, C::Categories,
                                        C::ReportTypes, C::Loaders, C::GameVersions, C::DonationPlatforms,
                                        C::FileHash, C::FileUpdate, C::SearchResults, C::SearchResultsV3,
                                    ];
                                    crate::backend::run(async move { theseus::cache::purge_cache_types(&types).await })
                                        .detach_logged(cx);
                                    close_modal(cx);
                                }),
                        ),
                ),
        )
    }
}
