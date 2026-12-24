//! Modals (`NewModal.vue`) and the overlay layer that also hosts popover menus.
//!
//! Closing a modal, menu or popover keeps it in the layer until its leave transition ends, so
//! callers just open and close; the layer owns the animations.

use std::collections::HashMap;
use std::time::Duration;

use gpui::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, EntityId, FontWeight, Global,
    Hsla, InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels, Point, Render, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, actions, div, linear_color_stop,
    linear_gradient, point, prelude::FluentBuilder as _, px,
};

use super::anim::{self, Presence};
use super::{Button, Menu};
use crate::theme::ActiveTheme as _;

actions!(modal, [Dismiss]);

/// `NewModal`: shown 50ms after mounting, then every transition runs for 0.2s.
const MODAL_SHOW_DELAY: Duration = Duration::from_millis(50);
const MODAL_FADE: Duration = Duration::from_millis(200);
const MODAL_SCALE: f32 = 0.97;

pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", Dismiss, None)]);
    // A global listener, so Escape also works when nothing has focus (the dispatch path is
    // then just the window root, which doesn't contain the overlay's elements).
    cx.on_action(|_: &Dismiss, cx: &mut App| dismiss(cx));
    let layer = cx.new(|_| OverlayLayer::default());
    cx.set_global(Overlay(layer));
}

struct ModalAnim {
    presence: Presence,
    /// `--modal-mouse-*-offset`: where the container starts, nudged toward the pointer.
    offset: Option<Point<Pixels>>,
    /// How many frames have drawn it.
    frames: u8,
}

/// Everything drawn above the page: stacked modals and at most one open menu or popover.
#[derive(Default)]
pub struct OverlayLayer {
    pub modals: Vec<AnyView>,
    pub menu: Option<Entity<Menu>>,
    /// A custom floating panel (`FloatingMenu` content), which positions itself.
    pub popover: Option<AnyView>,
    /// Modals that Escape and backdrop clicks don't close (`closable: false`).
    locked: Vec<EntityId>,
    /// Backdrop gradients other than the standard one (`fade="warning"` / `"danger"`).
    backdrops: Vec<(EntityId, (Hsla, Hsla))>,
    modal_anims: HashMap<EntityId, ModalAnim>,
    /// Closed modals still fading out.
    leaving_modals: Vec<AnyView>,
    /// Open and closing menus and popovers' `floating-expand` transitions.
    floating: HashMap<EntityId, Presence>,
    /// Closed menus and popovers still collapsing.
    leaving_floating: Vec<AnyView>,
}

pub struct Overlay(pub Entity<OverlayLayer>);

impl Global for Overlay {}

pub fn overlay(cx: &App) -> Entity<OverlayLayer> {
    cx.global::<Overlay>().0.clone()
}

pub fn open_modal(view: impl Into<AnyView>, cx: &mut App) {
    let view = view.into();
    super::dismiss_tooltip(cx);
    overlay(cx).update(cx, |layer, cx| {
        layer.close_floating(cx);
        layer.modal_anims.insert(view.entity_id(), ModalAnim { presence: Presence::enter(), offset: None, frames: 0 });
        layer.modals.push(view);
        cx.notify();
    });
}

/// `fade="danger"`: the red backdrop gradient.
pub const DANGER_BACKDROP: (u32, u32) = (0x2b121a85, 0x310a0ff2);

/// Opens a modal over a custom backdrop gradient, given as top and bottom RGBA colors.
pub fn open_modal_with_backdrop(view: impl Into<AnyView>, backdrop: (u32, u32), cx: &mut App) {
    let view = view.into();
    let id = view.entity_id();
    open_modal(view, cx);
    let colors = (gpui::rgba(backdrop.0).into(), gpui::rgba(backdrop.1).into());
    overlay(cx).update(cx, |layer, _| layer.backdrops.push((id, colors)));
}

/// Opens a modal that only its own buttons can close.
pub fn open_locked_modal(view: impl Into<AnyView>, cx: &mut App) {
    let view = view.into();
    let id = view.entity_id();
    open_modal(view, cx);
    overlay(cx).update(cx, |layer, _| layer.locked.push(id));
}

pub fn close_modal(cx: &mut App) {
    overlay(cx).update(cx, |layer, cx| {
        layer.pop_modal(cx);
        cx.notify();
    });
}

/// Closes the open menu or popover, if any.
pub fn close_menu(cx: &mut App) {
    overlay(cx).update(cx, |layer, cx| {
        if layer.close_floating(cx) {
            cx.notify();
        }
    });
}

/// Shows `view` as the floating panel, replacing any open menu.
pub fn open_popover(view: impl Into<AnyView>, cx: &mut App) {
    let view = view.into();
    super::dismiss_tooltip(cx);
    overlay(cx).update(cx, |layer, cx| {
        layer.close_floating(cx);
        layer.floating.insert(view.entity_id(), Presence::enter());
        layer.popover = Some(view);
        cx.notify();
    });
}

/// Escape: closes the open menu or popover, otherwise the top modal unless it's locked.
pub fn dismiss(cx: &mut App) {
    overlay(cx).update(cx, |layer, cx| layer.dismiss_top(cx));
}

/// The `floating-expand` progress (eased, 0 to 1) of the menu or popover view `id`, and whether
/// it is still open rather than collapsing. Requests frames while it animates.
pub fn floating_state(id: EntityId, window: &Window, cx: &App) -> (f32, bool) {
    match overlay(cx).read(cx).floating.get(&id) {
        Some(presence) => (anim::floating_expand_progress(presence, window), presence.is_shown()),
        None => (1., true),
    }
}

impl OverlayLayer {
    pub(super) fn show_menu(&mut self, menu: Entity<Menu>, cx: &mut Context<Self>) {
        super::dismiss_tooltip(cx);
        self.close_floating(cx);
        self.floating.insert(menu.entity_id(), Presence::enter());
        self.menu = Some(menu);
        cx.notify();
    }

    /// Starts the leave transition of the open menu and popover. Returns whether one was open.
    fn close_floating(&mut self, cx: &mut Context<Self>) -> bool {
        let views: Vec<AnyView> =
            self.menu.take().map(AnyView::from).into_iter().chain(self.popover.take()).collect();
        let closed = !views.is_empty();
        for view in views {
            let id = view.entity_id();
            let presence = self.floating.entry(id).or_insert_with(Presence::shown);
            presence.set(false, anim::EXPAND, Duration::ZERO);
            let remaining = presence.remaining(anim::EXPAND, Duration::ZERO);
            self.leaving_floating.push(view);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(remaining).await;
                let _ = this.update(cx, |layer, cx| {
                    layer.leaving_floating.retain(|v| v.entity_id() != id);
                    layer.floating.remove(&id);
                    cx.notify();
                });
            })
            .detach();
        }
        closed
    }

    /// Removes the top modal, keeping it drawn while it fades out.
    fn pop_modal(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.modals.pop() else { return };
        let id = view.entity_id();
        self.locked.retain(|locked| *locked != id);
        let anim = self.modal_anims.entry(id).or_insert_with(|| ModalAnim { presence: Presence::shown(), offset: None, frames: 2 });
        anim.presence.set(false, MODAL_FADE, MODAL_SHOW_DELAY);
        let remaining = anim.presence.remaining(MODAL_FADE, Duration::ZERO);
        self.leaving_modals.push(view);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(remaining).await;
            let _ = this.update(cx, |layer, cx| {
                layer.leaving_modals.retain(|v| v.entity_id() != id);
                layer.backdrops.retain(|(backdrop, _)| *backdrop != id);
                layer.modal_anims.remove(&id);
                cx.notify();
            });
        })
        .detach();
    }

    fn dismiss_top(&mut self, cx: &mut Context<Self>) {
        if self.close_floating(cx) {
            cx.notify();
            return;
        }
        if self.modals.last().is_some_and(|view| !self.locked.contains(&view.entity_id())) {
            self.pop_modal(cx);
            cx.notify();
        }
    }

    pub fn popover_open(&self) -> bool {
        self.popover.is_some()
    }

    /// One modal's backdrop, container and body, at its point in the open or close transition.
    fn modal_layer(&mut self, view: &AnyView, top: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (top_color, bottom_color) = self
            .backdrops
            .iter()
            .find(|(id, _)| *id == view.entity_id())
            .map_or_else(|| cx.theme().modal_backdrop(), |(_, colors)| *colors);
        let viewport = window.viewport_size();
        let mouse = window.mouse_position();
        let anim = self
            .modal_anims
            .entry(view.entity_id())
            .or_insert_with(|| ModalAnim { presence: Presence::shown(), offset: None, frames: 2 });
        // The clock starts once the first frame with the modal is on screen: building and laying
        // out a heavy modal can take longer than the whole transition.
        let first_frame = anim.frames == 0;
        match anim.frames {
            0 => window.request_animation_frame(),
            1 if anim.presence.is_shown() => anim.presence = Presence::enter(),
            _ => {}
        }
        anim.frames = anim.frames.saturating_add(1);
        let offset = *anim.offset.get_or_insert_with(|| {
            point((mouse.x - viewport.width / 2.) / 16., (mouse.y - viewport.height / 2.) / 16.)
        });
        let presence = anim.presence;
        let shown = presence.is_shown();
        let delay = if shown { MODAL_SHOW_DELAY } else { Duration::ZERO };
        presence.tick(MODAL_FADE, delay, window);
        // `.modal-overlay`: `all 0.2s ease-out`. `.modal-body`: opacity `0.2s ease-in-out`.
        let backdrop = if first_frame { 0. } else { presence.eased(MODAL_FADE, delay, anim::ease_out) };
        let body_opacity = if first_frame { 0. } else { presence.eased(MODAL_FADE, delay, anim::ease_in_out) };
        // `.modal-container` only transitions while shown; on hide the offset resets at once.
        let shift = if shown { 1. - backdrop } else { 0. };
        let locked = self.locked.contains(&view.entity_id());
        let leaving = !shown;
        div()
            .id(("modal-layer", view.entity_id().as_u64() as usize))
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(backdrop)
                    .bg(linear_gradient(180., linear_color_stop(top_color, 0.), linear_color_stop(bottom_color, 1.))),
            )
            .when(!leaving, |el| el.occlude())
            .when(top && !locked, |el| el.on_click(|_, _, cx| close_modal(cx)))
            .child(
                div()
                    .id("modal-body")
                    .relative()
                    .left(offset.x * shift)
                    .top(offset.y * shift)
                    .opacity(body_opacity)
                    .when(top, |el| el.on_click(|_, _, cx| cx.stop_propagation()))
                    // `.modal-body`'s `scale: 0.97`, on the same 0.2s ease-in-out as its opacity.
                    .child(anim::scale_scope(anim::lerp(MODAL_SCALE, 1., body_opacity), view.clone()))
                    // `pointer-events: none` on a hidden modal's buttons, but its body still
                    // blocks the page under it until it unmounts.
                    .when(leaving, |el| el.child(div().id("modal-leaving").absolute().inset_0().occlude())),
            )
            .into_any_element()
    }
}

impl Render for OverlayLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.modals.len();
        let modals: Vec<AnyView> = self.modals.iter().chain(&self.leaving_modals).cloned().collect();
        let layers: Vec<AnyElement> = modals
            .iter()
            .enumerate()
            .map(|(i, view)| self.modal_layer(view, i + 1 == count, window, cx))
            .collect();
        div()
            .absolute()
            .inset_0()
            .children(layers)
            .children(self.leaving_floating.iter().cloned())
            .when_some(self.menu.clone(), |el, menu| el.child(menu))
            .when_some(self.popover.clone(), |el, popover| el.child(popover))
            .child(super::tooltip::layer(cx))
    }
}

/// The modal chrome: raised panel, 24px semibold title, round close button.
#[derive(IntoElement)]
pub struct ModalFrame {
    title: SharedString,
    width: Option<Pixels>,
    height: Option<Pixels>,
    radius: Pixels,
    stage: bool,
    flush: bool,
    content: Vec<AnyElement>,
    actions: Option<AnyElement>,
    flush_scroll: bool,
    closable: bool,
    title_element: Option<AnyElement>,
    actions_divider: bool,
}

impl ModalFrame {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            width: None,
            height: None,
            radius: px(16.),
            stage: false,
            flush: false,
            flush_scroll: false,
            closable: true,
            content: Vec::new(),
            actions: None,
            title_element: None,
            actions_divider: false,
        }
    }

    /// `actions-divider`: a border above the actions footer.
    pub fn actions_divider(mut self) -> Self {
        self.actions_divider = true;
        self
    }

    /// Replaces the text title with a custom element (`<template #title>`).
    pub fn title_element(mut self, element: impl IntoElement) -> Self {
        self.title_element = Some(element.into_any_element());
        self
    }

    /// A fixed height, capped to the viewport like the width.
    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }

    /// `MultiStageModal` chrome: a 20px bold title and the stage button row spacing.
    pub fn multi_stage(mut self) -> Self {
        self.stage = true;
        self
    }

    /// Content fills the body with no padding or scrolling, for layouts like `TabbedModal`.
    pub fn flush(mut self) -> Self {
        self.flush = true;
        self
    }

    /// Content scrolls in the body like usual, but without the 24px padding.
    pub fn flush_scroll(mut self) -> Self {
        self.flush_scroll = true;
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }

    /// Hides the close button (`closable: false`).
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

}

impl ParentElement for ModalFrame {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.content.extend(elements);
    }
}

impl RenderOnce for ModalFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let max_h = window.viewport_size().height - px(96.);
        let stage = self.stage;
        let has_actions = self.actions.is_some();
        let flush_scroll = self.flush_scroll;
        let has_title_element = self.title_element.is_some();
        let divider_color = t.surface_5;
        let chrome = div()
            .bg(t.surface_3)
            .rounded(self.radius)
            .border_1()
            .border_color(t.surface_5)
            .shadow(vec![
                gpui::BoxShadow::new(px(4.), px(4.), gpui::hsla(0., 0., 0., 0.08))
                    .blur_radius(px(26.))
                    .spread_radius(px(10.)),
            ]);
        let content = div()
            .flex()
            .flex_col()
            .when_some(self.width, |el, w| el.w(w))
            .when_some(self.height, |el, h| el.h(h.min(max_h)))
            .max_w(window.viewport_size().width - px(96.))
            .max_h(max_h)
            .rounded(self.radius)
            .border_1()
            .border_color(gpui::transparent_black())
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .p(px(24.))
                    .border_b_1()
                    .border_color(t.surface_5)
                    .when_some(self.title_element, |el, title| el.child(title))
                    .when(!has_title_element, |el| el.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(!stage, |el| {
                                el.text_size(px(24.)).line_height(px(32.)).font_weight(FontWeight::SEMIBOLD)
                            })
                            .when(stage, |el| {
                                el.text_size(px(20.)).line_height(px(28.)).font_weight(FontWeight::BOLD)
                            })
                            .text_color(t.contrast)
                            .child(self.title),
                    ))
                    .when(self.closable, |el| {
                        el.child(Button::icon_button("modal-close", "x", fl!("button-close")).on_click(|_, _, cx| close_modal(cx)))
                    }),
            )
            .map(|el| {
                if self.flush {
                    el.child(div().flex().flex_1().min_h_0().overflow_hidden().children(self.content))
                } else {
                    el.child(
                        crate::ui::with_scrollbar(div()
                            .id("modal-content")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .when(!self.flush_scroll, |el| el.p(px(24.)))
                            .when(has_actions && (stage || !self.flush_scroll), |el| el.pb(px(4.)))
                            .children(self.content), "modal-content-scrollbar", None, crate::ui::ScrollbarStyle::Native, window, cx),
                    )
                }
            })
            .when_some(self.actions, |el, actions| {
                let divider = self.actions_divider;
                el.child(
                    div()
                        .p(px(16.))
                        .map(|el| {
                            if divider {
                                el.border_t_1().border_color(divider_color)
                            } else if stage {
                                el.pt(px(28.))
                            } else if flush_scroll {
                                el.pt(px(0.))
                            } else {
                                el.pt(px(12.))
                            }
                        })
                        .child(actions),
                )
            });
        anim::scaled_box(chrome, content, anim::scope_scale())
    }
}
