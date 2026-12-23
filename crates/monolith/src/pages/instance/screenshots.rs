//! Screenshots tab: a minimal empty state that opens the screenshots folder.
use gpui::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px};

use crate::ui::{Button, ButtonKind, ButtonSize};

pub struct ScreenshotsTab {
    id: String,
}

impl ScreenshotsTab {
    pub fn new(id: String, _cx: &mut Context<Self>) -> Self {
        Self { id }
    }
}

impl Render for ScreenshotsTab {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.id.clone();
        div().w_full().pt(px(24.)).child(super::empty_state(
            "image",
            "Screenshots",
            "Screenshots you take in game are saved to this instance's screenshots folder.",
            vec![
                Button::new("screenshots-open-folder")
                    .label("Open folder")
                    .icon("folder-open")
                    .kind(ButtonKind::Outlined(None))
                    .size(ButtonSize::Lg)
                    .on_click(move |_, _, _| {
                        let id = id.clone();
                        let _ = crate::backend::run(async move {
                            let path = theseus::instance::get_full_path(&id).await?.join("screenshots");
                            std::fs::create_dir_all(&path)?;
                            open::that_detached(path)?;
                            Ok(())
                        });
                    })
                    .into_any_element(),
            ],
            cx,
        ))
    }
}
