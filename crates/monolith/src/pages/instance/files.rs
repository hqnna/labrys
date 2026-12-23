//! Files tab: a minimal empty state that opens the instance folder.
use gpui::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px};

use crate::ui::{Button, ButtonKind, ButtonSize};

pub struct FilesTab {
    id: String,
}

impl FilesTab {
    pub fn new(id: String, _cx: &mut Context<Self>) -> Self {
        Self { id }
    }
}

impl Render for FilesTab {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.id.clone();
        div().w_full().pt(px(24.)).child(super::empty_state(
            "folder-open",
            "Instance files",
            "Browse this instance's files in your file manager.",
            vec![
                Button::new("files-open-folder")
                    .label("Open folder")
                    .icon("folder-open")
                    .kind(ButtonKind::Outlined(None))
                    .size(ButtonSize::Lg)
                    .on_click(move |_, _, _| crate::pages::home::open_instance_folder(&id))
                    .into_any_element(),
            ],
            cx,
        ))
    }
}
