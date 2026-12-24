//! Port of `BigOptionButton.vue`: a full-width card button with an icon tile, title, and description.

use gpui::{
    App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::{TextSize as _, icon_sized, ring};
use crate::theme::{ActiveTheme as _, brightness};

type Handler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct BigOptionButton {
    id: ElementId,
    icon: SharedString,
    title: SharedString,
    description: SharedString,
    disabled: bool,
    on_click: Option<Handler>,
}

impl BigOptionButton {
    pub fn new(
        id: impl Into<ElementId>,
        icon: &str,
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: icon.to_string().into(),
            title: title.into(),
            description: description.into(),
            disabled: false,
            on_click: None,
        }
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

impl RenderOnce for BigOptionButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let group: SharedString = format!("big-option-{:?}", self.id).into();
        let mut el = div()
            .id(self.id)
            .group(group.clone())
            .flex()
            .w_full()
            .items_center()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(20.))
            .bg(t.surface_4)
            .shadow(vec![
                ring(t.surface_5, true),
                gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.12)).blur_radius(px(1.)),
            ])
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(56.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(t.surface_5)
                    .child(icon_sized(&self.icon, px(32.), t.secondary)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_base_tw()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .child(self.title),
                    )
                    .child(
                        div()
                            .text_sm_tw()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.base)
                            .child(self.description),
                    ),
            )
            .child(
                icon_sized("chevron-right", px(20.), t.secondary)
                    .flex_none()
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.)),
            );
        if self.disabled {
            el = el.opacity(0.5).cursor_not_allowed();
        } else {
            let hovered = brightness(t.surface_4, t.hover_brightness);
            el = el.cursor_pointer().hover(move |s| s.bg(hovered));
            if let Some(f) = self.on_click {
                el = el.on_click(f);
            }
        }
        el
    }
}
