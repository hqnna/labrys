//! Minecraft (Microsoft) and Modrinth account flows.

use gpui::{App, FontWeight, IntoElement, ParentElement, Styled, Window, div, px};

use crate::store::Store;
use crate::theme::Theme;
use crate::ui::{Button, ButtonColor, ButtonKind};

pub fn minecraft_sign_in(_window: &mut Window, _cx: &mut App) {}

pub fn modrinth_sign_in(_window: &mut Window, _cx: &mut App) {}

/// The sidebar's "Playing as" card (`accounts-card.vue`).
pub fn accounts_card(store: &Store, t: &Theme, _cx: &App) -> impl IntoElement {
    match store.active_account() {
        None => div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_4)
            .child(div().text_color(t.base).child("Not signed in"))
            .child(
                Button::new("mc-sign-in")
                    .label("Sign in to Minecraft")
                    .icon("log-in")
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .on_click(|_, window, cx| minecraft_sign_in(window, cx)),
            ),
        Some(account) => div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_4)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .child(account.offline_profile.name.clone()),
                    )
                    .child(div().text_size(px(12.)).text_color(t.secondary).child("Minecraft account")),
            ),
    }
}
