//! `ImageViewerEditor` in view mode: the full-window image with its name and date, previous and
//! next, edit, copy, show in folder, delete, and close. In edit mode it hosts the `ImageEditor`.

use chrono::Local;
use gpui::{AppContext as _,
    Context, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ObjectFit, ParentElement,
    Render, StatefulInteractiveElement, Styled, StyledImage as _, Window, div, img, prelude::FluentBuilder as _, px,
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
}

impl Viewer {
    pub fn new(page: Entity<ScreenshotsPage>, items: Vec<InstanceScreenshot>, index: usize, global: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&page, |this: &mut Self, page, cx| {
            if let Some(key) = this.pending.clone() {
                let list = page.read(cx).filtered(cx);
                if let Some(index) = list.iter().position(|s| key_of(s) == key) {
                    this.items = list;
                    this.index = index;
                    this.pending = None;
                }
            }
            cx.notify()
        })
        .detach();
        Self { page, items, index, global, focus: cx.focus_handle(), editor: None, close_on_cancel: false, pending: None }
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
        let date = item.created_at.with_timezone(&Local).format("%B %-d, %Y at %-I:%M %p").to_string();
        let description = if self.global { format!("{} · {date}", item.instance_name) } else { date };
        let copied = self.page.read(cx).is_copied(&item);
        let divider = || div().w(px(1.)).h(px(24.)).bg(gpui::hsla(0., 0., 1., 0.1));
        let (copy_item, open_item, delete_item) = (item.clone(), item.clone(), item.clone());
        let page = self.page.clone();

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
            .when(editor.is_none(), |el| el.on_click(|_, _, cx| close_modal(cx)))
            .when(editor.is_none(), |el| {
                el.child(
                    div()
                        .absolute()
                        .left(px(24.))
                        .right(px(24.))
                        .top(px(76.))
                        .bottom(px(92.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(item.path.clone()).size_full().object_fit(ObjectFit::Contain)),
                )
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
                                Button::icon_button("viewer-prev", "left-arrow", "Previous")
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
                                Button::icon_button("viewer-next", "right-arrow", "Next")
                                    .kind(ButtonKind::Quiet(None))
                                    .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
                            )
                            .child(divider())
                        })
                        .child(
                            Button::icon_button("viewer-edit", "edit", "Edit")
                                .kind(ButtonKind::Quiet(None))
                                .on_click(cx.listener(|this, _, _, cx| this.edit(false, cx))),
                        )
                        .child(
                            Button::icon_button(
                                "viewer-copy",
                                if copied { "check" } else { "clipboard-copy" },
                                if copied { "Copied" } else { "Copy image" },
                            )
                            .kind(ButtonKind::Quiet(None))
                            .on_click({
                                let page = page.clone();
                                move |_, _, cx| page.update(cx, |page, cx| page.copy(&copy_item, cx))
                            }),
                        )
                        .child(
                            Button::icon_button("viewer-open", "folder-open", "Show in folder")
                                .kind(ButtonKind::Quiet(None))
                                .on_click(move |_, _, _| ScreenshotsPage::show_in_folder(&open_item)),
                        )
                        .child(
                            Button::icon_button("viewer-delete", "trash", "Delete")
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
                            Button::icon_button("viewer-close", "x", "Close")
                                .kind(ButtonKind::Quiet(None))
                                .on_click(|_, _, cx| close_modal(cx)),
                        ),
                ),
            ))
            .into_any_element()
    }
}
