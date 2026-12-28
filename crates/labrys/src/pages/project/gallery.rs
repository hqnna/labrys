//! The Gallery tab (`Gallery.vue`) and its read-only image viewer.

use std::rc::Rc;

use gpui::{
    AnyElement, AppContext as _, Context, FontWeight, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, StyledImage as _, Window,
    div, img, prelude::FluentBuilder as _, px,
};

use super::{Data, ProjectPage};
use crate::theme::ActiveTheme as _;
use crate::ui::{Button, ButtonKind, close_modal, icon_sized, open_modal};

#[derive(Clone)]
struct Image {
    url: String,
    raw_url: String,
    title: Option<String>,
    description: Option<String>,
    created: chrono::DateTime<chrono::Utc>,
}

fn sorted(data: &Data) -> Vec<Image> {
    let mut items: Vec<_> = data.project.gallery.iter().collect();
    items.sort_by_key(|i| i.ordering);
    items
        .into_iter()
        .map(|i| Image {
            url: i.url.clone(),
            raw_url: i.raw_url.clone(),
            title: i.title.clone(),
            description: i.description.clone(),
            created: i.created,
        })
        .collect()
}

pub fn render(data: &Rc<Data>, window: &mut Window, cx: &mut Context<ProjectPage>) -> AnyElement {
    let t = cx.theme().clone();
    let items = sorted(data);
    // `repeat(auto-fill, minmax(20rem, 1fr))` with a 16px gap.
    let width = window.viewport_size().width - px(65.) - crate::shell::sidebar_width() - crate::ui::PAGE_GUTTER - px(48.);
    let columns = ((f32::from(width) + 16.) / (320. + 16.)).floor().max(1.) as usize;
    let card_width = (width - px(16.) * (columns as f32 - 1.)) / columns as f32;
    let items = Rc::new(items);
    let cards: Vec<AnyElement> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let all = items.clone();
            div()
                .id(("gallery-item", i))
                .w(card_width)
                .flex()
                .flex_col()
                .rounded(px(16.))
                .overflow_hidden()
                .border_1()
                .border_color(t.surface_4)
                .bg(t.surface_3)
                .shadow(crate::pages::home::card_shadow())
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let viewer = cx.new(|_| GalleryViewer { items: all.clone(), index: i });
                    open_modal(viewer, cx);
                })
                .child(
                    img(SharedString::from(item.url.clone()))
                        .w_full()
                        .h(card_width / 2.)
                        .rounded_t(px(15.))
                        .object_fit(ObjectFit::Cover),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .p(px(16.))
                        .when_some(item.title.clone().filter(|s| !s.is_empty()), |el, title| {
                            el.child(
                                div()
                                    .mt(px(14.))
                                    .text_size(px(18.))
                                    .line_height(px(22.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.contrast)
                                    .child(title),
                            )
                        })
                        .when_some(item.description.clone().filter(|s| !s.is_empty()), |el, d| {
                            el.child(div().line_height(px(18.)).text_color(t.base).child(d))
                        }),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(16.))
                        .pb(px(16.))
                        .line_height(px(19.))
                        .text_color(t.secondary)
                        .child(icon_sized("calendar", px(16.), t.secondary))
                        .child(crate::i18n::format_date(item.created, crate::i18n::DateStyle::Long)),
                )
                .into_any_element()
        })
        .collect();
    div().flex().flex_wrap().gap(px(16.)).children(cards).into_any_element()
}

/// `ImageViewerEditor` in read-only mode: the image with its title, prev/next and "open in browser".
struct GalleryViewer {
    items: Rc<Vec<Image>>,
    index: usize,
}

impl Render for GalleryViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let item = self.items[self.index].clone();
        let count = self.items.len();
        let viewport = window.viewport_size();
        let max_w = viewport.width * 0.85;
        let max_h = viewport.height * 0.7;
        let raw = item.raw_url.clone();
        let nav = |id: &'static str, icon: &str, label: &str, step: isize, cx: &mut Context<Self>| {
            let weak = cx.weak_entity();
            Button::icon_button(id, icon, label).circular(true).on_click(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.index = (this.index as isize + step).rem_euclid(count as isize) as usize;
                    cx.notify();
                });
            })
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .child(
                img(SharedString::from(item.url.clone()))
                    .max_w(max_w)
                    .max_h(max_h)
                    .w(max_w)
                    .h(max_h)
                    .object_fit(ObjectFit::Contain)
                    .rounded(px(12.)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .p(px(12.))
                    .rounded(px(16.))
                    .bg(t.surface_3)
                    .border_1()
                    .border_color(t.surface_4)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .max_w(px(480.))
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.contrast)
                                    .child(item.title.clone().unwrap_or_default()),
                            )
                            .when_some(item.description.clone().filter(|s| !s.is_empty()), |el, d| {
                                el.child(div().text_color(t.base).child(d))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(Button::icon_button("viewer-close", "x", &fl!("image-viewer-close")).circular(true).on_click(|_, _, cx| close_modal(cx)))
                            .child(
                                Button::icon_button("viewer-open", "external", fl!("labrys-project-gallery-open-image-in-new-tab"))
                                    .circular(true)
                                    .on_click(move |_, _, _| {
                                        let _ = open::that_detached(&raw);
                                    }),
                            )
                            .when(count > 1, |el| {
                                el.child(nav("viewer-prev", "left-arrow", &fl!("labrys-project-gallery-previous"), -1, cx).kind(ButtonKind::Base))
                                    .child(nav("viewer-next", "right-arrow", &fl!("button-next"), 1, cx).kind(ButtonKind::Base))
                            }),
                    ),
            )
    }
}
