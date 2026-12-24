//! Pages not ported yet, plus the shared confirm modal.

use gpui::{
    App, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, px,
};

use super::Crumb;
use crate::router::Route;
use crate::theme::ActiveTheme as _;
use crate::ui::{Button, ButtonColor, ButtonKind, ModalFrame, close_modal, heading};

pub struct PlaceholderPage {
    pub route: Route,
}

impl PlaceholderPage {
    pub fn new(route: Route) -> Self {
        Self { route }
    }

    fn title(&self) -> String {
        match self.route {
            Route::Home => fl!("app-nav-home").to_string(),
            Route::Browse { .. } => fl!("label-discover-content").to_string(),
            Route::Project { .. } => fl!("label-project").to_string(),
            Route::Instance { .. } => fl!("app-screenshots-group-instance").to_string(),
            Route::Skins => fl!("monolith-placeholder-skins").to_string(),
            Route::Screenshots => fl!("app-nav-screenshots").to_string(),
            Route::User { .. } => fl!("servers-audit-log-column-user").to_string(),
        }
    }

    pub fn breadcrumbs(&self) -> Vec<Crumb> {
        vec![Crumb::new(self.title())]
    }
}

impl Render for PlaceholderPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().p(px(24.)).child(heading(self.title(), cx))
    }
}

/// A confirmation dialog with Cancel and a red confirm button.
pub struct ConfirmModal {
    pub title: SharedString,
    pub body: SharedString,
    pub confirm: SharedString,
    pub on_confirm: Box<dyn Fn(&mut Window, &mut App)>,
}

impl Render for ConfirmModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        ModalFrame::new(self.title.clone())
            .width(px(560.))
            .child(div().text_color(t.base).child(self.body.clone()))
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(Button::new("confirm-cancel").label(fl!("button-cancel")).icon("x").on_click(|_, _, cx| close_modal(cx)))
                    .child(
                        Button::new("confirm-ok")
                            .label(self.confirm.clone())
                            .icon("trash")
                            .kind(ButtonKind::Colored(ButtonColor::Red))
                            .on_click(cx.listener(|this, _, window, cx| {
                                close_modal(cx);
                                (this.on_confirm)(window, cx);
                            })),
                    ),
            )
    }
}
