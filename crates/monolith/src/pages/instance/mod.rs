//! The Instance page (`pages/instance/layout.vue`): header, tabs, and the tab pages.

mod admonitions;
mod content;
mod export;
mod files;
mod header;
mod logs;
mod managed;
pub mod settings;
mod share;
mod worlds;

pub use header::create_shortcut;
pub use settings::open as instance_settings;
pub(crate) use files::format_bytes;

use futures::StreamExt as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use theseus::event::AppEvent;

use super::Crumb;
use crate::router::{InstanceTab, Route};
use crate::shell::replace_route;
use crate::store::Store;
use crate::theme::ActiveTheme as _;
use crate::ui::{AvatarSource, Button, ButtonKind, ModalFrame, Tabs, close_modal, open_modal};

pub struct InstancePage {
    store: Entity<Store>,
    id: String,
    tab: InstanceTab,
    content: Entity<content::ContentTab>,
    admonitions: Entity<admonitions::InstanceAdmonitions>,
    files: Option<Entity<files::FilesTab>>,
    screenshots: Option<Entity<crate::pages::screenshots::ScreenshotsPage>>,
    worlds: Option<Entity<worlds::WorldsTab>>,
    logs: Option<Entity<logs::LogsTab>>,
    share: Option<Entity<share::ShareTab>>,
    /// `can_active_user_use_shared_instances`, once known.
    can_share: bool,
    /// Set while `instance::run` is pending ("Starting...").
    starting: bool,
    /// Set after Stop is clicked until the process is gone ("Stopping...").
    stopping: bool,
}

impl InstancePage {
    pub fn new(route: Route, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let Route::Instance { id, tab } = route else { unreachable!("instance page for {route:?}") };
        cx.observe(&store, |this, store, cx| {
            if this.stopping && !store.read(cx).is_running(&this.id) {
                this.stopping = false;
            }
            cx.notify();
        })
        .detach();
        let content = cx.new(|cx| content::ContentTab::new(id.clone(), cx));
        let admonitions = cx.new(|cx| admonitions::InstanceAdmonitions::new(id.clone(), store.clone(), cx));
        let mut page = Self {
            store,
            id,
            tab,
            content,
            admonitions,
            files: None,
            screenshots: None,
            worlds: None,
            logs: None,
            share: None,
            can_share: false,
            starting: false,
            stopping: false,
        };
        page.ensure_tab(cx);
        page.check_sharing(cx);
        page
    }

    /// Asks theseus whether the signed-in Modrinth user may use shared instances (the Share tab).
    fn check_sharing(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(async { Ok(theseus::instance::can_active_user_use_shared_instances().await?) });
        cx.spawn(async move |this, cx| {
            let can = task.await.unwrap_or(false);
            this.update(cx, |this, cx| {
                this.can_share = can;
                cx.notify();
            })
        })
        .detach();
    }

    /// Whether this page can show `route` itself (e.g. a tab change), instead of being rebuilt.
    pub fn accepts(&mut self, route: &Route, cx: &mut Context<Self>) -> bool {
        match route {
            Route::Instance { id, tab } if *id == self.id => {
                self.tab = *tab;
                self.ensure_tab(cx);
                cx.notify();
                true
            }
            _ => false,
        }
    }

    fn ensure_tab(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        match self.tab {
            InstanceTab::Content => {}
            InstanceTab::Files => {
                if self.files.is_none() {
                    self.files = Some(cx.new(|cx| files::FilesTab::new(id, cx)));
                }
            }
            InstanceTab::Screenshots => {
                if self.screenshots.is_none() {
                    let store = self.store.clone();
                    self.screenshots =
                        Some(cx.new(|cx| crate::pages::screenshots::ScreenshotsPage::new(Some(id), false, store, cx)));
                }
            }
            InstanceTab::Worlds => {
                if self.worlds.is_none() {
                    self.worlds = Some(cx.new(|cx| worlds::WorldsTab::new(id, cx)));
                }
            }
            InstanceTab::Logs => {
                if self.logs.is_none() {
                    self.logs = Some(cx.new(|cx| logs::LogsTab::new(id, cx)));
                }
            }
            InstanceTab::Share => {
                if self.share.is_none() {
                    self.share = Some(cx.new(|cx| share::ShareTab::new(id, cx)));
                }
            }
        }
    }

    pub fn breadcrumbs(&self, cx: &App) -> Vec<Crumb> {
        let store = self.store.read(cx);
        match store.instance(&self.id) {
            Some(meta) => vec![
                Crumb::new(meta.instance.name.clone())
                    .avatar(AvatarSource::from_icon(meta.instance.icon_path.as_deref())),
            ],
            None => vec![Crumb::new(fl!("profile-details-label-loading-github-profile"))],
        }
    }

    /// Content that replaces the right sidebar's default sections, if any.
    pub fn sidebar(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }

    /// The tabs shown on instance pages, per the app's "show … tab" settings.
    fn visible_tabs(store: &Store, id: &str, can_share: bool) -> Vec<(InstanceTab, String, &'static str)> {
        let (files, screenshots, worlds) = store
            .settings
            .as_ref()
            .map(|s| (s.show_files_tab_in_instances, s.show_screenshots_tab_in_instances, s.show_worlds_tab_in_instances))
            .unwrap_or((true, false, true));
        let mut tabs = vec![(InstanceTab::Content, fl!("app-instance-tab-content"), "boxes")];
        if files {
            tabs.push((InstanceTab::Files, fl!("app-instance-tab-files"), "folder-open"));
        }
        if screenshots {
            tabs.push((InstanceTab::Screenshots, fl!("app-instance-tab-screenshots"), "image"));
        }
        if worlds {
            tabs.push((InstanceTab::Worlds, fl!("app-instance-tab-quickplay"), "play"));
        }
        tabs.push((InstanceTab::Logs, fl!("app-instance-tab-logs"), "terminal-square"));
        // The original shows Share to owners of local or owned shared instances, never for server projects.
        let shareable = store.instance(id).is_some_and(|meta| {
            !meta.quarantined
                && meta.shared_instance.as_ref().is_none_or(|s| s.role != theseus::prelude::SharedInstanceRole::Member)
                && !matches!(
                    meta.link,
                    theseus::prelude::InstanceLink::ServerProject { .. }
                        | theseus::prelude::InstanceLink::ServerProjectModpack { .. }
                )
        });
        if can_share && shareable {
            tabs.push((InstanceTab::Share, fl!("app-instance-tab-share"), "user-plus"));
        }
        tabs
    }

    /// `startInstance`: for a linked shared instance, refetches the update preview first. An
    /// unavailable error marks the instance unavailable instead of launching, and a member with
    /// an update pending gets "Update to play", which launches once the update has installed.
    pub(super) fn play(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let Some(meta) = store.instance(&self.id) else { return };
        if meta.launch_blocked || self.starting || store.is_running(&self.id) {
            return;
        }
        let member = meta.shared_instance.as_ref().is_some_and(|s| s.role == theseus::prelude::SharedInstanceRole::Member);
        let can_check = meta.shared_instance.is_some()
            && !meta.quarantined
            && !store.offline
            && !self.admonitions.read(cx).actions_locked(cx);
        if !can_check {
            self.launch(cx);
            return;
        }
        self.starting = true;
        cx.notify();
        let check = self.admonitions.update(cx, |admonitions, cx| admonitions.refresh_preview_for_launch(cx));
        cx.spawn(async move |this, cx| {
            let result = check.await;
            this.update(cx, |this, cx| {
                this.starting = false;
                cx.notify();
                let preview = match result {
                    Ok(preview) => preview,
                    Err(error) => {
                        if let Some(reason) = crate::pages::shared::unavailable_reason(&error) {
                            this.admonitions.update(cx, |a, cx| a.handle_unavailable(Some(reason), cx));
                            return;
                        }
                        crate::pages::shared::notify_error(cx, &error);
                        None
                    }
                };
                match preview.filter(|p| member && p.update_available) {
                    Some(preview) => {
                        let page = cx.weak_entity();
                        this.admonitions.update(cx, |a, cx| {
                            a.show_member_update(
                                preview,
                                move |cx| {
                                    let _ = page.update(cx, |page, cx| page.launch(cx));
                                },
                                cx,
                            )
                        });
                    }
                    None => this.launch(cx),
                }
            })
        })
        .detach();
    }

    /// `launchInstance`: errors go to the error modal (`handleSevereError`).
    fn launch(&mut self, cx: &mut Context<Self>) {
        let blocked = self.store.read(cx).instance(&self.id).is_none_or(|m| m.launch_blocked);
        if blocked || self.starting || !require_minecraft_account(cx) {
            return;
        }
        self.starting = true;
        cx.notify();
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            theseus::instance::run(&id, theseus::instance::QuickPlayType::None).await
        });
        let instance_id = self.id.clone();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.starting = false;
                if let Err(error) = result {
                    crate::ui::show_error(
                        &error,
                        crate::ui::ErrorContext { instance_id: Some(instance_id) },
                        cx,
                    );
                }
                cx.notify();
            })
        })
        .detach();
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        self.stopping = true;
        cx.notify();
        let id = self.id.clone();
        let task = crate::backend::run(async move { theseus::instance::kill(&id).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.stopping = false;
                    show_error(&fl!("monolith-instance-couldnt-stop-the-instance"), &error, cx);
                }
                cx.notify();
            })
        })
        .detach();
    }

    pub(super) fn repair(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move { theseus::install::install_existing_instance(id, true).await });
        cx.spawn(async move |_, cx| {
            if let Err(error) = task.await {
                cx.update(|cx| show_error(&fl!("monolith-instance-couldnt-repair-the-instance"), &error, cx));
            }
        })
        .detach();
    }
}

impl Render for InstancePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let Some(meta) = store.instance(&self.id).cloned() else {
            return div().id("instance-page").size_full().into_any_element();
        };
        let tabs = Self::visible_tabs(store, &self.id, self.can_share);
        // A hidden tab falls back to Content, like the original's redirect.
        if !tabs.iter().any(|(tab, ..)| *tab == self.tab) {
            self.tab = InstanceTab::Content;
        }
        let selected = tabs.iter().position(|(tab, ..)| *tab == self.tab).unwrap_or(0);
        let header = header::render(self, &meta, window, cx);

        let id = self.id.clone();
        let tab_ids: Vec<InstanceTab> = tabs.iter().map(|(tab, ..)| *tab).collect();
        let weak = cx.weak_entity();
        let mut nav = Tabs::new("instance-tabs", selected).on_select(move |i, _, _, cx| {
            let tab = tab_ids[i];
            let _ = weak.update(cx, |this, cx| {
                this.tab = tab;
                this.ensure_tab(cx);
                cx.notify();
            });
            replace_route(Route::Instance { id: id.clone(), tab }, cx);
        });
        for (_, label, icon) in &tabs {
            nav = nav.tab(label.clone(), Some(icon));
        }

        let fill = self.tab == InstanceTab::Logs;
        let body: AnyElement = match self.tab {
            InstanceTab::Content => self.content.clone().into_any_element(),
            InstanceTab::Files => self.files.clone().map(|e| e.into_any_element()).unwrap_or_else(|| div().into_any_element()),
            InstanceTab::Screenshots => {
                self.screenshots.clone().map(|e| e.into_any_element()).unwrap_or_else(|| div().into_any_element())
            }
            InstanceTab::Worlds => self.worlds.clone().map(|e| e.into_any_element()).unwrap_or_else(|| div().into_any_element()),
            InstanceTab::Logs => self.logs.clone().map(|e| e.into_any_element()).unwrap_or_else(|| div().into_any_element()),
            InstanceTab::Share => self.share.clone().map(|e| e.into_any_element()).unwrap_or_else(|| div().into_any_element()),
        };

        let selection_bar = match self.tab {
            InstanceTab::Content => self.content.update(cx, |content, cx| content.selection_bar(cx)),
            InstanceTab::Files => self.files.clone().and_then(|files| files.update(cx, |files, cx| files.floating_bar(cx))),
            _ => None,
        };
        let page = div()
            .id("instance-page")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_h_full()
                    .child(header)
                    .child(div().px(px(24.)).pb(px(16.)).flex().child(nav))
                    .child(div().px(px(24.)).child(self.admonitions.clone()))
                    .child(
                        div()
                            .px(px(24.))
                            .pb(px(24.))
                            .flex()
                            .flex_col()
                            .when(fill, |el| el.flex_1())
                            .child(body),
                    ),
            );
        let page = crate::ui::with_scrollbar(page, "instance-page-scrollbar", None, crate::ui::ScrollbarStyle::Native, window, cx);
        div().relative().size_full().child(page).children(selection_bar).into_any_element()
    }
}

/// Forwards theseus events to `f` for as long as the entity lives.
pub(super) fn listen<T: 'static>(cx: &mut Context<T>, f: impl Fn(&mut T, &AppEvent, &mut Context<T>) + 'static) {
    let mut rx = theseus::EventState::get().subscribe();
    let (tx, mut events) = futures::channel::mpsc::unbounded();
    let forwarder = crate::backend::runtime().spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if tx.unbounded_send(event).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    cx.spawn(async move |this, cx| {
        while let Some(event) = events.next().await {
            if this.update(cx, |this, cx| f(this, &event, cx)).is_err() {
                break;
            }
        }
        forwarder.abort();
    })
    .detach();
}

/// Whether an event says this instance's files or metadata changed.
pub(super) fn is_instance_event(event: &AppEvent, id: &str) -> bool {
    matches!(event, AppEvent::Instance(payload) if payload.instance_id == id)
}

/// `EmptyState.vue`: dotted backdrop, 72px icon, heading, description, and action buttons.
pub(super) fn empty_state(
    icon: &str,
    heading: &str,
    description: &str,
    actions: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let t = cx.theme();
    div()
        .relative()
        .mx_auto()
        .w_full()
        .max_w(px(448.))
        .flex()
        .flex_col()
        .items_center()
        .px(px(16.))
        .pt(px(160.))
        .pb(px(63.))
        .child(crate::pages::home::dot_pattern(px(-31.)))
        .child(crate::ui::icon_sized(icon, px(72.), t.base))
        .child(
            div()
                .mt(px(24.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(crate::ui::heading(heading.to_string(), cx))
                .child(
                    div()
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .text_color(t.base)
                        .text_center()
                        .child(description.to_string()),
                ),
        )
        .when(!actions.is_empty(), |el| {
            el.child(div().mt(px(24.)).flex().flex_wrap().justify_center().gap(px(8.)).children(actions))
        })
        .into_any_element()
}

/// A `DropdownFilterBar` quick-filter pill (compact): an `sm` ButtonFrame with `h-8 !px-3 !rounded-xl
/// !gap-1.5 !font-medium`, outlined with primary text when off and `base` (surface-4, contrast) when on.
pub(super) fn quick_filter(id: impl Into<gpui::ElementId>, label: &str, icon: Option<&str>, on: bool, cx: &App) -> gpui::Stateful<gpui::Div> {
    let t = cx.theme();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(12.))
        .rounded(px(12.))
        .border_1()
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(if on { t.contrast } else { t.base })
        .cursor_pointer()
        .when(on, |el| el.bg(t.surface_4).border_color(gpui::transparent_black()))
        .when(!on, |el| el.border_color(t.surface_5))
        .hover(|s| s.bg(t.surface_4))
        .when_some(icon, |el, icon| el.child(crate::ui::icon_sized(icon, px(16.), t.base)))
        .child(label.to_string())
}

/// `FloatingActionBar.vue`: a raised bar pinned to the bottom of the page.
pub(super) fn floating_bar(id: &'static str, left: AnyElement, right: AnyElement, cx: &App) -> AnyElement {
    let t = cx.theme();
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .p(px(16.))
        .flex()
        .justify_center()
        .child(
            div()
                .id(id)
                .occlude()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w(px(560.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(20.))
                .bg(t.surface_3)
                .border_1()
                .border_color(t.surface_5)
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.3)).blur_radius(px(3.)),
                    gpui::BoxShadow::new(px(0.), px(6.), gpui::hsla(0., 0., 0., 0.15)).blur_radius(px(10.)),
                ])
                .child(left)
                .child(right),
        )
        .into_any_element()
}

/// `SplitButton`: a primary button joined to a menu button (`ButtonGroup`: squared inner corners, 1px seam).
pub(super) fn split_button(main: Button, menu: Button) -> gpui::Div {
    div().flex().items_center().gap(px(1.)).child(main.square_right()).child(menu.square_left())
}

/// Shows "Minecraft required" and returns false when no Minecraft account is signed in.
pub(super) fn require_minecraft_account(cx: &mut App) -> bool {
    if crate::shell::store(cx).read(cx).active_account().is_some() {
        return true;
    }
    let view = cx.new(|_| MinecraftRequiredModal);
    open_modal(view, cx);
    false
}

/// `MinecraftRequiredModal` (the original's Steve artwork is omitted).
pub struct MinecraftRequiredModal;

impl Render for MinecraftRequiredModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        ModalFrame::new(fl!("minecraft-required-header")).width(px(544.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(24.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .text_size(px(20.))
                                .line_height(px(28.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.contrast)
                                .child(fl!("minecraft-required-description-header")),
                        )
                        .child(div().text_color(t.secondary).child(
                            fl!("minecraft-required-description"),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div().flex_1().child(
                                Button::new("mc-required-support")
                                    .label(fl!("minecraft-required-get-support"))
                                    .icon("messages-square")
                                    .full_width()
                                    .on_click(|_, _, _| {
                                        let _ = open::that_detached("https://support.modrinth.com");
                                    }),
                            ),
                        )
                        .child(
                            div().flex_1().child(
                                Button::new("mc-required-sign-in")
                                    .label(fl!("minecraft-required-sign-in"))
                                    .kind(ButtonKind::Colored(crate::ui::ButtonColor::Brand))
                                    .full_width()
                                    .on_click(|_, window, cx| {
                                        close_modal(cx);
                                        crate::pages::accounts::minecraft_sign_in(window, cx);
                                    }),
                            ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .gap(px(4.))
                        .text_size(px(14.))
                        .text_color(t.secondary)
                        .child(fl!("minecraft-required-dont-have-account"))
                        .child(
                            div()
                                .id("mc-required-get")
                                .text_color(t.blue)
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .on_click(|_, _, _| {
                                    let _ = open::that_detached("https://www.minecraft.net/store/minecraft-java-bedrock-edition-pc");
                                })
                                .child(fl!("minecraft-required-get-minecraft")),
                        ),
                ),
        )
    }
}

/// A modal with an error message and a Close button (`ErrorModal.vue`, simplified).
pub struct ErrorModal {
    title: SharedString,
    message: SharedString,
}

pub fn show_error(title: &str, error: &anyhow::Error, cx: &mut App) {
    let view = cx.new(|_| ErrorModal { title: title.to_string().into(), message: format!("{error:#}").into() });
    open_modal(view, cx);
}

impl Render for ErrorModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        ModalFrame::new(self.title.clone())
            .width(px(560.))
            .child(div().text_color(t.base).child(self.message.clone()))
            .actions(
                div().flex().justify_end().child(
                    Button::new("error-close")
                        .label(fl!("button-close"))
                        .icon("x")
                        .kind(ButtonKind::Base)
                        .on_click(|_, _, cx| close_modal(cx)),
                ),
            )
    }
}
