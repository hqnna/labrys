//! `command-history-modal.vue`: edit the synced `command_history.txt` in a code editor.

use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px,
};

use crate::theme::ActiveTheme as _;
use crate::ui::{
    Button, ButtonColor, ButtonKind, ModalFrame, TextArea, TextAreaEvent, close_modal, icon_sized, open_modal, spinner,
};

/// `show`: loads the history first and only opens the editor once it's read.
pub fn open(cx: &mut App) {
    let task = crate::backend::run(theseus::instance::get_command_history());
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(history) => {
                let modal = cx.new(|cx| CommandHistoryModal::new(history, cx));
                open_modal(modal, cx);
            }
            Err(error) => crate::ui::notify_error(cx, &error),
        })
    })
    .detach();
}

pub struct CommandHistoryModal {
    editor: Entity<TextArea>,
    saving: bool,
}

impl CommandHistoryModal {
    fn new(history: String, cx: &mut Context<Self>) -> Self {
        let t = cx.theme().clone();
        let editor = cx.new(|cx| {
            let mut area = TextArea::new("", cx).code().editor_colors(t.surface_1, t.surface_2_5, t.surface_1_5);
            area.set_text(history, cx);
            area
        });
        cx.subscribe(&editor, |this, _, event: &TextAreaEvent, cx| {
            if matches!(event, TextAreaEvent::Save) {
                this.save(cx);
            }
        })
        .detach();
        Self { editor, saving: false }
    }

    /// `saveCommandHistory`.
    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        cx.notify();
        let contents = self.editor.read(cx).text().to_string();
        let task = crate::backend::run(async move { theseus::instance::set_command_history(&contents).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(_) => close_modal(cx),
                    Err(error) => crate::ui::notify_error(cx, &error),
                }
                cx.notify();
            })
        })
        .detach();
    }
}

impl Render for CommandHistoryModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let saving = self.saving;
        let actions = div()
            .flex()
            .justify_end()
            .gap(px(8.))
            .child(
                Button::new("command-history-cancel")
                    .label(fl!("app-java-detection-cancel"))
                    .icon("x")
                    .kind(ButtonKind::Outlined(None))
                    .on_click(|_, _, cx| close_modal(cx)),
            )
            .child(
                Button::new("command-history-save")
                    .label(fl!("button-save"))
                    .custom(if saving {
                        spinner("command-history-saving", px(20.), t.accent_contrast).into_any_element()
                    } else {
                        icon_sized("save", px(20.), t.accent_contrast).into_any_element()
                    })
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .disabled(saving)
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            );
        ModalFrame::new(fl!("app-settings-synced-options-command-history-editor-title"))
            .width(px(700.))
            .flush_scroll()
            .actions_divider()
            .closable(!saving)
            .child(div().h(px(420.)).bg(t.surface_2).text_size(px(14.)).child(self.editor.clone()))
            .actions(actions)
    }
}
