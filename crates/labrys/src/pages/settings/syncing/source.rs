//! `sync-source-modal.vue`: pick the instance whose data seeds a newly synced option.

use gpui::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div, prelude::FluentBuilder as _, px,
};

use super::SyncingSettings;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, InputEvent, InputFrame, ModalFrame, TextInput, TooltipExt as _,
    close_modal, icon_sized, spinner,
};

pub struct SyncSourceModal {
    parent: WeakEntity<SyncingSettings>,
    search: Entity<TextInput>,
}

impl SyncSourceModal {
    pub fn new(parent: WeakEntity<SyncingSettings>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("app-settings-synced-options-choose-sync-source-search-placeholder"), cx));
        cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        if let Some(parent) = parent.upgrade() {
            cx.observe(&parent, |_, _, cx| cx.notify()).detach();
        }
        Self { parent, search }
    }
}

impl Render for SyncSourceModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let Some(parent) = self.parent.upgrade() else { return div().into_any_element() };
        let parent_state = parent.read(cx);
        let pending = parent_state.pending();
        let Some(base) = parent_state.base.as_ref() else { return div().into_any_element() };
        let (title, description) = base.copy();
        let query = self.search.read(cx).text().trim().to_lowercase();
        let filtered: Vec<super::Source> =
            base.sources.iter().filter(|s| s.name.to_lowercase().contains(&query)).cloned().collect();
        let can_confirm = !base.loading
            && !pending
            && !base.error
            && base.sources.iter().any(|s| s.id == base.selected && s.eligible);
        let selected = base.selected.clone();
        let (loading, error) = (base.loading, base.error);

        let centered = || div().flex().flex_1().flex_col().items_center().justify_center();
        let body: AnyElement = if loading {
            centered().child(spinner("sync-source-loading", px(20.), t.secondary)).into_any_element()
        } else if error {
            let weak = self.parent.clone();
            centered()
                .gap(px(12.))
                .child(div().text_center().text_color(t.base).child(fl!("app-settings-synced-options-choose-sync-source-load-error")))
                .child(Button::new("sync-source-retry").label(fl!("app-settings-synced-options-choose-sync-source-retry")).on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(option) = this.base.as_ref().map(|b| b.option) {
                            this.choose_base(option, window, cx);
                        }
                    });
                }))
                .into_any_element()
        } else if filtered.is_empty() {
            centered().text_color(t.secondary).child(fl!("app-settings-synced-options-choose-sync-source-no-instances-found")).into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(filtered.into_iter().enumerate().map(|(i, source)| {
                    let checked = source.id == selected;
                    let disabled = pending || !source.eligible;
                    let weak = self.parent.clone();
                    let id = source.id.clone();
                    // `CheckCircleButton`: a large quiet button with a check circle at the end.
                    let button = div()
                        .id(("sync-source", i))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                        .w_full()
                        .min_h(px(40.))
                        .px(px(8.))
                        .rounded(px(14.))
                        .border_1()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.contrast)
                        .map(|el| {
                            if checked {
                                el.border_color(t.brand).bg(t.brand_highlight)
                            } else {
                                el.border_color(gpui::transparent_black())
                                    .when(!disabled, |el| el.hover(|s| s.bg(t.surface_3)))
                            }
                        })
                        .when(disabled, |el| el.opacity(0.5).cursor_not_allowed())
                        .when(!disabled, |el| {
                            el.cursor_pointer().on_click(move |_, _, cx| {
                                let id = id.clone();
                                let _ = weak.update(cx, |this, cx| {
                                    if let Some(base) = this.base.as_mut() {
                                        base.selected = id;
                                    }
                                    cx.notify();
                                });
                            })
                        })
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    Avatar::new(AvatarSource::from_icon(source.icon_path.as_deref()), px(20.))
                                        .radius(px(6.))
                                        .tint_by(source.id.clone()),
                                )
                                .child(div().flex_1().min_w_0().truncate().child(source.name.clone())),
                        )
                        .child(if checked {
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .size(px(24.))
                                .rounded_full()
                                .bg(t.brand)
                                .child(icon_sized("check", px(16.), t.accent_contrast))
                                .into_any_element()
                        } else {
                            div().flex_none().size(px(24.)).rounded_full().border_1().border_color(t.surface_5).into_any_element()
                        });
                    let row = div().id(("sync-source-row", i)).child(button);
                    if source.eligible {
                        row.into_any_element()
                    } else {
                        row.tooltip_text(fl!("app-settings-synced-options-choose-sync-source-ineligible")).into_any_element()
                    }
                }))
                .into_any_element()
        };

        let cancel_parent = self.parent.clone();
        let sync_parent = self.parent.clone();
        let actions = div()
            .flex()
            .justify_end()
            .gap(px(8.))
            .p(px(8.))
            .child(
                Button::new("sync-source-cancel")
                    .label(fl!("app-java-detection-cancel"))
                    .icon("x")
                    .kind(ButtonKind::Outlined(None))
                    .disabled(pending)
                    .on_click(move |_, _, cx| {
                        let _ = cancel_parent.update(cx, |this, cx| {
                            this.base = None;
                            cx.notify();
                        });
                        close_modal(cx);
                    }),
            )
            .child(
                Button::new("sync-source-sync")
                    .label(fl!("app-settings-synced-options-choose-sync-source-sync"))
                    .custom(if pending {
                        spinner("sync-source-spin", px(20.), t.accent_contrast).into_any_element()
                    } else {
                        icon_sized("refresh-cw", px(20.), t.accent_contrast).into_any_element()
                    })
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .disabled(!can_confirm)
                    .on_click(move |_, _, cx| {
                        let _ = sync_parent.update(cx, |this, cx| this.confirm_base(cx));
                    }),
            );

        ModalFrame::new(title)
            .width(px(560.))
            .flush_scroll()
            .actions_divider()
            .closable(!pending)
            .child(div().p(px(24.)).border_b_1().border_color(t.surface_5).line_height(px(18.)).text_color(t.base).child(description))
            .child(crate::ui::with_scrollbar(
                div()
                    .id("sync-source-list")
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .h(px(400.))
                    .overflow_y_scroll()
                    .bg(t.surface_2)
                    .px(px(24.))
                    .py(px(16.))
                    .child(div().flex_none().child(InputFrame::new(&self.search).icon("search")))
                    .child(body),
                "sync-source-list-scrollbar",
                None,
                crate::ui::ScrollbarStyle::Native,
                window,
                cx,
            ))
            .actions(actions)
            .into_any_element()
    }
}
