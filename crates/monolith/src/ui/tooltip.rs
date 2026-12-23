//! The app's tooltip: `surface-3` panel, 1px `surface-5` border, 14.4px medium text.

use gpui::{
    AnyView, App, AppContext as _, Context, FontWeight, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, div, px,
};

use crate::theme::ActiveTheme as _;

pub struct Tooltip {
    text: SharedString,
}

impl Tooltip {
    pub fn text(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
        let text = text.into();
        move |_, cx| cx.new(|_| Self { text: text.clone() }).into()
    }
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        div().pl(px(12.)).pt(px(16.)).child(
            div()
                .font_family(crate::assets::FONT_FAMILY)
                .bg(t.surface_3)
                .border_1()
                .border_color(t.surface_5)
                .rounded(px(8.))
                .px(px(12.))
                .py(px(10.))
                .text_size(px(14.4))
                .line_height(px(14.4))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.contrast)
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(2.), gpui::hsla(0., 0., 0., 0.25))
                        .blur_radius(px(4.)),
                ])
                .child(self.text.clone()),
        )
    }
}
