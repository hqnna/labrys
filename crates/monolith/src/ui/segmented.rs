//! Port of `SegmentedControl.vue` (a small `TabFrame` acting as a radio group).

use std::rc::Rc;

use gpui::{
    App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::Tooltip;
use crate::theme::{ActiveTheme as _, ThemeKind, with_alpha};

type Handler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct SegmentedControl {
    id: ElementId,
    items: Vec<SharedString>,
    selected: Option<usize>,
    disabled_items: Vec<usize>,
    disabled_tooltip: Option<SharedString>,
    on_select: Option<Handler>,
}

impl SegmentedControl {
    pub fn new(id: impl Into<ElementId>, items: Vec<SharedString>, selected: Option<usize>) -> Self {
        Self {
            id: id.into(),
            items,
            selected,
            disabled_items: Vec::new(),
            disabled_tooltip: None,
            on_select: None,
        }
    }

    pub fn disabled_items(mut self, items: Vec<usize>, tooltip: impl Into<SharedString>) -> Self {
        self.disabled_items = items;
        self.disabled_tooltip = Some(tooltip.into());
        self
    }

    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for SegmentedControl {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let light = t.kind == ThemeKind::Light;
        // color-mix(in srgb, green 30%, surface-3); light mode uses #d1f7e1.
        let indicator: gpui::Hsla = if light {
            gpui::rgb(0xd1f7e1).into()
        } else {
            let g: gpui::Rgba = t.green.into();
            let s: gpui::Rgba = t.surface_3.into();
            gpui::Rgba { r: g.r * 0.3 + s.r * 0.7, g: g.g * 0.3 + s.g * 0.7, b: g.b * 0.3 + s.b * 0.7, a: 1. }.into()
        };
        let active_text: gpui::Hsla = if light { gpui::rgb(0x118741).into() } else { t.green };
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .h(px(36.))
            .gap(px(2.))
            .p(px(1.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.surface_5)
            .children(self.items.into_iter().enumerate().map(|(i, label)| {
                let active = self.selected == Some(i);
                let disabled = self.disabled_items.contains(&i);
                let on_select = self.on_select.clone();
                let mut tab = div()
                    .id(("segment", i))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(32.))
                    .px(px(12.))
                    .rounded(px(10.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .text_color(if active { active_text } else { t.contrast })
                    .when(active, |el| el.bg(indicator))
                    .child(label);
                if disabled {
                    tab = tab.opacity(0.5).cursor_not_allowed();
                    if let Some(tooltip) = self.disabled_tooltip.clone() {
                        tab = tab.tooltip(Tooltip::text(tooltip));
                    }
                } else {
                    tab = tab
                        .cursor_pointer()
                        .when(!active, |el| el.hover(|s| s.bg(with_alpha(t.surface_4, 0.5))))
                        .on_click(move |_, window, cx| {
                            if let Some(f) = &on_select {
                                f(i, window, cx)
                            }
                        });
                }
                tab
            }))
    }
}
