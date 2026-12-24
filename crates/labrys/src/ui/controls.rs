//! Toggle, Checkbox, and ProgressBar from `@modrinth/ui`.

use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, px, relative,
};

use super::icon_sized;
use crate::theme::ActiveTheme as _;

type Handler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// The 48×24 pill switch from `Toggle.vue`.
#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    on: bool,
    disabled: bool,
    on_click: Option<Handler>,
}

impl Toggle {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self { id: id.into(), on, disabled: false, on_click: None }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The track's colors and the knob's slide and color: `duration-200`, Tailwind's default easing.
        let duration = std::time::Duration::from_millis(200);
        let presence = super::anim::track((self.id.clone(), "slide"), self.on, duration, window, cx);
        presence.tick(duration, std::time::Duration::ZERO, window);
        let v = presence.eased(duration, std::time::Duration::ZERO, super::anim::tw_ease);
        let t = cx.theme();
        let group: SharedString = format!("toggle-{:?}", self.id).into();
        let disabled = self.disabled;
        let mut el = div()
            .id(self.id)
            .group(group.clone())
            .flex_none()
            .flex()
            .items_center()
            .h(px(24.))
            .w(px(48.))
            .p(px(3.))
            .rounded_full()
            .border_1()
            .border_color(t.surface_5)
            .bg(super::anim::mix(t.surface_4, t.brand, v))
            .child(
                div()
                    .id("knob")
                    .relative()
                    .left(px(24. * v))
                    .size(px(16.))
                    .rounded_full()
                    .bg(super::anim::mix(t.gray, t.accent_contrast, v))
                    .when(!disabled, |el| {
                        el.group_hover(group.clone(), |s| s.size(px(18.)).m(px(-1.)))
                            .group_active(group, |s| s.size(px(14.)).m(px(1.)))
                    }),
            );
        if self.disabled {
            el = el.opacity(0.5).cursor_not_allowed();
        } else {
            el = el.cursor_pointer();
            if let Some(f) = self.on_click {
                el = el.on_click(f);
            }
        }
        el
    }
}

/// The brand checkbox from `Checkbox.vue`, with an optional label.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    checked: bool,
    indeterminate: bool,
    label: Option<SharedString>,
    on_click: Option<Handler>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self { id: id.into(), checked, indeterminate: false, label: None, on_click: None }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Shows a dash for a partially checked group (when not `checked`).
    pub fn indeterminate(mut self, indeterminate: bool) -> Self {
        self.indeterminate = indeterminate;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let boxed = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .size(px(20.))
            .rounded(px(6.))
            .border_1()
            .when(self.checked, |el| {
                el.bg(t.brand)
                    .border_color(t.button_border)
                    .child(icon_sized("check", px(14.), t.accent_contrast))
            })
            .when(!self.checked, |el| el.bg(t.checkbox_bg).border_color(t.surface_5))
            .when(!self.checked && self.indeterminate, |el| el.child(icon_sized("minus", px(14.), t.contrast)));
        let mut el = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(px(12.))
            .cursor_pointer()
            .text_color(t.contrast)
            .child(boxed);
        if let Some(label) = self.label {
            el = el.child(label);
        }
        if let Some(f) = self.on_click {
            el = el.on_click(f);
        }
        el
    }
}

const BAR_TRANSITION: std::time::Duration = std::time::Duration::from_millis(200);

/// The 8px rounded progress bar from `ProgressBar.vue`.
#[derive(IntoElement)]
pub struct ProgressBar {
    fraction: f32,
    full_width: bool,
    id: Option<gpui::ElementId>,
}

impl ProgressBar {
    pub fn new(fraction: f32) -> Self {
        Self { fraction: fraction.clamp(0., 1.), full_width: false, id: None }
    }

    /// Transitions the fill's width (`progress-bar--animated`: `width 0.2s ease-in-out`).
    pub fn id(mut self, id: impl Into<gpui::ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fraction = match self.id {
            Some(id) => super::anim::follow(id, self.fraction, BAR_TRANSITION, super::anim::ease_in_out, window, cx),
            None => self.fraction,
        };
        let t = cx.theme();
        div()
            .h(px(8.))
            .w_full()
            .when(!self.full_width, |el| el.max_w(px(240.)))
            .rounded_full()
            .bg(t.brand_highlight)
            .overflow_hidden()
            .child(div().h_full().w(relative(fraction)).rounded_full().bg(t.brand))
    }
}

use gpui::prelude::FluentBuilder as _;
