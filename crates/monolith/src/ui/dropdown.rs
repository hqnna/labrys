//! Port of `Combobox.vue`: a base-button trigger with a chevron and a 300px-max option list.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder as _, px,
};

use gpui::Transformation;

use super::icon_sized;
use crate::theme::ActiveTheme as _;

#[derive(IntoElement)]
pub struct Dropdown {
    id: ElementId,
    options: Vec<SharedString>,
    selected: Option<usize>,
    placeholder: SharedString,
    width: Option<Pixels>,
    icon: Option<SharedString>,
    on_select: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
}

impl Dropdown {
    pub fn new(id: impl Into<ElementId>, options: Vec<SharedString>, selected: Option<usize>) -> Self {
        Self {
            id: id.into(),
            options,
            selected,
            placeholder: "Select an option".into(),
            width: None,
            icon: None,
            on_select: None,
        }
    }

    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn icon(mut self, icon: &str) -> Self {
        self.icon = Some(icon.to_string().into());
        self
    }

    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Dropdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let open = window.use_keyed_state(self.id.clone(), cx, |_, _| false);
        let is_open = *open.read(cx);
        let width = self.width.unwrap_or(px(240.));
        let label: AnyElement = match self.selected.and_then(|i| self.options.get(i)) {
            Some(label) => div().font_weight(FontWeight::SEMIBOLD).truncate().child(label.clone()).into_any_element(),
            None => div()
                .text_color(t.secondary)
                .opacity(0.7)
                .font_weight(FontWeight::MEDIUM)
                .truncate()
                .child(self.placeholder.clone())
                .into_any_element(),
        };
        let toggle = open.clone();
        let trigger = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .w(width)
            .h(px(36.))
            .px(px(10.))
            .rounded(px(12.))
            .bg(t.surface_4)
            .text_color(t.contrast)
            .shadow(vec![super::ring(t.surface_5, true)])
            .cursor_pointer()
            .hover(|s| s.bg(t.hover(t.surface_4)))
            .on_click(move |_, _, cx| toggle.update(cx, |open, cx| {
                *open = !*open;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .when_some(self.icon.clone(), |el, icon| el.child(icon_sized(&icon, px(20.), t.base)))
                    .child(label),
            )
            .child(icon_sized("chevron-left", px(20.), t.base).with_transformation(Transformation::rotate(
                gpui::radians(if is_open { std::f32::consts::FRAC_PI_2 } else { -std::f32::consts::FRAC_PI_2 }),
            )));

        let selected = self.selected;
        let on_select = self.on_select.clone();
        let close = open.clone();
        let count = self.options.len();
        let scroll = window
            .use_keyed_state(ElementId::from((self.id.clone(), "scroll")), cx, |_, _| gpui::ScrollHandle::new())
            .read(cx)
            .clone();
        div().relative().flex_none().child(trigger).when(is_open, |el| {
            el.child(
                div().absolute().top(px(44.)).left_0().child(deferred(
                    anchored().snap_to_window_with_margin(px(8.)).child(
                        div()
                            .id("dropdown-list")
                            .occlude()
                            .on_mouse_down_out(move |_, _, cx| {
                                close.update(cx, |open, cx| {
                                    *open = false;
                                    cx.notify();
                                })
                            })
                            .w(width)
                            .max_h(px(300.))
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .rounded(px(14.))
                            .border_1()
                            .border_color(t.surface_5)
                            .bg(t.surface_4)
                            .shadow(vec![
                                gpui::BoxShadow::new(px(0.), px(25.), gpui::hsla(0., 0., 0., 0.25))
                                    .blur_radius(px(50.))
                                    .spread_radius(px(-12.)),
                            ])
                            .children(self.options.into_iter().enumerate().map(|(i, option)| {
                                let chosen = selected == Some(i);
                                let on_select = on_select.clone();
                                let open = open.clone();
                                let group: SharedString = format!("dropdown-option-{i}").into();
                                let row_bg = super::list_row_bg(&scroll, i, count, px(13.), px(13.));
                                div()
                                    .id(("option", i))
                                    .group(group.clone())
                                    .relative()
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .px(px(16.))
                                    .py(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .text_color(if chosen { t.green } else { t.contrast })
                                    .child(if chosen {
                                        row_bg.bg(t.green_highlight)
                                    } else {
                                        row_bg.group_hover(group, |s| s.bg(crate::theme::brightness(t.surface_4, 1.15)))
                                    })
                                    .on_click(move |_, window, cx| {
                                        open.update(cx, |open, cx| {
                                            *open = false;
                                            cx.notify();
                                        });
                                        if let Some(f) = &on_select {
                                            f(i, window, cx);
                                        }
                                    })
                                    .child(option)
                            })),
                    ),
                ).with_priority(2)),
            )
        })
    }
}
