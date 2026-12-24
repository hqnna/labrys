//! `ImageViewerEditor` in view mode: the full-window image with its name and date, previous and
//! next, edit, copy, show in folder, delete, and close. In edit mode it hosts the `ImageEditor`.

use gpui::{AppContext as _,
    Context, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, Pixels, Point, Render, ScrollEvent, StatefulInteractiveElement,
    Styled, StyledImage as _, Window, canvas, div, img, point, prelude::FluentBuilder as _, px,
};
use theseus::instance::{InstanceScreenshot, ScreenshotKey};

use super::editor::{EditorEvent, ImageEditor};
use super::{ScreenshotsPage, key_of};
use crate::theme::ActiveTheme as _;
use crate::ui::{Button, ButtonKind, TextSize as _, close_modal};

pub struct Viewer {
    page: Entity<ScreenshotsPage>,
    items: Vec<InstanceScreenshot>,
    index: usize,
    global: bool,
    focus: FocusHandle,
    editor: Option<(Entity<ImageEditor>, gpui::Subscription)>,
    /// Opened straight into the editor, so cancelling closes the viewer (`closeAfterEditing`).
    close_on_cancel: bool,
    /// The saved edit to show once the page has reloaded.
    pending: Option<ScreenshotKey>,
    /// View-mode zoom relative to fitting the image (`viewZoom`), 1 when fitted.
    view_zoom: f32,
    /// The viewport's scroll offset while zoomed in.
    scroll: Point<f32>,
    /// A drag on the image: where it started, the scroll offset then, and whether it moved.
    pan: Option<(Point<Pixels>, Point<f32>, bool)>,
    /// The current image's natural size.
    dims: Option<(std::path::PathBuf, (f32, f32))>,
}

/// `CLICK_ZOOM`, `MAX_VIEW_ZOOM` and `ZOOM_STEP` in `editor.vue`.
const CLICK_ZOOM: f32 = 2.;
const MAX_VIEW_ZOOM: f32 = 5.;
const ZOOM_STEP: f32 = 1.25;
/// The editor canvas zoom limit (`MAX_ZOOM`), which caps the view zoom as well.
const MAX_ZOOM: f32 = 4.;

impl Viewer {
    pub fn new(page: Entity<ScreenshotsPage>, items: Vec<InstanceScreenshot>, index: usize, global: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&page, |this: &mut Self, page, cx| {
            // `markSavedAndView` runs before `revealScreenshot`, so it only moves to the
            // saved edit when the search lists it; otherwise the viewer stays put.
            if let Some(key) = this.pending.clone() {
                let page = page.read(cx);
                if page.has_loaded(&key) {
                    this.pending = None;
                    let list = page.filtered(cx);
                    if let Some(index) = list.iter().position(|s| key_of(s) == key && page.matches_search(s, cx)) {
                        this.items = list;
                        this.index = index;
                    }
                }
            }
            cx.notify()
        })
        .detach();
        Self {
            page,
            items,
            index,
            global,
            focus: cx.focus_handle(),
            editor: None,
            close_on_cancel: false,
            pending: None,
            view_zoom: 1.,
            scroll: point(0., 0.),
            pan: None,
            dims: None,
        }
    }

    /// `beginEditing`.
    pub fn edit(&mut self, close_on_cancel: bool, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(self.index).cloned() else { return };
        let editor = cx.new(|cx| ImageEditor::new(item, cx));
        let subscription = cx.subscribe(&editor, |this, _, event: &EditorEvent, cx| match event {
            EditorEvent::Cancel => {
                this.editor = None;
                if this.close_on_cancel {
                    close_modal(cx);
                }
                cx.notify();
            }
            EditorEvent::Saved(saved) => {
                this.editor = None;
                this.close_on_cancel = false;
                this.pending = Some(key_of(saved));
                let saved = saved.clone();
                this.page.update(cx, |page, cx| page.edit_saved(&saved, cx));
                cx.notify();
            }
        });
        self.close_on_cancel = close_on_cancel;
        self.editor = Some((editor, subscription));
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.items.len() as isize;
        if count > 0 {
            self.index = (self.index as isize + delta).rem_euclid(count) as usize;
            self.view_zoom = 1.;
            self.pan = None;
            cx.notify();
        }
    }

    /// The fitted scale (`fitScale`) and the image's natural size.
    fn fit(&mut self, window: &Window) -> (f32, f32, f32) {
        let Some(item) = self.items.get(self.index) else { return (1., 1., 1.) };
        if self.dims.as_ref().is_none_or(|(path, _)| *path != item.path) {
            let size = image::image_dimensions(&item.path).map(|(w, h)| (w as f32, h as f32)).unwrap_or((1., 1.));
            self.dims = Some((item.path.clone(), size));
        }
        let (w, h) = self.dims.as_ref().map_or((1., 1.), |(_, size)| *size);
        let viewport = window.viewport_size();
        let (aw, ah) = ((f32::from(viewport.width) - 48.).max(1.), (f32::from(viewport.height) - 168.).max(1.));
        ((aw / w).min(ah / h), w, h)
    }

    /// `setViewZoom`: zooms relative to fitting, capped like the canvas, then centres the view.
    fn set_view_zoom(&mut self, next: f32, window: &Window, cx: &mut Context<Self>) {
        let (fit, w, h) = self.fit(window);
        self.view_zoom = if next <= 1.001 { 1. } else { (fit * next.min(MAX_VIEW_ZOOM)).clamp(0.25, MAX_ZOOM) / fit };
        // `centerViewport`.
        let viewport = window.viewport_size();
        let zoom = fit * self.view_zoom;
        self.scroll = point(
            ((w * zoom + 48. - f32::from(viewport.width)) / 2.).max(0.),
            ((h * zoom + 168. - f32::from(viewport.height)) / 2.).max(0.),
        );
        cx.notify();
    }

    fn view_zoomed(&self) -> bool {
        self.view_zoom > 1.001
    }

    fn set_scroll(&mut self, scroll: Point<f32>, window: &Window) {
        let (fit, w, h) = self.fit(window);
        let zoom = fit * self.view_zoom;
        let viewport = window.viewport_size();
        let max = point((w * zoom + 48. - f32::from(viewport.width)).max(0.), (h * zoom + 168. - f32::from(viewport.height)).max(0.));
        self.scroll = point(scroll.x.clamp(0., max.x), scroll.y.clamp(0., max.y));
    }

    /// `stopPan`: a click without dragging zooms in, or back out when zoomed.
    fn stop_pan(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some((_, _, moved)) = self.pan.take() {
            if !moved {
                if self.view_zoomed() { self.set_view_zoom(1., window, cx) } else { self.set_view_zoom(CLICK_ZOOM, window, cx) }
            }
            cx.notify();
        }
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let editor = self.editor.as_ref().map(|(editor, _)| editor.clone());
        if editor.is_none() && !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        let viewport = window.viewport_size();
        let Some(item) = self.items.get(self.index).cloned() else {
            return div().into_any_element();
        };
        let count = self.items.len();
        let date = crate::i18n::format_date(item.created_at, crate::i18n::DateStyle::LongWithTime);
        let description = if self.global { fl!("app-screenshots-preview-instance-and-date", instance = item.instance_name.to_string(), date = date) } else { date };
        let copied = self.page.read(cx).is_copied(&item);
        let divider = || div().w(px(1.)).h(px(24.)).bg(gpui::hsla(0., 0., 1., 0.1));
        let (copy_item, open_item, delete_item) = (item.clone(), item.clone(), item.clone());
        let page = self.page.clone();
        let (fit, w, h) = self.fit(window);
        let zoom = fit * self.view_zoom;
        let (dw, dh) = (w * zoom, h * zoom);
        let (aw, ah) = ((f32::from(viewport.width) - 48.).max(1.), (f32::from(viewport.height) - 168.).max(1.));
        let x = if dw <= aw { 24. + (aw - dw) / 2. } else { 24. - self.scroll.x };
        let y = if dh <= ah { 76. + (ah - dh) / 2. } else { 76. - self.scroll.y };
        let image_bounds = (px(x), px(y), px(dw), px(dh));
        let zoomed = self.view_zoomed();
        let view_zoom = self.view_zoom;
        let can_zoom_in = zoom < MAX_ZOOM && self.view_zoom < MAX_VIEW_ZOOM;

        div()
            .id("screenshot-viewer")
            .track_focus(&self.focus)
            .relative()
            .w(viewport.width)
            .h(viewport.height)
            .bg(gpui::hsla(0., 0., 0., 0.95))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
                _ if this.editor.is_some() => {}
                "left" => this.step(-1, cx),
                "right" => this.step(1, cx),
                _ => {}
            }))
            .when(editor.is_none(), |el| {
                el.on_click(|_, _, cx| close_modal(cx)).on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                    let up = f32::from(event.delta.pixel_delta(px(20.)).y) > 0.;
                    this.set_view_zoom(this.view_zoom * if up { 1.1 } else { 1. / 1.1 }, window, cx);
                }))
            })
            .when(editor.is_none(), |el| {
                el.child(
                    div()
                        .id("viewer-image")
                        .absolute()
                        .left(image_bounds.0)
                        .top(image_bounds.1)
                        .w(image_bounds.2)
                        .h(image_bounds.3)
                        .cursor(if self.pan.as_ref().is_some_and(|p| p.2) {
                            gpui::CursorStyle::ClosedHand
                        } else if zoomed {
                            gpui::CursorStyle::OpenHand
                        } else {
                            gpui::CursorStyle::Arrow
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.pan = Some((event.position, this.scroll, false));
                            }),
                        )
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(img(item.path.clone()).size_full().object_fit(ObjectFit::Fill)),
                )
                .children(self.pan.is_some().then(|| {
                    let weak = cx.weak_entity();
                    canvas(
                        |_, _, _| {},
                        move |_, _, window, _| {
                            let w = weak.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                                if phase == gpui::DispatchPhase::Bubble {
                                    let _ = w.update(cx, |this, cx| {
                                        let Some((start, scroll, moved)) = this.pan.as_mut() else { return };
                                        let (dx, dy) = (f32::from(event.position.x - start.x), f32::from(event.position.y - start.y));
                                        if dx.abs() > 2. || dy.abs() > 2. {
                                            *moved = true;
                                        }
                                        let next = point(scroll.x - dx, scroll.y - dy);
                                        this.set_scroll(next, window);
                                        cx.notify();
                                    });
                                }
                            });
                            let w = weak.clone();
                            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                                if phase == gpui::DispatchPhase::Bubble && event.button == MouseButton::Left {
                                    let _ = w.update(cx, |this, cx| this.stop_pan(window, cx));
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_0()
                }))
            })
            .children(editor.clone())
            .child(
                div()
                    .absolute()
                    .left(px(24.))
                    .top(px(72.))
                    .max_w(px(672.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_base_tw()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .truncate()
                            .child(item.file_name.clone()),
                    )
                    .child(div().mt(px(4.)).text_xs_tw().text_color(gpui::white()).truncate().child(description)),
            )
            .when(editor.is_none(), |el| el.child(
                div().absolute().left_0().right_0().bottom(px(24.)).flex().justify_center().child(
                    div()
                        .id("viewer-bar")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .p(px(8.))
                        .rounded(px(20.))
                        .border_1()
                        .border_color(gpui::hsla(0., 0., 1., 0.1))
                        .bg(t.surface_3)
                        .shadow(vec![gpui::BoxShadow::new(px(0.), px(16.), gpui::hsla(0., 0., 0., 0.32)).blur_radius(px(48.))])
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .when(count > 1, |el| {
                            el.child(
                                Button::icon_button("viewer-prev", "left-arrow", fl!("monolith-screenshots-viewer-previous"))
                                    .kind(ButtonKind::Quiet(None))
                                    .on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))),
                            )
                            .child(
                                div()
                                    .min_w(px(56.))
                                    .flex()
                                    .justify_center()
                                    .gap(px(4.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.secondary)
                                    .child(div().text_color(t.contrast).child((self.index + 1).to_string()))
                                    .child(format!("/ {count}")),
                            )
                            .child(
                                Button::icon_button("viewer-next", "right-arrow", &fl!("button-next"))
                                    .kind(ButtonKind::Quiet(None))
                                    .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
                            )
                            .child(divider())
                        })
                        .child(
                            Button::icon_button("viewer-zoom-out", "zoom-out", &fl!("files-image_viewer-zoom_out"))
                                .kind(ButtonKind::Quiet(None))
                                .disabled(!zoomed)
                                .on_click(cx.listener(move |this, _, window, cx| this.set_view_zoom(view_zoom / ZOOM_STEP, window, cx))),
                        )
                        .child(
                            div().w(px(64.)).child(
                                Button::new("viewer-fit")
                                    .kind(ButtonKind::Quiet(None))
                                    .full_width()
                                    .tooltip(fl!("image-viewer-editor-zoom-fit-workspace"))
                                    .custom(div().text_color(t.base).child(format!("{}%", (view_zoom * 100.).round())))
                                    .on_click(cx.listener(|this, _, window, cx| this.set_view_zoom(1., window, cx))),
                            ),
                        )
                        .child(
                            Button::icon_button("viewer-zoom-in", "zoom-in", &fl!("files-image_viewer-zoom_in"))
                                .kind(ButtonKind::Quiet(None))
                                .disabled(!can_zoom_in)
                                .on_click(cx.listener(move |this, _, window, cx| this.set_view_zoom(view_zoom * ZOOM_STEP, window, cx))),
                        )
                        .child(divider())
                        .child(
                            Button::icon_button("viewer-edit", "edit", &fl!("image-viewer-edit"))
                                .kind(ButtonKind::Quiet(None))
                                .on_click(cx.listener(|this, _, _, cx| this.edit(false, cx))),
                        )
                        .child(
                            Button::icon_button(
                                "viewer-copy",
                                if copied { "check" } else { "clipboard-copy" },
                                &if copied { fl!("app-screenshots-copied") } else { fl!("app-screenshots-copy") },
                            )
                            .kind(ButtonKind::Quiet(None))
                            .on_click({
                                let page = page.clone();
                                move |_, _, cx| page.update(cx, |page, cx| page.copy(&copy_item, cx))
                            }),
                        )
                        .child(
                            Button::icon_button("viewer-open", "folder-open", &fl!("app-screenshots-show-in-folder"))
                                .kind(ButtonKind::Quiet(None))
                                .on_click(move |_, _, _| ScreenshotsPage::show_in_folder(&open_item)),
                        )
                        .child(
                            Button::icon_button("viewer-delete", "trash", &fl!("label-delete"))
                                .kind(ButtonKind::QuietFilled(crate::ui::ButtonColor::Red))
                                .on_click({
                                    let page = page.clone();
                                    move |_, _, cx| {
                                        let shot = delete_item.clone();
                                        page.update(cx, |page, cx| {
                                            page.request_delete(shot, Some(Box::new(|cx| close_modal(cx))), cx)
                                        })
                                    }
                                }),
                        )
                        .child(divider())
                        .child(
                            Button::icon_button("viewer-close", "x", &fl!("image-viewer-close"))
                                .kind(ButtonKind::Quiet(None))
                                .on_click(|_, _, cx| close_modal(cx)),
                        ),
                ),
            ))
            .into_any_element()
    }
}
