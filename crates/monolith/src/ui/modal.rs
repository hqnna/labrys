//! Modals (`NewModal.vue`) and the overlay layer that also hosts popover menus.

use gpui::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, EntityId, FontWeight, Global,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels, Render, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, actions, div, linear_color_stop,
    linear_gradient, prelude::FluentBuilder as _, px,
};

use super::{Button, Menu};
use crate::theme::ActiveTheme as _;

actions!(modal, [Dismiss]);

pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", Dismiss, None)]);
    // A global listener, so Escape also works when nothing has focus (the dispatch path is
    // then just the window root, which doesn't contain the overlay's elements).
    cx.on_action(|_: &Dismiss, cx: &mut App| dismiss(cx));
    let layer = cx.new(|_| OverlayLayer::default());
    cx.set_global(Overlay(layer));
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
}

pub struct Overlay(pub Entity<OverlayLayer>);

impl Global for Overlay {}

pub fn overlay(cx: &App) -> Entity<OverlayLayer> {
    cx.global::<Overlay>().0.clone()
}

pub fn open_modal(view: impl Into<AnyView>, cx: &mut App) {
    let view = view.into();
    overlay(cx).update(cx, |layer, cx| {
        layer.menu = None;
        layer.popover = None;
        layer.modals.push(view);
        cx.notify();
    });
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
        if let Some(view) = layer.modals.pop() {
            layer.locked.retain(|id| *id != view.entity_id());
        }
        cx.notify();
    });
}

/// Closes the open menu or popover, if any.
pub fn close_menu(cx: &mut App) {
    overlay(cx).update(cx, |layer, cx| {
        if layer.menu.take().is_some() | layer.popover.take().is_some() {
            cx.notify();
        }
    });
}

/// Shows `view` as the floating panel, replacing any open menu.
pub fn open_popover(view: impl Into<AnyView>, cx: &mut App) {
    let view = view.into();
    overlay(cx).update(cx, |layer, cx| {
        layer.menu = None;
        layer.popover = Some(view);
        cx.notify();
    });
}

/// Escape: closes the open menu or popover, otherwise the top modal unless it's locked.
pub fn dismiss(cx: &mut App) {
    overlay(cx).update(cx, |layer, cx| layer.dismiss_top(cx));
}

impl OverlayLayer {
    fn dismiss_top(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() | self.popover.take().is_some() {
            cx.notify();
            return;
        }
        if self.modals.last().is_some_and(|view| !self.locked.contains(&view.entity_id())) {
            self.modals.pop();
            cx.notify();
        }
    }

    pub fn popover_open(&self) -> bool {
        self.popover.is_some()
    }
}

impl Render for OverlayLayer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (top, bottom) = cx.theme().modal_backdrop();
        let count = self.modals.len();
        let top_locked = self.modals.last().is_some_and(|view| self.locked.contains(&view.entity_id()));
        div()
            .absolute()
            .inset_0()
            .children(self.modals.iter().enumerate().map(|(i, modal)| {
                div()
                    .id(("modal-layer", i))
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .occlude()
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(top, 0.),
                        linear_color_stop(bottom, 1.),
                    ))
                    .when(i + 1 == count, |el| {
                        el.when(!top_locked, |el| el.on_click(|_, _, cx| close_modal(cx))).child(
                            div()
                                .id("modal-body")
                                .on_click(|_, _, cx| cx.stop_propagation())
                                .child(modal.clone()),
                        )
                    })
                    .when(i + 1 != count, |el| el.child(modal.clone()))
            }))
            .when_some(self.menu.clone(), |el, menu| el.child(menu))
            .when_some(self.popover.clone(), |el, popover| el.child(popover))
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
        let has_title_element = self.title_element.is_some();
        let divider_color = t.surface_5;
        div()
            .flex()
            .flex_col()
            .when_some(self.width, |el, w| el.w(w))
            .when_some(self.height, |el, h| el.h(h.min(max_h)))
            .max_w(window.viewport_size().width - px(96.))
            .max_h(max_h)
            .bg(t.surface_3)
            .rounded(self.radius)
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
                        el.child(Button::icon_button("modal-close", "x", "Close").on_click(|_, _, cx| close_modal(cx)))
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
                            .when(stage && has_actions, |el| el.pb(px(4.)))
                            .children(self.content), "modal-content-scrollbar", None, crate::ui::ScrollbarStyle::Native, window, cx),
                    )
                }
            })
            .when_some(self.actions, |el, actions| {
                let divider = self.actions_divider;
                el.child(
                    div()
                        .p(px(16.))
                        .map(|el| if divider { el.border_t_1().border_color(divider_color) } else if stage { el.pt(px(28.)) } else { el.pt(px(0.)) })
                        .child(actions),
                )
            })
    }
}
