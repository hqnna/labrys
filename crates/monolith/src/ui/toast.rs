//! Toasts (`NotificationPanel.vue` + `AbstractWebNotificationManager`) and the
//! top-right popup cards (`PopupNotificationPanel.vue`) used for the "Downloads" popup.
//!
//! Anything can raise a toast with [`notify`] / [`notify_error`]; the shell draws the
//! stacks above the page and modals.

use std::collections::HashSet;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyView, App, ElementId, Window, AppContext as _, ClipboardItem, Entity, FontWeight, Global,
    Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, relative,
};

use super::{Avatar, AvatarSource, Button, ButtonSize, TooltipExt as _, icon_sized};
use crate::theme::{ActiveTheme as _, Theme, with_alpha};

const DEFAULT_AUTO_CLOSE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ToastKind {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

/// A toast, like the original's `WebNotification`.
#[derive(Clone)]
pub struct Toast {
    pub title: SharedString,
    pub text: Option<SharedString>,
    pub kind: ToastKind,
    /// A small secondary line under the text (`errorCode`).
    pub error_code: Option<SharedString>,
    /// `None` keeps the toast until it is dismissed (`autoCloseMs: null`).
    pub auto_close: Option<Duration>,
    /// Shows the "Copy to clipboard" button (on by default, like the original).
    pub copyable: bool,
    pub dismissible: bool,
}

impl Default for Toast {
    fn default() -> Self {
        Self {
            title: SharedString::default(),
            text: None,
            kind: ToastKind::Info,
            error_code: None,
            auto_close: Some(DEFAULT_AUTO_CLOSE),
            copyable: true,
            dismissible: true,
        }
    }
}

impl Toast {
    pub fn new(kind: ToastKind, title: impl Into<SharedString>) -> Self {
        Self { kind, title: title.into(), ..Self::default() }
    }

    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }
}

struct Entry {
    id: u64,
    toast: Toast,
    count: u32,
    /// Bumped whenever the auto-dismiss timer restarts or stops; a pending timer only fires if it still matches.
    timer: u64,
    /// Its `notifs` enter or leave transition; a dismissed toast stays until it has slid out.
    presence: super::anim::Presence,
}

/// `.notifs-enter-active, .notifs-leave-active, .notifs-move`: `all 0.25s ease-in-out`.
const TOAST_TRANSITION: Duration = Duration::from_millis(250);
/// `.notifs-enter-from` / `.notifs-leave-to`: `scale(0.8)`.
const TOAST_SCALE: f32 = 0.8;

/// The app-wide notification state.
#[derive(Default)]
pub struct Notifications {
    entries: Vec<Entry>,
    next_id: u64,
    copied: HashSet<u64>,
    /// Keys of "Downloads" popup items the user hid (`hiddenDownloadItemKeys`).
    hidden_downloads: HashSet<SharedString>,
    /// Other popup cards (`addPopupNotification` toasts such as invites), drawn by their own views.
    popups: Vec<(u64, AnyView)>,
}

struct NotificationsGlobal(Entity<Notifications>);

impl Global for NotificationsGlobal {}

pub(super) fn init(cx: &mut App) {
    let entity = cx.new(|_| Notifications::default());
    cx.set_global(NotificationsGlobal(entity));
}

pub fn notifications(cx: &App) -> Entity<Notifications> {
    cx.global::<NotificationsGlobal>().0.clone()
}

/// Shows a toast. A toast with the same title, text, and kind as one already shown
/// bumps that one's count and restarts its timer instead.
pub fn notify(cx: &mut App, toast: Toast) {
    notifications(cx).update(cx, |state, cx| {
        let id = if let Some(entry) = state
            .entries
            .iter_mut()
            .find(|e| {
                e.presence.is_shown() && e.toast.title == toast.title && e.toast.text == toast.text && e.toast.kind == toast.kind
            })
        {
            entry.count += 1;
            entry.id
        } else {
            state.next_id += 1;
            let id = state.next_id;
            state.entries.push(Entry { id, toast, count: 1, timer: 0, presence: super::anim::Presence::enter() });
            id
        };
        state.start_timer(id, cx);
        cx.notify();
    });
}

/// `handleError`: logs the error and shows it as an "An error occurred" toast.
pub fn notify_error(cx: &mut App, error: &anyhow::Error) {
    tracing::error!("{error:#}");
    notify(cx, Toast::new(ToastKind::Error, fl!("notification-error-title")).text(format!("{error:#}")));
}

/// A backend `warning` event, shown as a "Warning" toast.
pub fn notify_warning(cx: &mut App, message: impl Into<SharedString>) {
    notify(cx, Toast::new(ToastKind::Warning, fl!("app-notification-warning")).text(message));
}

impl Notifications {
    fn start_timer(&mut self, id: u64, cx: &mut gpui::Context<Self>) {
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else { return };
        entry.timer += 1;
        let Some(delay) = entry.toast.auto_close else { return };
        let generation = entry.timer;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |state, cx| {
                if state.entries.iter().any(|e| e.id == id && e.timer == generation) {
                    state.remove(id, cx);
                }
            });
        })
        .detach();
    }

    fn stop_timer(&mut self, id: u64) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.timer += 1;
        }
    }

    fn remove(&mut self, id: u64, cx: &mut gpui::Context<Self>) {
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id && e.presence.is_shown()) else { return };
        entry.timer += 1;
        entry.presence.set(false, TOAST_TRANSITION, Duration::ZERO);
        let remaining = entry.presence.remaining(TOAST_TRANSITION, Duration::ZERO);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(remaining).await;
            let _ = this.update(cx, |state, cx| {
                state.entries.retain(|e| e.id != id);
                state.copied.remove(&id);
                cx.notify();
            });
        })
        .detach();
    }

    fn copy(&mut self, id: u64, cx: &mut gpui::Context<Self>) {
        let Some(entry) = self.entries.iter().find(|e| e.id == id) else { return };
        let toast = &entry.toast;
        let text = [Some(&toast.title), toast.text.as_ref(), toast.error_code.as_ref()]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .map(|s| s.as_ref())
            .collect::<Vec<&str>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied.insert(id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |state, cx| {
                state.copied.remove(&id);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn is_download_hidden(&self, key: &str) -> bool {
        self.hidden_downloads.contains(key)
    }

    /// Hides the "Downloads" popup items with `keys`, or shows them all again if any are hidden
    /// (`toggleDownloadNotifications`).
    pub fn toggle_downloads(&mut self, keys: &[SharedString], cx: &mut gpui::Context<Self>) {
        if keys.iter().any(|k| self.hidden_downloads.contains(k)) {
            self.hidden_downloads.clear();
        } else {
            self.hidden_downloads.extend(keys.iter().cloned());
        }
        cx.notify();
    }

    pub fn hide_download(&mut self, key: SharedString, cx: &mut gpui::Context<Self>) {
        self.hidden_downloads.insert(key);
        cx.notify();
    }
}

/// Adds a card to the top-right popup stack and returns its ID for [`remove_popup`].
pub fn add_popup(cx: &mut App, view: impl Into<AnyView>) -> u64 {
    let view = view.into();
    notifications(cx).update(cx, |state, cx| {
        state.next_id += 1;
        let id = state.next_id;
        state.popups.push((id, view));
        cx.notify();
        id
    })
}

pub fn remove_popup(cx: &mut App, id: u64) {
    notifications(cx).update(cx, |state, cx| {
        state.popups.retain(|(popup, _)| *popup != id);
        cx.notify();
    });
}

fn kind_color(kind: ToastKind, t: &Theme) -> Hsla {
    match kind {
        ToastKind::Info => t.blue,
        ToastKind::Success => t.green,
        ToastKind::Warning => t.orange,
        ToastKind::Error => t.red,
    }
}

fn kind_icon(kind: ToastKind) -> &'static str {
    match kind {
        ToastKind::Info => "info",
        ToastKind::Success => "check-circle",
        ToastKind::Warning => "issues",
        ToastKind::Error => "x-circle",
    }
}

/// The bottom-right toast stack: 460px wide, 24px from the bottom and from the right
/// edge, or from the sidebar when it's visible and no modal is open.
pub fn toast_layer(sidebar_width: Option<Pixels>, window: &Window, cx: &mut App) -> impl IntoElement {
    let t = cx.theme().clone();
    let state = notifications(cx);
    let modal_open = !super::overlay(cx).read(cx).modals.is_empty();
    let right = match sidebar_width {
        Some(width) if !modal_open => width + px(24.),
        _ => px(24.),
    };
    let entries = state.read(cx);
    let toasts: Vec<_> = entries
        .entries
        .iter()
        .map(|entry| {
            let copied = entries.copied.contains(&entry.id);
            entry.presence.tick(TOAST_TRANSITION, Duration::ZERO, window);
            toast_card(entry, copied, &state, &t)
        })
        .collect();

    div()
        .absolute()
        .bottom(px(24.))
        .right(right)
        .w(px(460.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .children(toasts)
}

fn toast_card(entry: &Entry, copied: bool, state: &Entity<Notifications>, t: &Theme) -> impl IntoElement {
    let id = entry.id;
    let toast = &entry.toast;
    let color = kind_color(toast.kind, t);
    let hover_state = state.clone();
    let copy_state = state.clone();
    let dismiss_state = state.clone();

    let right = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .when(entry.count > 1, |el| {
            el.child(
                div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.contrast)
                    .child(format!("x{}", entry.count)),
            )
        })
        .when(toast.copyable, |el| {
            el.child(
                Button::icon_button(("toast-copy", id as usize), if copied { "check" } else { "copy" }, fl!("monolith-ui-toast-copy-to-clipboard"))
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| copy_state.update(cx, |s, cx| s.copy(id, cx))),
            )
        })
        .when(toast.dismissible, |el| {
            el.child(
                Button::icon_button(("toast-dismiss", id as usize), "x", fl!("app-action-bar-install-dismiss"))
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| dismiss_state.update(cx, |s, cx| s.remove(id, cx))),
            )
        });

    let body = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .py(px(8.))
        .pl(px(4.))
        .pr(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon_sized(kind_icon(toast.kind), px(24.), color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.contrast)
                        .line_height(px(24.))
                        .child(toast.title.clone()),
                )
                .child(right),
        )
        .when_some(toast.text.clone(), |el, text| {
            el.child(
                div().flex().gap(px(8.)).child(div().w(px(24.)).flex_none()).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(t.base)
                        .child(text),
                ),
            )
        })
        .when_some(toast.error_code.clone(), |el, code| {
            el.child(
                div().flex().gap(px(8.)).child(div().w(px(24.)).flex_none()).child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.secondary)
                        .child(code),
                ),
            )
        });

    let presence = entry.presence;
    let amount = presence.eased(TOAST_TRANSITION, Duration::ZERO, super::anim::ease_in_out);
    // The stripe follows the toast's left corners (inner radius 7px). GPUI clips to a rectangle
    // and clamps a radius to half the element's width, so a 16px-wide layer with a hard-stop
    // gradient paints the 8px stripe. It belongs to the chrome so it stays on the scaled edge.
    let chrome = div().rounded(px(8.)).bg(t.surface_3).border_1().border_color(t.surface_5).child(
        div().absolute().top_0().bottom_0().left_0().w(px(16.)).rounded_l(px(7.)).bg(gpui::linear_gradient(
            90.,
            gpui::linear_color_stop(color, 0.5),
            gpui::linear_color_stop(color.opacity(0.), 0.5),
        )),
    );
    let content = div()
        .id(("toast", id as usize))
        .w_full()
        .flex()
        .gap(px(8.))
        .overflow_hidden()
        .rounded(px(8.))
        .border_1()
        .border_color(gpui::transparent_black())
        .on_hover(move |hovered, _, cx| {
            hover_state.update(cx, |s, cx| if *hovered { s.stop_timer(id) } else { s.start_timer(id, cx) })
        })
        .child(div().w(px(8.)).flex_none())
        .child(body);
    // Enter from `translateY(100%) scale(.8)`, leave to `translateX(100%) scale(.8)`, both fading.
    let card = super::anim::scaled_box(chrome, content, super::anim::lerp(TOAST_SCALE, 1., amount)).w_full();
    let shift = if presence.is_shown() { (0., 1. - amount) } else { (1. - amount, 0.) };
    super::anim::glide(("toast-glide", id as usize), card.opacity(amount), TOAST_TRANSITION, super::anim::ease_in_out, shift)
}

/// One card of the "Downloads" popup (`NotificationToast` with `type="instance-download"`).
pub struct ProgressItem {
    pub key: SharedString,
    pub title: SharedString,
    pub text: SharedString,
    pub icon: AvatarSource,
    pub progress: f32,
    /// No total yet: the bar shows the sliding "waiting" animation.
    pub waiting: bool,
}

/// The top-right popup stack (`PopupNotificationPanel`): 440px wide, 24px under the title
/// bar and 24px from the sidebar. It fades out while a modal is open.
pub fn popup_layer(items: Vec<ProgressItem>, sidebar_width: Option<Pixels>, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let t = cx.theme().clone();
    let state = notifications(cx);
    let modal_open = !super::overlay(cx).read(cx).modals.is_empty();
    let hidden = state.read(cx);
    let visible: Vec<_> = items.into_iter().filter(|item| !hidden.is_download_hidden(&item.key)).collect();
    let popups: Vec<AnyView> = hidden.popups.iter().map(|(_, view)| view.clone()).collect();
    let right = sidebar_width.unwrap_or(px(0.)) + px(24.);
    // `.has-modal`: opacity 0 and `translateY(-0.5rem)` over 0.2s ease-in-out, no pointer events.
    let fade = Duration::from_millis(200);
    let shown = super::anim::track("popup-notifications", !modal_open, fade, window, cx);
    shown.tick(fade, Duration::ZERO, window);
    let v = shown.eased(fade, Duration::ZERO, super::anim::ease_in_out);
    // `.popup-notifs-enter-from`: `opacity 0` and `translateX(100%)` (its 440px width), 0.3s
    // ease-in-out; `scale(.8)` is left out (GPUI can't scale elements).
    let enter = |key: SharedString, card: gpui::AnyElement| {
        div().child(card).with_animation(
            ElementId::Name(format!("popup-enter-{key}").into()),
            Animation::new(Duration::from_millis(300)).with_easing(super::anim::ease_in_out),
            |el, d| el.opacity(d).relative().left(px(440. * (1. - d))),
        )
    };

    div()
        .absolute()
        .top(crate::shell::TITLE_BAR_HEIGHT + px(24.) - px(8. * (1. - v)))
        .right(right)
        .w(px(440.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .opacity(v)
        .when(modal_open && v <= 0., |el| el.invisible())
        .children(visible.into_iter().map(|item| {
            let key = item.key.clone();
            enter(key, progress_card(item, &state, &t).into_any_element())
        }))
        .children(popups.into_iter().map(|view| enter(view.entity_id().to_string().into(), view.into_any_element())))
}

fn progress_card(item: ProgressItem, state: &Entity<Notifications>, t: &Theme) -> impl IntoElement {
    let key = item.key.clone();
    let state = state.clone();
    let label = if item.waiting { None } else { Some(format!("{}%", (item.progress * 100.).round() as i32)) };
    let element_id = SharedString::from(format!("download-popup-{}", item.key));

    // The bar follows the card's bottom corners (inner radius 19px): GPUI clips to a rectangle and
    // clamps a radius to half the element's height, so the track and fill are corner-tall rounded
    // layers clipped to the 4px strip, and the fill ends with a hard-stop gradient.
    let layer = || div().absolute().left_0().right_0().bottom_0().h(px(38.)).rounded_b(px(19.));
    let progress = item.progress.clamp(0., 1.);
    let bar = div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(4.))
        .overflow_hidden()
        .child(layer().bg(with_alpha(t.surface_2, 0.5)))
        .child(if item.waiting {
            div()
                .absolute()
                .top_0()
                .h_full()
                .w(relative(0.2))
                .bg(t.brand)
                .with_animation(
                    SharedString::from(format!("{element_id}-waiting")),
                    Animation::new(Duration::from_secs(1)).repeat(),
                    |el, delta| el.left(relative(-0.2 + 1.2 * delta)),
                )
                .into_any_element()
        } else {
            layer()
                .bg(gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(t.brand, progress),
                    gpui::linear_color_stop(t.brand.opacity(0.), progress),
                ))
                .into_any_element()
        });

    div()
        .id(element_id)
        .relative()
        .w_full()
        .overflow_hidden()
        .rounded(px(20.))
        .border_1()
        .border_color(t.surface_5)
        .bg(t.surface_3)
        .p(px(16.))
        .shadow(vec![
            gpui::BoxShadow::new(px(0.), px(4.), gpui::hsla(0., 0., 0., 0.1)).blur_radius(px(8.)),
            gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.2)).blur_radius(px(3.)),
        ])
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .child(Avatar::new(item.icon, px(44.)).radius(px(12.)).raised().tint_by(item.title.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(18.))
                                        .line_height(px(24.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.contrast)
                                        .child(item.title.clone()),
                                )
                                .child(
                                    // The original shrinks this IconButton to a bare 20px icon.
                                    div()
                                        .id(SharedString::from(format!("download-popup-dismiss-{}", item.key)))
                                        .group("download-popup-dismiss")
                                        .flex_none()
                                        .mt(px(2.))
                                        .cursor_pointer()
                                        .tooltip_text(fl!("notifications-dismiss"))
                                        .on_click(move |_, _, cx| {
                                            let key = key.clone();
                                            state.update(cx, |s, cx| s.hide_download(key, cx))
                                        })
                                        .child(icon_sized("x", px(20.), t.base).group_hover(
                                            "download-popup-dismiss",
                                            {
                                                let c = t.contrast;
                                                move |s| s.text_color(c)
                                            },
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .line_height(px(20.))
                                        .text_color(with_alpha(t.contrast, 0.85))
                                        .child(item.text),
                                )
                                .when_some(label, |el, label| {
                                    el.child(
                                        div()
                                            .flex_none()
                                            .text_size(px(12.))
                                            .text_color(t.secondary)
                                            .child(label),
                                    )
                                }),
                        ),
                ),
        )
        .child(bar)
}
