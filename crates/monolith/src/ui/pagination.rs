//! Port of `Pagination.vue`: previous, first, current window, ellipsis, last, next.

use std::rc::Rc;

use gpui::{
    App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::{Button, ButtonKind, icon_sized};
use crate::theme::ActiveTheme as _;

#[derive(IntoElement)]
pub struct Pagination {
    id: ElementId,
    page: u32,
    count: u32,
    on_select: Rc<dyn Fn(u32, &mut Window, &mut App)>,
}

impl Pagination {
    pub fn new(id: impl Into<ElementId>, page: u32, count: u32, on_select: impl Fn(u32, &mut Window, &mut App) + 'static) -> Self {
        Self { id: id.into(), page, count, on_select: Rc::new(on_select) }
    }

    fn pages(&self) -> Vec<Option<u32>> {
        let (first, last, current) = (1, self.count, self.page);
        let start = if current == last { (current.saturating_sub(1)).max(first) } else { current };
        let end = last.min(start + 1);
        let mut pages = Vec::new();
        if start > first {
            pages.push(Some(first));
        }
        if start > first + 1 {
            pages.push(None);
        }
        pages.extend((start..=end).map(Some));
        if end + 1 < last {
            pages.push(None);
        }
        if end < last {
            pages.push(Some(last));
        }
        pages
    }
}

impl RenderOnce for Pagination {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        if self.count <= 1 {
            return div().into_any_element();
        }
        let pages = self.pages();
        let page = self.page;
        let count = self.count;
        let last_shown = pages.last().copied().flatten();
        let select = self.on_select.clone();
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .when(page > 1, |el| {
                let select = select.clone();
                el.child(
                    Button::icon_button("page-prev", "chevron-left", fl!("ui-pagination-previous-page"))
                        .kind(ButtonKind::Quiet(None))
                        .on_click(move |_, w, cx| select(page - 1, w, cx)),
                )
            })
            .children(pages.into_iter().enumerate().map(|(i, item)| match item {
                None => div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(20.))
                    .child(icon_sized("more-horizontal", px(20.), t.base))
                    .into_any_element(),
                Some(n) => {
                    let current = n == page;
                    let select = select.clone();
                    div()
                        .id(("page", i))
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(36.))
                        .min_w(px(36.))
                        .px(px(10.))
                        .rounded_full()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(current, |el| el.bg(t.brand_highlight).text_color(t.brand))
                        .when(!current, |el| {
                            el.text_color(t.base)
                                .cursor_pointer()
                                .hover(|s| s.bg(t.hover(t.surface_4)))
                                .on_click(move |_, w, cx| select(n, w, cx))
                        })
                        .child(n.to_string())
                        .into_any_element()
                }
            }))
            .when(Some(page) != last_shown && page < count, |el| {
                let select = select.clone();
                el.child(
                    Button::icon_button("page-next", "chevron-right", fl!("ui-pagination-next-page"))
                        .kind(ButtonKind::Quiet(None))
                        .on_click(move |_, w, cx| select(page + 1, w, cx)),
                )
            })
            .into_any_element()
    }
}
