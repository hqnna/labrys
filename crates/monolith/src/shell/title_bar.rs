//! Port of `app/shell/title-bar`: wordmark, history, breadcrumbs, action bar, window controls.

use gpui::{
    App, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::{Shell, TITLE_BAR_HEIGHT, navigate};
use crate::router::{InstanceTab, Route};
use crate::theme::ActiveTheme as _;
use crate::ui::{Avatar, Button, ButtonKind, ButtonSize, Tooltip, icon_sized};

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let t = cx.theme().clone();
    let can_back = shell.router.can_back();
    let can_forward = shell.router.can_forward();
    let crumbs = shell.page.breadcrumbs(cx);
    let crumb_count = crumbs.len();

    let history_button = |id: &'static str, icon: &'static str, label: &'static str, enabled: bool| {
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
            .tooltip(Tooltip::text(label))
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
                .child(history_button("back", "chevron-left", "Go back", can_back).on_click(
                    cx.listener(|shell, _, _, cx| shell.back(cx)),
                ))
                .child(
                    history_button("forward", "chevron-right", "Go forward", can_forward)
                        .on_click(cx.listener(|shell, _, _, cx| shell.forward(cx))),
                ),
        )
        .child(breadcrumbs);

    let right = div()
        .flex()
        .flex_none()
        .items_center()
        .child(div().flex().mr(px(12.)).child(running_pill(shell, cx)))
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

/// The Monolith wordmark, standing in for Modrinth's `TextLogo`.
fn wordmark(cx: &App) -> impl IntoElement {
    let t = cx.theme();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .h(px(28.))
        .child(icon_sized("monolith-mark", px(28.), t.brand))
        .child(
            div()
                .text_size(px(25.))
                .line_height(px(28.))
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_color(t.contrast)
                .child("monolith"),
        )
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
    match store.processes.first() {
        None => pill
            .child(div().size(px(8.)).rounded_full().bg(t.secondary))
            .child(div().text_color(t.secondary).child("No instances running")),
        Some(process) => {
            let name = store
                .instance(&process.instance_id)
                .map(|i| i.instance.name.clone())
                .unwrap_or_else(|| process.instance_name.clone());
            let id = process.instance_id.clone();
            let logs_id = id.clone();
            let uuid = process.uuid;
            pill.child(icon_sized("online-indicator", px(18.), t.green))
                .child(
                    div()
                        .id("running-name")
                        .text_color(t.contrast)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .tooltip(Tooltip::text("View instance"))
                        .on_click(move |_, _, cx| {
                            navigate(Route::Instance { id: id.clone(), tab: InstanceTab::Content }, cx)
                        })
                        .child(name),
                )
                .child(
                    Button::icon_button("stop-running", "stop-circle", "Stop instance")
                        .kind(ButtonKind::Quiet(Some(crate::ui::ButtonColor::Red)))
                        .size(ButtonSize::Xs)
                        .on_click(move |_, _, _| {
                            let _ = crate::backend::run(async move { theseus::process::kill(uuid).await });
                        }),
                )
                .child(
                    Button::icon_button("view-logs", "terminal-square", "View logs")
                        .kind(ButtonKind::Quiet(None))
                        .size(ButtonSize::Xs)
                        .on_click(move |_, _, cx| {
                            navigate(Route::Instance { id: logs_id.clone(), tab: InstanceTab::Logs }, cx)
                        }),
                )
        }
    }
}

fn window_controls(window: &Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let t = cx.theme().clone();
    let maximized = window.is_maximized();
    let control = |id: &'static str, icon: &'static str, label: &'static str, close: bool| {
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
            .tooltip(Tooltip::text(label))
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
            control("minimize", "minimize", "Minimize window", false)
                .on_click(|_, window, _| window.minimize_window()),
        )
        .child(
            control(
                "maximize",
                if maximized { "restore" } else { "maximize" },
                "Toggle maximize window",
                false,
            )
            .on_click(|_, window, _| window.zoom_window()),
        )
        .child(control("close", "x", "Close window", true).on_click(|_, window, _| window.remove_window()))
}
