//! `SharedInstanceUpdateModal.vue` around `ContentDiffModal.vue`: the owner's "Update available"
//! review of changes pushed from another installation, and the member's "Update to play" shown
//! before launching an instance whose manager pushed an update. Members also get the Report
//! button and the unknown-files warning for added files that aren't on Modrinth.
//!
//! The original offers "Sandbox and install" here only behind the `sandbox_install_ctas` feature
//! flag (off by default), so only the "Install anyway" / "Don't install" branch is ported.

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Context, FontWeight, IntoElement, ParentElement, Render, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use theseus::instance::{SharedInstanceUpdateDiff, SharedInstanceUpdateDiffType as DiffType, SharedInstanceUpdatePreview};

use crate::theme::ActiveTheme as _;
use crate::ui::{Admonition, AdmonitionKind, Button, ButtonColor, ButtonKind, ModalFrame, close_modal, icon_sized, open_modal};

/// Who is reviewing the update (`isOwner`).
pub enum Reviewer {
    Owner,
    /// `instance.name` for the description, and the Report button's action.
    Member { name: String, on_report: Rc<dyn Fn(&mut App)> },
}

pub struct UpdateModal {
    diffs: Vec<SharedInstanceUpdateDiff>,
    reviewer: Reviewer,
    config_expanded: bool,
    on_confirm: Rc<dyn Fn(&mut App)>,
}

/// `show(instance, preview, …)`: `on_confirm` runs after Update closes the modal.
pub fn open(
    preview: SharedInstanceUpdatePreview,
    reviewer: Reviewer,
    on_confirm: impl Fn(&mut App) + 'static,
    cx: &mut App,
) {
    // The original drops unhashed external "updated" rows ("TEMP" until hashing moves to the backend).
    let diffs = preview
        .diffs
        .into_iter()
        .filter(|d| !(matches!(d.type_, DiffType::Updated) && d.project_id.is_none() && d.file_name.is_some()))
        .collect();
    open_modal(
        cx.new(|_| UpdateModal { diffs, reviewer, config_expanded: false, on_confirm: Rc::new(on_confirm) }),
        cx,
    );
}

impl UpdateModal {
    fn confirm(&mut self, cx: &mut Context<Self>) {
        let on_confirm = self.on_confirm.clone();
        close_modal(cx);
        on_confirm(cx);
    }

    /// "An update is required to play **name**. …", wrapping like inline text.
    fn member_description(name: &str) -> AnyElement {
        let words = |text: &str| -> Vec<String> {
            text.split_inclusive(' ').map(|word| word.replace(' ', "\u{a0}")).collect()
        };
        div()
            .flex()
            .flex_wrap()
            .children(words(&fl!("monolith-shared-update-an-update-is-required-to-play")))
            .children(words(name).into_iter().map(|word| div().font_weight(FontWeight::MEDIUM).child(word)))
            .children(words(". Please update to the latest version to launch the game."))
            .into_any_element()
    }
}

impl Render for UpdateModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let member = match &self.reviewer {
            Reviewer::Owner => None,
            Reviewer::Member { name, on_report } => Some((name.clone(), on_report.clone())),
        };
        let show_external = member.is_some();
        let has_external = show_external && self.diffs.iter().any(super::publish::is_external);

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
            .when(updated > 0, |el| el.child(stat("refresh-cw", fl!("content-diff-modal-updated-count", count = updated))))
            .when(added > 0, |el| el.child(stat("plus", fl!("content-diff-modal-added-count", count = added))))
            .when(removed > 0, |el| el.child(stat("minus", fl!("content-diff-modal-removed-count", count = removed))))
            .when(removed_disabled > 0, |el| el.child(stat("minus", fl!("content-diff-modal-removed-disabled-count", count = removed_disabled))))
            .when(config_files > 0, |el| {
                el.child(stat(
                    "file-cog",
                    fl!("content-diff-modal-config-file-count", count = config_files),
                ))
            });

        let description = match &member {
            Some((name, _)) => Self::member_description(name),
            None => div()
                .child(
                    fl!("app-modal-update-to-play-owner-description"),
                )
                .into_any_element(),
        };
        let mut header = div().flex().flex_col().gap(px(16.));
        header = if has_external {
            header.px(px(24.)).py(px(16.)).child(div().text_color(t.base).child(description)).child(
                Admonition::new(AdmonitionKind::Warning).header(fl!("app-modal-install-to-play-unknown-files-warning")).child(
                    fl!("app-modal-update-to-play-shared-instance-unknown-files-description"),
                ),
            )
        } else {
            header.p(px(16.)).child(
                Admonition::new(AdmonitionKind::Info)
                    .header(if member.is_some() { fl!("app-modal-update-to-play-update-required") } else { fl!("app-modal-update-to-play-owner-admonition-header") })
                    .child(description),
            )
        };
        let header = header.when(!self.diffs.is_empty(), |el| el.child(summary));
        let list = super::publish::diff_list(
            &self.diffs,
            show_external,
            self.config_expanded,
            |this: &mut Self| &mut this.config_expanded,
            cx,
        );

        let report = member.as_ref().map(|(_, on_report)| {
            let on_report = on_report.clone();
            Button::new("update-report")
                .label(fl!("button-report"))
                .icon("report")
                .kind(ButtonKind::Quiet(Some(ButtonColor::Red)))
                .on_click(move |_, _, cx| on_report(cx))
        });
        let actions = if has_external {
            div()
                .flex()
                .flex_col()
                .gap(px(24.))
                .p(px(8.))
                .child(div().text_color(t.base).child(fl!("app-modal-install-to-play-reviewed-files")))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(px(8.))
                        .child(div().children(report))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(
                                    Button::new("update-install-anyway")
                                        .label(fl!("app-modal-install-to-play-install-anyway"))
                                        .kind(ButtonKind::Quiet(Some(ButtonColor::Orange)))
                                        .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                                )
                                .child(
                                    Button::new("update-dont-install")
                                        .label(fl!("app-modal-install-to-play-external-files-dont-install"))
                                        .icon("ban")
                                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                                        .on_click(|_, _, cx| close_modal(cx)),
                                ),
                        ),
                )
        } else {
            div()
                .flex()
                .justify_between()
                .gap(px(8.))
                .pt(px(16.))
                .child(div().children(report))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            Button::new("update-cancel")
                                .label(fl!("button-cancel"))
                                .icon("x")
                                .kind(ButtonKind::Outlined(None))
                                .on_click(|_, _, cx| close_modal(cx)),
                        )
                        .child(
                            Button::new("update-confirm")
                                .label(fl!("button-update"))
                                .icon("download")
                                .kind(ButtonKind::Colored(ButtonColor::Brand))
                                .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                        ),
                )
        };
        ModalFrame::new(if member.is_some() { fl!("app-modal-update-to-play-header") } else { fl!("app-modal-update-to-play-owner-header") })
            .width(px(544.))
            .flush_scroll()
            .child(div().flex().flex_col().child(header).child(list))
            .actions(actions)
    }
}
