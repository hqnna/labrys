//! Port of `Admonition.vue`: a tinted, bordered banner with a severity icon.

use gpui::{
    AnyElement, App, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};

use super::icon_sized;
use crate::theme::{ActiveTheme as _, with_alpha};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AdmonitionKind {
    Info,
    Warning,
    Critical,
    Success,
}

#[derive(IntoElement)]
pub struct Admonition {
    kind: AdmonitionKind,
    header: Option<SharedString>,
    body: Vec<AnyElement>,
}

impl Admonition {
    pub fn new(kind: AdmonitionKind) -> Self {
        Self { kind, header: None, body: Vec::new() }
    }

    pub fn header(mut self, header: impl Into<SharedString>) -> Self {
        self.header = Some(header.into());
        self
    }
}

impl ParentElement for Admonition {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Admonition {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let (color, bg, icon) = match self.kind {
            AdmonitionKind::Info => (t.blue, t.blue_bg, "info"),
            AdmonitionKind::Warning => (t.orange, t.orange_bg, "triangle-alert"),
            AdmonitionKind::Critical => (t.red, t.red_bg, "circle-alert"),
            AdmonitionKind::Success => (t.green, t.green_bg, "check-circle"),
        };
        let has_body = !self.body.is_empty();
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .p(px(16.))
            .w_full()
            .rounded(px(16.))
            .border_1()
            .border_color(color)
            .bg(bg)
            .text_color(t.contrast)
            .child(icon_sized(icon, px(24.), color))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .when_some(self.header, |el, header| {
                        el.child(
                            div()
                                .text_size(px(18.))
                                .line_height(px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(header),
                        )
                    })
                    .when(has_body, |el| {
                        el.child(div().text_color(with_alpha(t.contrast, 0.85)).children(self.body))
                    }),
            )
    }
}
