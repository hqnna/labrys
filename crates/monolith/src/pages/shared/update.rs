//! The owner's "Update available" review (`SharedInstanceUpdateModal.vue` for `role === 'owner'`,
//! around `ContentDiffModal.vue`): the changes pushed from another installation, then Update.
//! Owners never get the unknown-files warning or the Report button, so only that branch is ported.

use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, IntoElement, ParentElement, Render, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use theseus::instance::{SharedInstanceUpdateDiff, SharedInstanceUpdateDiffType as DiffType, SharedInstanceUpdatePreview};

use crate::theme::ActiveTheme as _;
use crate::ui::{Admonition, AdmonitionKind, Button, ButtonColor, ButtonKind, ModalFrame, close_modal, icon_sized, open_modal};

pub struct UpdateModal {
    diffs: Vec<SharedInstanceUpdateDiff>,
    config_expanded: bool,
    on_confirm: Rc<dyn Fn(&mut App)>,
}

/// `show(instance, preview, …)`: `on_confirm` runs after Update closes the modal.
pub fn open(preview: SharedInstanceUpdatePreview, on_confirm: impl Fn(&mut App) + 'static, cx: &mut App) {
    // The original drops unhashed external "updated" rows ("TEMP" until hashing moves to the backend).
    let diffs = preview
        .diffs
        .into_iter()
        .filter(|d| !(matches!(d.type_, DiffType::Updated) && d.project_id.is_none() && d.file_name.is_some()))
        .collect();
    open_modal(cx.new(|_| UpdateModal { diffs, config_expanded: false, on_confirm: Rc::new(on_confirm) }), cx);
}

impl Render for UpdateModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let count = |f: fn(&SharedInstanceUpdateDiff) -> bool| self.diffs.iter().filter(|d| f(d)).count();
        let updated = count(|d| matches!(d.type_, DiffType::Updated));
        let added = count(|d| matches!(d.type_, DiffType::Added));
        let removed = count(|d| matches!(d.type_, DiffType::Removed) && !d.disabled);
        let removed_disabled = count(|d| matches!(d.type_, DiffType::Removed) && d.disabled);
        let config_files: usize = self
            .diffs
            .iter()
            .filter(|d| matches!(d.type_, DiffType::ConfigFilesUpdated))
            .map(|d| d.config_file_count.unwrap_or(0))
            .sum();
        let stat = |icon: &str, label: String| {
            div().flex().items_center().gap(px(4.)).child(icon_sized(icon, px(16.), t.base)).child(label)
        };
        let summary = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .text_color(t.base)
            .when(updated > 0, |el| el.child(stat("refresh-cw", format!("{updated} updated"))))
            .when(added > 0, |el| el.child(stat("plus", format!("{added} added"))))
            .when(removed > 0, |el| el.child(stat("minus", format!("{removed} removed"))))
            .when(removed_disabled > 0, |el| el.child(stat("minus", format!("{removed_disabled} removed (disabled)"))))
            .when(config_files > 0, |el| {
                el.child(stat(
                    "file-cog",
                    format!("{config_files} {}", if config_files == 1 { "config file" } else { "config files" }),
                ))
            });
        let header = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(16.))
            .child(
                Admonition::new(AdmonitionKind::Info).header("Pushed from another installation").child(
                    "These changes were pushed from another Monolith installation. Unpushed changes to shared content on this installation will be replaced.",
                ),
            )
            .when(!self.diffs.is_empty(), |el| el.child(summary));
        let list = super::publish::diff_list(&self.diffs, self.config_expanded, |this: &mut Self| &mut this.config_expanded, cx);
        ModalFrame::new("Update available")
            .width(px(544.))
            .flush_scroll()
            .child(div().flex().flex_col().child(header).child(list))
            .actions(
                div().flex().justify_end().gap(px(8.)).pt(px(16.)).child(
                    Button::new("owner-update-cancel")
                        .label("Cancel")
                        .icon("x")
                        .kind(ButtonKind::Outlined(None))
                        .on_click(|_, _, cx| close_modal(cx)),
                )
                .child(
                    Button::new("owner-update-confirm")
                        .label("Update")
                        .icon("download")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let on_confirm = this.on_confirm.clone();
                            close_modal(cx);
                            on_confirm(cx);
                        })),
                ),
            )
    }
}
