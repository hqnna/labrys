//! `ContentUpdaterModal` (`content-tab/components/modals/content-updater-modal`): a version list with
//! the selected version's changelog, used to update, switch, or pick a version that doesn't match.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use theseus::prelude::Version;

use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, InputEvent, InputFrame, MarkdownDoc, MarkdownView,
    ModalFrame, TextInput, TooltipExt as _, capitalize, close_modal, icon_sized, open_modal, spinner,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UpdaterMode {
    /// "Update version" (or "Switch version" with `switch`).
    Version { switch: bool },
    /// "Choose version": nothing matches the instance; any version can be installed anyway.
    IncompatibilityWarning,
}

type OnConfirm = Rc<dyn Fn(Version, &mut Window, &mut App)>;

pub struct UpdaterOptions {
    pub project_id: String,
    pub project_type: String,
    pub project_name: String,
    pub icon_url: Option<String>,
    pub game_version: String,
    pub loader: String,
    pub current_version: Option<String>,
    /// The version selected when the modal opens (defaults to the current one, then the newest).
    pub initial_version: Option<String>,
    pub mode: UpdaterMode,
    /// Replaces the footer warning (`warning` prop).
    pub warning: Option<String>,
}

pub struct ContentUpdaterModal {
    opts: UpdaterOptions,
    versions: Option<Result<Vec<Version>, String>>,
    search: Entity<TextInput>,
    hide_incompatible: bool,
    selected: Option<String>,
    /// Changelogs by version id; `None` while loading.
    changelogs: HashMap<String, Option<Option<MarkdownDoc>>>,
    on_confirm: OnConfirm,
}

/// `versionMatchesCompatibilityTarget`.
pub fn version_compatible(version: &Version, project_type: &str, game_version: &str, loader: &str) -> bool {
    if game_version.is_empty() || !version.game_versions.iter().any(|g| g == game_version) {
        return false;
    }
    match project_type {
        "datapack" => version.loaders.iter().any(|l| l == "datapack"),
        "resourcepack" | "shader" | "world" => true,
        "modpack" if version.loaders.iter().all(|l| l == "mrpack") => true,
        _ => loader.is_empty() || loader == "vanilla" || version.loaders.iter().any(|l| l == loader),
    }
}

pub fn open(opts: UpdaterOptions, on_confirm: impl Fn(Version, &mut Window, &mut App) + 'static, cx: &mut App) {
    let view = cx.new(|cx| ContentUpdaterModal::new(opts, Rc::new(on_confirm), cx));
    open_modal(view, cx);
}

impl ContentUpdaterModal {
    fn new(opts: UpdaterOptions, on_confirm: OnConfirm, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("instances-updater-modal-search-placeholder"), cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let project_id = opts.project_id.clone();
        let task = crate::backend::run(async move {
            let mut versions = theseus::cache::get_project_versions(&project_id, None).await?.unwrap_or_default();
            versions.sort_by_key(|v| std::cmp::Reverse(v.date_published));
            Ok(versions)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(versions) => {
                        let initial = this
                            .opts
                            .initial_version
                            .clone()
                            .or_else(|| this.opts.current_version.clone())
                            .filter(|id| versions.iter().any(|v| &v.id == id))
                            .or_else(|| versions.first().map(|v| v.id.clone()));
                        this.versions = Some(Ok(versions));
                        if let Some(id) = initial {
                            this.select(id, cx);
                        }
                    }
                    Err(error) => this.versions = Some(Err(format!("{error:#}"))),
                }
                cx.notify();
            })
        })
        .detach();
        let warning_mode = opts.mode == UpdaterMode::IncompatibilityWarning;
        let modpack = opts.project_type == "modpack";
        Self {
            opts,
            versions: None,
            search,
            hide_incompatible: !warning_mode && !modpack,
            selected: None,
            changelogs: HashMap::new(),
            on_confirm,
        }
    }

    fn select(&mut self, id: String, cx: &mut Context<Self>) {
        self.selected = Some(id.clone());
        cx.notify();
        if self.changelogs.contains_key(&id) {
            return;
        }
        // Version lists come without changelogs; fetch the full version.
        let listed = self.version(&id).and_then(|v| v.changelog.clone()).filter(|c| !c.is_empty());
        if let Some(changelog) = listed {
            self.changelogs.insert(id, Some(Some(MarkdownDoc::parse(&changelog))));
            return;
        }
        self.changelogs.insert(id.clone(), None);
        let fetch = id.clone();
        let task = crate::backend::run(async move { Ok(theseus::cache::get_version(&fetch, None).await?) });
        cx.spawn(async move |this, cx| {
            let changelog = task.await.ok().flatten().and_then(|v| v.changelog).filter(|c| !c.trim().is_empty());
            this.update(cx, |this, cx| {
                this.changelogs.insert(id, Some(changelog.map(|c| MarkdownDoc::parse(&c))));
                cx.notify();
            })
        })
        .detach();
    }

    fn version(&self, id: &str) -> Option<&Version> {
        self.versions.as_ref()?.as_ref().ok()?.iter().find(|v| v.id == id)
    }

    fn compatible(&self, version: &Version) -> bool {
        version_compatible(version, &self.opts.project_type, &self.opts.game_version, &self.opts.loader)
    }

    fn warning_mode(&self) -> bool {
        self.opts.mode == UpdaterMode::IncompatibilityWarning
    }

    fn modpack(&self) -> bool {
        self.opts.project_type == "modpack"
    }

    fn header(&self) -> String {
        match self.opts.mode {
            UpdaterMode::IncompatibilityWarning => fl!("instances-updater-modal-incompatibility-warning-header"),
            _ if self.modpack() => fl!("instances-updater-modal-header-modpack"),
            UpdaterMode::Version { switch: true } => fl!("instances-updater-modal-header-switch"),
            UpdaterMode::Version { switch: false } => fl!("instances-updater-modal-header"),
        }
    }

    fn filtered(&self, cx: &App) -> Vec<Version> {
        let Some(Ok(versions)) = &self.versions else { return Vec::new() };
        let query = self.search.read(cx).text().to_lowercase();
        let warning_mode = self.warning_mode();
        versions
            .iter()
            .filter(|v| {
                query.is_empty()
                    || v.name.to_lowercase().contains(&query)
                    || v.version_number.to_lowercase().contains(&query)
                    || (warning_mode
                        && v.loaders.iter().chain(v.game_versions.iter()).any(|s| s.to_lowercase().contains(&query)))
            })
            .filter(|v| {
                warning_mode
                    || self.modpack()
                    || !self.hide_incompatible
                    || Some(&v.id) == self.opts.current_version.as_ref()
                    || Some(&v.id) == self.selected.as_ref()
                    || Some(&v.id) == self.opts.initial_version.as_ref()
                    || self.compatible(v)
            })
            .cloned()
            .collect()
    }

    fn version_row(&self, i: usize, version: &Version, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected.as_deref() == Some(version.id.as_str());
        let current = self.opts.current_version.as_deref() == Some(version.id.as_str());
        let incompatible = !current && !self.modpack() && !self.compatible(version);
        let show_badge = !self.warning_mode() && (current || incompatible);
        let id = version.id.clone();
        div()
            .id(("updater-version", i))
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .h(px(40.))
            .px(px(16.))
            .rounded(px(12.))
            .cursor_pointer()
            .when(selected, |el| el.bg(t.brand_highlight))
            .when(!selected, |el| el.hover(|s| s.bg(t.surface_4)))
            .on_click(cx.listener(move |this, _, _, cx| this.select(id.clone(), cx)))
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(channel_indicator_sm(&version.version_type, t))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .child(version.version_number.clone()),
                    ),
            )
            .when(show_badge, |el| {
                el.child(if current {
                    badge(&fl!("instances-updater-modal-badge-current"), t.base, t.surface_4, t.surface_5).into_any_element()
                } else {
                    div()
                        .id(("updater-incompatible", i))
                        .flex_none()
                        .p(px(4.))
                        .rounded_full()
                        .border_1()
                        .border_color(t.orange)
                        .bg(t.orange_bg)
                        .tooltip_text(fl!("instances-updater-modal-badge-incompatible"))
                        .child(icon_sized("circle-alert", px(16.), t.orange))
                        .into_any_element()
                })
            })
            .into_any_element()
    }

    fn details(&self, window: &mut Window, t: &Theme, cx: &mut App) -> AnyElement {
        let Some(version) = self.selected.as_deref().and_then(|id| self.version(id)) else {
            let loading = self.versions.as_ref().is_none_or(|v| v.as_ref().is_ok_and(|v| !v.is_empty()));
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .bg(t.surface_1)
                .text_color(t.secondary)
                .when(loading, |el| {
                    el.child(spinner("updater-changelog-loading", px(24.), t.secondary))
                        .child(div().text_size(px(14.)).child(fl!("instances-updater-modal-loading-changelog")))
                })
                .when(!loading, |el| el.child(fl!("instances-updater-modal-select-version")))
                .into_any_element();
        };
        let (fg, bg) = channel_colors(&version.version_type, t);
        let game = if self.warning_mode() {
            match crate::pages::browse::data::tags(cx) {
                Some(tags) => crate::ui::format_versions_for_display(&version.game_versions, &tags.version_tags()),
                None => version.game_versions.clone(),
            }
            .join(", ")
        } else {
            version.game_versions.first().cloned().unwrap_or_default()
        };
        let meta = [capitalize(version.loaders.first().map(String::as_str).unwrap_or("")), game]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let date = crate::i18n::format_date(version.date_published, crate::i18n::DateStyle::Long);
        // The modal is 928px wide minus the 300px list and the divider; 16px padding on both sides.
        let width = (px(928.).min(window.viewport_size().width - px(96.)) - px(301.) - px(32.)).max(px(200.));
        let body: AnyElement = match self.changelogs.get(&version.id) {
            None | Some(None) => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(spinner("updater-changelog-spinner", px(24.), t.secondary))
                .child(div().text_size(px(14.)).text_color(t.secondary).child(fl!("instances-updater-modal-loading-changelog")))
                .into_any_element(),
            Some(Some(Some(doc))) => MarkdownView::new(format!("updater-changelog-{}", version.id), doc, width).into_any_element(),
            Some(Some(None)) => div().italic().text_color(t.secondary).child(fl!("instances-updater-modal-no-changelog")).into_any_element(),
        };
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(t.surface_1)
            .child(
                div()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(20.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.contrast)
                                            .child(version.version_number.clone()),
                                    )
                                    .child(badge(&capitalize(&version.version_type), fg, bg, fg)),
                            )
                            .child(div().font_weight(FontWeight::MEDIUM).text_color(t.base).child(date)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.base)
                            .child(div().flex().items_center().gap(px(8.)).child(icon_sized("file-text", px(24.), t.base)).child(fl!("app-update-popup-changelog")))
                            .child(div().size(px(6.)).rounded_full().bg(t.divider))
                            .child(meta),
                    ),
            )
            .child(div().h(px(1.)).bg(t.divider))
            .child(crate::ui::with_scrollbar(
                div().id("updater-changelog").flex_1().min_h_0().overflow_y_scroll().p(px(16.)).child(body),
                "updater-changelog-scrollbar",
                None,
                crate::ui::ScrollbarStyle::Native,
                window,
                cx,
            ))
            .into_any_element()
    }
}

fn channel_colors(channel: &str, t: &Theme) -> (gpui::Hsla, gpui::Hsla) {
    match channel {
        "beta" => (t.orange, t.orange_bg),
        "alpha" => (t.red, t.red_bg),
        _ => (t.green, t.green_bg),
    }
}

/// `VersionChannelIndicator size="sm"`: a 28px circle with R/B/A.
fn channel_indicator_sm(channel: &str, t: &Theme) -> impl IntoElement {
    let (color, _) = channel_colors(channel, t);
    let letter = match channel {
        "beta" => "B",
        "alpha" => "A",
        _ => "R",
    };
    div()
        .size(px(28.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(color.opacity(0.15))
        .text_color(color)
        .text_size(px(12.))
        .font_weight(FontWeight::BOLD)
        .child(letter)
}

fn badge(label: &str, fg: gpui::Hsla, bg: gpui::Hsla, border: gpui::Hsla) -> impl IntoElement {
    div()
        .flex_none()
        .px(px(10.))
        .py(px(2.))
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label.to_string())
}

impl Render for ContentUpdaterModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let filtered = self.filtered(cx);
        let mut list = div().flex().flex_col().gap(px(6.));
        match &self.versions {
            None => {
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .py(px(48.))
                        .child(spinner("updater-loading", px(32.), t.secondary))
                        .child(div().text_size(px(14.)).text_color(t.secondary).child(fl!("instances-updater-modal-loading-versions"))),
                );
            }
            Some(Err(error)) => list = list.child(div().p(px(16.)).text_color(t.red).child(error.clone())),
            Some(Ok(_)) => {
                for (i, version) in filtered.iter().enumerate() {
                    list = list.child(self.version_row(i, version, &t, cx));
                }
                if filtered.is_empty() {
                    list = list.child(
                        div().p(px(16.)).text_center().text_size(px(14.)).text_color(t.secondary).child(fl!("instances-updater-modal-no-versions")),
                    );
                }
            }
        }
        let show_toggle = !self.modpack() && !self.warning_mode();
        let hidden = self.hide_incompatible;
        let left = div()
            .relative()
            .w(px(300.))
            .flex_none()
            .flex()
            .flex_col()
            .bg(t.surface_3)
            .child(div().p(px(16.)).pb(px(8.)).child(InputFrame::new(&self.search).icon("search")))
            .child(crate::ui::with_scrollbar(
                div()
                    .id("updater-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(16.))
                    .pb(px(if show_toggle { 64. } else { 16. }))
                    .child(list),
                "updater-list-scrollbar",
                None,
                crate::ui::ScrollbarStyle::Native,
                window,
                cx,
            ))
            .when(show_toggle, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(96.))
                        .pb(px(12.))
                        .flex()
                        .items_end()
                        .justify_center()
                        .bg(gpui::linear_gradient(
                            180.,
                            gpui::linear_color_stop(t.surface_3.opacity(0.), 0.),
                            gpui::linear_color_stop(t.surface_3, 0.7),
                        ))
                        .child(
                            Button::new("updater-toggle-incompatible")
                                .label(if hidden { fl!("instances-updater-modal-show-incompatible") } else { fl!("instances-updater-modal-hide-incompatible") })
                                .icon(if hidden { "eye" } else { "eye-off" })
                                .kind(ButtonKind::Quiet(None))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.hide_incompatible = !this.hide_incompatible;
                                    cx.notify();
                                })),
                        ),
                )
            });
        let details = self.details(window, &t, cx);

        let selected = self.selected.as_deref().and_then(|id| self.version(id)).cloned();
        let warning_mode = self.warning_mode();
        let current = self.opts.current_version.clone();
        let is_downgrade = match (&selected, current.as_deref().and_then(|id| self.version(id))) {
            (Some(s), Some(c)) => s.date_published < c.date_published,
            _ => false,
        };
        let number = selected.as_ref().map(|v| v.version_number.clone()).unwrap_or_else(|| "...".into());
        let label = if warning_mode {
            fl!("instances-updater-modal-install-anyway")
        } else if is_downgrade {
            fl!("instances-updater-modal-downgrade-to", version = number.to_string())
        } else if matches!(self.opts.mode, UpdaterMode::Version { switch: true }) {
            fl!("instances-updater-modal-switch-to", version = number.to_string())
        } else {
            fl!("instances-updater-modal-update-to", version = number.to_string())
        };
        let disabled = selected.is_none() || (!warning_mode && selected.as_ref().map(|v| &v.id) == current.as_ref());
        let show_warning = !self.modpack() || warning_mode;
        let warning = self.opts.warning.clone().unwrap_or_else(|| {
            if warning_mode {
                fl!("instances-updater-modal-incompatibility-warning").into()
            } else {
                fl!("instances-updater-modal-warning-app").into()
            }
        });
        let on_confirm = self.on_confirm.clone();
        let footer = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .p(px(16.))
            .border_t_1()
            .border_color(t.surface_4)
            .when(show_warning, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .max_w(px(500.))
                        .items_center()
                        .gap(px(8.))
                        .line_height(px(18.))
                        .text_color(t.orange)
                        .child(icon_sized("triangle-alert", px(24.), t.orange))
                        .child(div().flex_1().min_w_0().child(SharedString::from(warning))),
                )
            })
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_none()
                    .gap(px(8.))
                    .child(
                        Button::new("updater-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("updater-confirm")
                            .label(label)
                            .icon("download")
                            .kind(ButtonKind::Colored(if warning_mode { ButtonColor::Orange } else { ButtonColor::Brand }))
                            .disabled(disabled)
                            .on_click(move |_, window, cx| {
                                if let Some(version) = selected.clone() {
                                    close_modal(cx);
                                    on_confirm(version, window, cx);
                                }
                            }),
                    ),
            );

        let title = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .when_some(self.opts.icon_url.clone(), |el, url| {
                el.child(
                    Avatar::new(AvatarSource::from_icon(Some(&url)), px(48.)).tint_by(self.opts.project_name.clone()),
                )
            })
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_color(t.contrast)
                    .child(self.header()),
            );
        let body_h = px(550.).min(window.viewport_size().height - px(272.)).max(px(200.));
        ModalFrame::new(self.header())
            .title_element(title)
            .width(px(928.))
            .flush()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .h(body_h)
                            .child(left)
                            .child(div().w(px(1.)).bg(t.divider))
                            .child(details),
                    )
                    .child(footer),
            )
    }
}
