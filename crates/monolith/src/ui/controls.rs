//! Toggle, Checkbox, ProgressBar, and Chip from `@modrinth/ui`.

use gpui::{
    App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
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
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let mut el = div()
            .id(self.id)
            .flex_none()
            .flex()
            .items_center()
            .h(px(24.))
            .w(px(48.))
            .p(px(3.))
            .rounded_full()
            .border_1()
            .border_color(t.surface_5)
            .bg(if self.on { t.brand } else { t.surface_4 })
            .when(self.on, |el| el.justify_end())
            .child(div().size(px(16.)).rounded_full().bg(if self.on { t.accent_contrast } else { t.gray }));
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

/// The 8px rounded progress bar from `ProgressBar.vue`.
#[derive(IntoElement)]
pub struct ProgressBar {
    fraction: f32,
    full_width: bool,
}

impl ProgressBar {
    pub fn new(fraction: f32) -> Self {
        Self { fraction: fraction.clamp(0., 1.), full_width: false }
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        div()
            .h(px(8.))
            .w_full()
            .when(!self.full_width, |el| el.max_w(px(240.)))
            .rounded_full()
            .bg(t.brand_highlight)
            .overflow_hidden()
            .child(div().h_full().w(relative(self.fraction)).rounded_full().bg(t.brand))
    }
}

/// A 28px bordered chip (`Chip.vue`), used for tags and filters.
#[derive(IntoElement)]
pub struct Chip {
    label: SharedString,
    icon: Option<SharedString>,
}

impl Chip {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), icon: None }
    }

    pub fn icon(mut self, icon: &str) -> Self {
        self.icon = Some(icon.to_string().into());
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .px(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.surface_5)
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.base)
            .when_some(self.icon, |el, icon| el.child(icon_sized(&icon, px(16.), t.secondary)))
            .child(self.label)
    }
}

use gpui::prelude::FluentBuilder as _;
