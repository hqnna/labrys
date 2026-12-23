//! The right sidebar (`app/shell/sidebar`): checklist, Minecraft accounts, and friends.
//! Pages such as Browse and Project replace the default content with their own.

use gpui::{
    AnyElement, App, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, linear_color_stop,
    linear_gradient, prelude::FluentBuilder as _, px,
};

use super::{SIDEBAR_WIDTH, Shell};
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{Button, ButtonColor, ButtonKind, icon_sized};

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let t = sidebar_theme(cx.theme());
    let (bottom, top) = t.sidebar_gradient;
    let page_sidebar = shell.page.sidebar(window, cx);
    let store = shell.store.read(cx);
    let onboarding = store.onboarding.clone();
    let mc_signed_in = !store.mc_accounts.is_empty();
    let modrinth_signed_in = store.modrinth.is_some();

    let mut content: Vec<AnyElement> = Vec::new();
    if let Some(checklist) = onboarding.as_ref().filter(|c| c.show_checklist) {
        content.push(checklist_card(checklist, &t).into_any_element());
    }
    match page_sidebar {
        Some(page) => content.push(page),
        None => {
            let show_accounts = onboarding.as_ref().is_none_or(|c| c.has_logged_into_minecraft) || mc_signed_in;
            let show_friends = modrinth_signed_in || onboarding.as_ref().is_none_or(|c| !c.show_checklist);
            let mut default = div().flex().flex_col().pb(px(8.)).pt(px(4.));
            if show_accounts {
                default = default
                    .child(section("Playing as", super::super::pages::accounts::accounts_card(store, &t, cx), &t))
                    .child(sidebar_divider(&t));
            }
            if show_friends {
                default = default
                    .child(section("Friends", friends(modrinth_signed_in, &t), &t))
                    .child(sidebar_divider(&t));
            }
            content.push(default.into_any_element());
        }
    }

    div()
        .id("app-sidebar")
        .flex_none()
        .w(SIDEBAR_WIDTH)
        .h_full()
        .mt(px(1.))
        .border_l_1()
        .border_color(t.sidebar_border)
        .bg(linear_gradient(0., linear_color_stop(bottom, 0.), linear_color_stop(top, 1.)))
        .overflow_y_scroll()
        .child(
            gpui::div()
                .flex()
                .flex_col()
                .text_color(t.base)
                .children(content),
        )
}

/// Inside the sidebar, buttons and borders use the translucent brand-gradient tokens.
pub fn sidebar_theme(theme: &Theme) -> Theme {
    let mut t = theme.clone();
    t.surface_4 = t.sidebar_button;
    t.surface_5 = t.sidebar_border;
    t.divider = t.sidebar_border;
    t
}

fn section(title: &str, body: impl IntoElement, t: &Theme) -> impl IntoElement {
    div()
        .px(px(16.))
        .py(px(8.))
        .child(
            div()
                .h(px(24.))
                .mb(px(8.))
                .flex()
                .items_center()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.contrast)
                .child(SharedString::from(title.to_string())),
        )
        .child(body)
}

fn sidebar_divider(t: &Theme) -> impl IntoElement {
    div().mx(px(16.)).my(px(8.)).h(px(1.)).bg(t.surface_5)
}

fn checklist_card(checklist: &theseus::prelude::OnboardingChecklist, t: &Theme) -> impl IntoElement {
    let steps: [(&str, bool, fn(&mut Window, &mut App)); 3] = [
        ("Create first instance", checklist.has_created_instance, |w, cx| crate::pages::create_instance::open(w, cx)),
        ("Sign in to Minecraft", checklist.has_logged_into_minecraft, |w, cx| crate::pages::accounts::minecraft_sign_in(w, cx)),
        ("Sign in to Modrinth", checklist.has_logged_into_modrinth, |w, cx| crate::pages::accounts::modrinth_sign_in(w, cx)),
    ];
    let row_shadow = vec![gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.12)).blur_radius(px(0.5))];
    div()
        .border_b_1()
        .border_color(t.sidebar_border)
        .px(px(12.))
        .py(px(16.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .p(px(12.))
                .rounded_t(px(16.))
                .border_1()
                .border_color(t.button_border)
                .bg(t.sidebar_button)
                .text_color(t.contrast)
                .child(div().font_weight(FontWeight::SEMIBOLD).line_height(px(24.)).child("Getting started"))
                .child(icon_sized("chevron-up", px(20.), t.contrast)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(12.))
                .rounded_b(px(16.))
                .border_1()
                .border_t_0()
                .border_color(t.surface_5)
                .bg(t.sidebar_button)
                .children(steps.into_iter().enumerate().map(|(i, (label, complete, action))| {
                    div()
                        .id(("checklist-step", i))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(40.))
                        .px(px(16.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(t.button_border)
                        .bg(t.sidebar_button)
                        .shadow(row_shadow.clone())
                        .text_color(t.base)
                        .when(complete, |el| {
                            el.opacity(0.5).child(
                                div()
                                    .size(px(18.))
                                    .rounded_full()
                                    .bg(t.base)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_sized("check", px(12.), t.surface_1)),
                            )
                        })
                        .when(!complete, |el| {
                            el.cursor_pointer()
                                .hover(|s| s.bg(crate::theme::brightness(t.sidebar_button, 1.1)))
                                .on_click(move |_, window, cx| action(window, cx))
                                .child(icon_sized("radio-button", px(20.), t.base))
                        })
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .line_height(px(20.))
                                .when(complete, |el| el.text_color(t.secondary).line_through())
                                .child(label),
                        )
                })),
        )
}

fn friends(signed_in: bool, t: &Theme) -> impl IntoElement {
    let link = div()
        .id("friends-sign-in")
        .text_color(t.brand)
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .on_click(|_, window, cx| {
            if crate::shell::store(cx).read(cx).modrinth.is_none() {
                crate::pages::accounts::modrinth_sign_in(window, cx)
            }
        });
    div().text_size(px(14.)).text_color(t.base).child(if signed_in {
        div().flex().flex_wrap().gap_x(px(4.)).child(link.child("Add friends")).child("to see what they're playing!")
    } else {
        div()
            .flex()
            .flex_wrap()
            .gap_x(px(4.))
            .child(link.child("Sign in to a Modrinth account"))
            .child("to add friends and see what they're playing!")
    })
}

#[allow(dead_code)]
fn sign_in_button(t: &Theme) -> Button {
    let _ = t;
    Button::new("sign-in").label("Sign in").icon("log-in").kind(ButtonKind::Colored(ButtonColor::Brand))
}
