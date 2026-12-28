//! Port of `app/shell/title-bar`: wordmark, history, breadcrumbs, action bar, window controls.

use std::cell::Cell;

use gpui::{
    Anchor, App, AppContext as _, Bounds, Context, Entity, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window,
    anchored, canvas, deferred, div, point, prelude::FluentBuilder as _, px,
};
use theseus::event::LoadingBarType;

use super::{Shell, TITLE_BAR_HEIGHT, navigate};
use crate::router::{InstanceTab, Route};
use crate::store::Store;
use crate::theme::ActiveTheme as _;
use crate::ui::{self, Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ProgressItem, TooltipExt as _, icon_sized};

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let t = cx.theme().clone();
    let can_back = shell.router.can_back();
    let can_forward = shell.router.can_forward();
    let crumbs = shell.page.breadcrumbs(cx);
    let crumb_count = crumbs.len();

    let history_button = |id: &'static str, icon: &'static str, _label: String, enabled: bool| {
        // A 28px circle with a 1px surface-4 border inside a 1px surface-5 ring.
        div()
            .id(id)
            .flex_none()
            .size(px(30.))
            .m(px(-1.))
            .rounded_full()
            .border_1()
            .border_color(t.surface_5)
            .when(enabled, |el| el.cursor_pointer().hover(|s| s.bg(t.surface_4)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(t.surface_4)
                    .child(icon_sized(icon, px(16.), t.base).opacity(if enabled { 1. } else { 0.2 })),
            )
    };

    let breadcrumbs = div().min_w_0().overflow_hidden().pl(px(16.)).child(
        div().flex().items_center().gap(px(8.)).pr(px(16.)).children(crumbs.into_iter().enumerate().flat_map(
            |(i, crumb)| {
                let last = i + 1 == crumb_count;
                let mut items = Vec::new();
                if i > 0 {
                    items.push(icon_sized("chevron-right", px(20.), t.base).into_any_element());
                }
                let route = crumb.route.clone();
                items.push(
                    div()
                        .id(("crumb", i))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .font_weight(FontWeight::MEDIUM)
                        .whitespace_nowrap()
                        .text_color(if last { t.contrast } else { t.base })
                        .when(!last && route.is_some(), |el| {
                            el.cursor_pointer()
                                .hover(|s| s.text_color(t.contrast))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(move |_, _, cx| {
                                    if let Some(route) = route.clone() {
                                        navigate(route, cx);
                                    }
                                })
                        })
                        .when_some(crumb.icon, |el, icon| el.child(icon_sized(icon, px(20.), t.base)))
                        .when_some(crumb.avatar, |el, avatar| {
                            el.child(
                                Avatar::new(avatar, px(20.))
                                    .radius(px(6.))
                                    .raised()
                                    .tint_by(crumb.label.clone()),
                            )
                        })
                        .child(crumb.label)
                        .into_any_element(),
                );
                items
            },
        )),
    );

    let left = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .overflow_hidden()
        .p(px(8.))
        .child(wordmark(cx))
        .child(
            div()
                .ml(px(8.))
                .flex()
                .gap(px(8.))
                .child(history_button("back", "chevron-left", fl!("app-navigation-go-back"), can_back).on_click(
                    cx.listener(|shell, _, _, cx| shell.back(cx)),
                ))
                .child(
                    history_button("forward", "chevron-right", fl!("app-navigation-go-forward"), can_forward)
                        .on_click(cx.listener(|shell, _, _, cx| shell.forward(cx))),
                ),
        )
        .child(breadcrumbs);

    let right = div()
        .flex()
        .flex_none()
        .items_center()
        .child(div().flex().mr(px(12.)).child(action_bar(shell, cx)))
        .child(window_controls(window, cx));

    div()
        .id("title-bar")
        .flex()
        .flex_none()
        .h(TITLE_BAR_HEIGHT)
        .pl(px(4.))
        .bg(t.surface_3)
        .on_mouse_down(MouseButton::Left, cx.listener(|shell, event: &gpui::MouseDownEvent, window, _| {
            if event.click_count == 2 {
                window.zoom_window();
            } else {
                shell.drag_pending = true;
            }
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(|shell, _, _, _| shell.drag_pending = false))
        .on_mouse_move(cx.listener(|shell, _, window, _| {
            if shell.drag_pending {
                shell.drag_pending = false;
                window.start_window_move();
            }
        }))
        .child(left)
        .child(right)
}

/// The Labrys wordmark, standing in for Modrinth's `TextLogo`.
fn wordmark(cx: &App) -> impl IntoElement {
    let t = cx.theme();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .h(px(28.))
        .child(icon_sized("labrys-mark", px(28.), t.brand))
        .child(
            div()
                .text_size(px(25.))
                .line_height(px(28.))
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_color(t.contrast)
                .child("labrys"),
        )
}

/// The "Downloads" popup items (`refreshLoadingBars`): loading bars except the kinds the
/// download manager already shows.
pub fn download_items(store: &Store) -> Vec<ProgressItem> {
    let mut bars: Vec<_> = store
        .loading
        .values()
        .filter(|bar| {
            !matches!(
                bar.event,
                LoadingBarType::LauncherUpdate { .. }
                    | LoadingBarType::JavaDownload { .. }
                    | LoadingBarType::PackFileDownload { .. }
                    | LoadingBarType::PackDownload { .. }
                    | LoadingBarType::MinecraftDownload { .. }
                    | LoadingBarType::CopyInstance { .. }
            )
        })
        .collect();
    bars.sort_by(|a, b| a.loader_uuid.cmp(&b.loader_uuid));
    bars.into_iter()
        .map(|bar| {
            let (title, instance_id, icon) = match &bar.event {
                LoadingBarType::ZipExtract { instance_id, instance_name }
                | LoadingBarType::PackExport { instance_id, instance_name } => {
                    (instance_name.clone(), Some(instance_id.clone()), None)
                }
                LoadingBarType::PackImport { pack_name } => (pack_name.clone(), None, None),
                _ => (String::new(), None, None::<String>),
            };
            let icon = icon
                .or_else(|| {
                    instance_id
                        .as_deref()
                        .and_then(|id| store.instance(id))
                        .and_then(|i| i.instance.icon_path.clone())
                });
            ProgressItem {
                key: bar.loader_uuid.clone().into(),
                title: if title.is_empty() { fl!("app-action-bar-downloads").into() } else { title.into() },
                text: bar.message.clone().into(),
                icon: AvatarSource::from_icon(icon.as_deref()),
                progress: bar.fraction.unwrap_or(0.) as f32,
                waiting: bar.fraction.is_none(),
            }
        })
        .collect()
}

/// `action-bar.vue`: download manager, downloads toggle, offline indicator, running instances.
fn action_bar(shell: &Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let t = cx.theme().clone();
    let store = shell.store.read(cx);
    let offline = store.offline;
    let keys: Vec<SharedString> = download_items(store).into_iter().map(|item| item.key).collect();
    let notifications = ui::notifications(cx);
    let hidden = keys.iter().filter(|k| notifications.read(cx).is_download_hidden(k)).count();
    let label = if hidden > 0 { fl!("app-action-bar-show-downloads") } else { fl!("app-action-bar-hide-downloads") };
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .children(super::downloads::bar(&shell.downloads, cx))
        .when(!keys.is_empty(), |el| {
            el.child(
                Button::icon_button("toggle-downloads", "download", &label)
                    .kind(ButtonKind::Quiet(if hidden > 0 { Some(ButtonColor::Brand) } else { None }))
                    .on_click(move |_, _, cx| {
                        let keys = keys.clone();
                        ui::notifications(cx).update(cx, |n, cx| n.toggle_downloads(&keys, cx))
                    }),
            )
        })
        .when(offline, |el| {
            el.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(icon_sized("unplug", px(20.), t.secondary))
                    .child(div().text_size(px(14.)).text_color(t.contrast).child(fl!("app-action-bar-offline"))),
            )
        })
        .child(running_pill(shell, cx))
}

thread_local! {
    static RUNNING_TOGGLE_BOUNDS: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
}

/// A bare `StopCircleIcon` / `TerminalSquareIcon` button from the running pill.
fn pill_icon(id: SharedString, icon: &'static str, label: String, color: Hsla) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .tooltip_text(label)
        .child(icon_sized(icon, px(20.), color))
}

fn stop_process(uuid: uuid::Uuid, cx: &mut App) {
    let task = crate::backend::run(async move { theseus::process::kill(uuid).await });
    cx.spawn(async move |cx| {
        if let Err(error) = task.await {
            let _ = cx.update(|cx| ui::notify_error(cx, &error));
        }
        let _ = cx.update(|cx| super::store(cx).update(cx, |store, cx| store.refresh_processes(cx)));
    })
    .detach();
}

fn view_logs(id: String, cx: &mut App) {
    navigate(Route::Instance { id, tab: InstanceTab::Logs }, cx);
}

fn running_pill(shell: &Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let t = cx.theme().clone();
    let store = shell.store.read(cx);
    let pill = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .py(px(6.))
        .px(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(t.surface_5)
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(FontWeight::MEDIUM);
    let processes: Vec<_> = store.processes.iter().filter(|p| store.instance(&p.instance_id).is_some()).collect();
    let selected = processes
        .iter()
        .find(|p| Some(p.uuid) == shell.selected_process)
        .or(processes.first())
        .copied();
    let Some(process) = selected else {
        return pill
            .child(div().size(px(8.)).rounded_full().bg(t.secondary))
            .child(div().text_color(t.secondary).child(fl!("app-action-bar-no-instances-running")));
    };
    let name = store.instance(&process.instance_id).map(|i| i.instance.name.clone()).unwrap_or_default();
    let id = process.instance_id.clone();
    let logs_id = id.clone();
    let uuid = process.uuid;
    let many = processes.len() > 1;
    let open = many && RUNNING_MENU_OPEN.get() && ui::overlay(cx).read(cx).popover_open();
    let contrast = t.contrast;
    pill.child(icon_sized("online-indicator", px(16.), t.brand))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_color(t.contrast)
                .child(
                    div()
                        .id("running-name")
                        .cursor_pointer()
                        .hover(|s| s.underline())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .tooltip_text(fl!("app-action-bar-view-instance"))
                        .on_click(move |_, _, cx| {
                            navigate(Route::Instance { id: id.clone(), tab: InstanceTab::Content }, cx)
                        })
                        .child(name),
                )
                .when(many, |el| {
                    let shell_handle = cx.entity().downgrade();
                    el.child(
                        div()
                            .id("running-more")
                            .group("running-more")
                            .relative()
                            .flex()
                            .size(px(24.))
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover(t.surface_4)))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .tooltip_text(if open {
                                fl!("app-action-bar-hide-more-running-instances")
                            } else {
                                fl!("app-action-bar-show-more-running-instances")
                            })
                            .on_click(move |_, _, cx| toggle_running_menu(shell_handle.clone(), cx))
                            .child(
                                canvas(|b, _, _| RUNNING_TOGGLE_BOUNDS.set(Some(b)), |_, _, _, _| {})
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size_full(),
                            )
                            .child(
                                icon_sized("dropdown", px(16.), t.base)
                                    .group_hover("running-more", move |s| s.text_color(contrast))
                                    .with_transformation(gpui::Transformation::rotate(gpui::radians(
                                        if open { std::f32::consts::PI } else { 0. },
                                    ))),
                            ),
                    )
                }),
        )
        .child(
            pill_icon("stop-running".into(), "stop-circle", fl!("app-action-bar-stop-instance"), t.red)
                .on_click(move |_, _, cx| stop_process(uuid, cx)),
        )
        .child(
            pill_icon("view-logs".into(), "terminal-square", fl!("app-action-bar-view-logs"), t.secondary)
                .on_click(move |_, _, cx| view_logs(logs_id.clone(), cx)),
        )
}

thread_local! {
    static RUNNING_MENU_OPEN: Cell<bool> = const { Cell::new(false) };
}

fn toggle_running_menu(shell: WeakEntity<Shell>, cx: &mut App) {
    if RUNNING_MENU_OPEN.get() && ui::overlay(cx).read(cx).popover_open() {
        RUNNING_MENU_OPEN.set(false);
        ui::close_menu(cx);
        return;
    }
    let Some(trigger) = RUNNING_TOGGLE_BOUNDS.get() else { return };
    let Some(shell) = shell.upgrade() else { return };
    let menu = cx.new(|cx| {
        cx.observe(&shell, |_, _, cx| cx.notify()).detach();
        RunningMenu { shell, trigger }
    });
    ui::open_popover(menu, cx);
    RUNNING_MENU_OPEN.set(true);
}

/// The list of running instances under the pill's chevron (`FloatingMenu placement="bottom"`).
struct RunningMenu {
    shell: Entity<Shell>,
    trigger: Bounds<Pixels>,
}

impl Render for RunningMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let (expand, live) = ui::floating_state(cx.entity_id(), window, cx);
        let shell = self.shell.read(cx);
        let store = shell.store.read(cx);
        let processes: Vec<_> = store.processes.iter().filter(|p| store.instance(&p.instance_id).is_some()).collect();
        let primary = shell.selected_process.filter(|u| processes.iter().any(|p| p.uuid == *u))
            .or(processes.first().map(|p| p.uuid));
        let rows: Vec<_> = processes
            .iter()
            .enumerate()
            .map(|(i, process)| {
                let uuid = process.uuid;
                let is_primary = Some(uuid) == primary;
                let name = store.instance(&process.instance_id).map(|m| m.instance.name.clone()).unwrap_or_default();
                let logs_id = process.instance_id.clone();
                let handle = self.shell.clone();
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(12.))
                    .bg(t.surface_4)
                    .p(px(8.))
                    .text_size(px(14.))
                    .child(
                        div()
                            .id(("running-row", i))
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(8.))
                            .tooltip_on(ui::Side::Left, if is_primary { fl!("app-action-bar-primary-instance") } else { fl!("app-action-bar-make-primary-instance") })
                            .when(!is_primary, |el| {
                                el.cursor_pointer().on_click(move |_, _, cx| {
                                    handle.update(cx, |shell, cx| {
                                        shell.selected_process = Some(uuid);
                                        cx.notify();
                                    })
                                })
                            })
                            .child(icon_sized("online-indicator", px(16.), t.brand))
                            .child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_color(t.contrast)
                                    .child(div().truncate().child(name))
                                    .when(is_primary, |el| el.child(icon_sized("star", px(16.), t.orange))),
                            ),
                    )
                    .child(
                        pill_icon(SharedString::from(format!("running-stop-{i}")), "stop-circle", fl!("app-action-bar-stop-instance"), t.red)
                            .on_click(move |_, _, cx| stop_process(uuid, cx)),
                    )
                    .child(
                        pill_icon(SharedString::from(format!("running-logs-{i}")), "terminal-square", fl!("app-action-bar-view-logs"), t.secondary)
                            .on_click(move |_, _, cx| {
                                RUNNING_MENU_OPEN.set(false);
                                ui::close_menu(cx);
                                view_logs(logs_id.clone(), cx)
                            }),
                    )
            })
            .collect();
        let trigger = self.trigger;
        deferred(
            anchored()
                .position(point(trigger.center().x, trigger.bottom() + px(8.)))
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(px(8.))
                .child(
                    ui::anim::expand(div()
                        .id("running-menu")
                        .ml(px(-169.))
                        .p(px(8.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(t.surface_5)
                        .bg(t.surface_3)
                        .shadow(vec![gpui::BoxShadow::new(px(3.), px(3.), gpui::hsla(0., 0., 0., 0.3)).blur_radius(px(12.8))])
                        // While collapsing after being closed, the menu ignores the pointer.
                        .when(live, |el| {
                            el.occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_mouse_down_out(move |event, _, cx| {
                                    if !trigger.contains(&event.position) {
                                        RUNNING_MENU_OPEN.set(false);
                                        ui::close_menu(cx);
                                    }
                                })
                        })
                        .child(crate::ui::with_scrollbar(
                            div()
                                .id("running-menu-list")
                                .w(px(320.))
                                .max_h(px(384.))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .children(rows),
                            "running-menu-list-scrollbar",
                            None,
                            crate::ui::ScrollbarStyle::Native,
                            window,
                            cx,
                        )), expand, trigger.center(), false),
                ),
        )
        .with_priority(1)
    }
}

fn window_controls(window: &Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let t = cx.theme().clone();
    let maximized = window.is_maximized();
    let control = |id: &'static str, icon: &'static str, _label: String, close: bool| {
        let t = t.clone();
        div()
            .id(id)
            .group(id)
            .flex()
            .items_center()
            .justify_center()
            .size(px(36.))
            .rounded_full()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .hover({
                let t = t.clone();
                move |s| s.bg(if close { t.red } else { t.hover(t.surface_4) })
            })
            .child(
                icon_sized(icon, px(20.), t.base).group_hover(id, move |s| {
                    s.text_color(if close { t.accent_contrast } else { t.hover(t.base) })
                }),
            )
    };
    div()
        .flex()
        .items_center()
        .h(TITLE_BAR_HEIGHT)
        .gap(px(8.))
        .px(px(6.))
        .rounded_bl(px(16.))
        .bg(t.surface_3)
        .child(
            control("minimize", "minimize", fl!("labrys-shell-title-bar-minimize-window"), false)
                .on_click(|_, window, _| window.minimize_window()),
        )
        .child(
            control(
                "maximize",
                if maximized { "restore" } else { "maximize" },
                fl!("labrys-shell-title-bar-toggle-maximize-window"),
                false,
            )
            .on_click(|_, window, _| window.zoom_window()),
        )
        .child(control("close", "x", fl!("labrys-shell-title-bar-close-window"), true).on_click(|_, window, _| window.remove_window()))
}
