//! The right sidebar (`app/shell/sidebar`): checklist, Minecraft accounts, and friends.
//! Pages such as Browse and Project replace the default content with their own.

use gpui::{
    AnyElement, App, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, linear_color_stop,
    linear_gradient, prelude::FluentBuilder as _, px,
};

use super::{Shell, sidebar_width};
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{Button, ButtonColor, ButtonKind, icon_sized};

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let t = sidebar_theme(cx.theme());
    let (bottom, top) = t.sidebar_gradient;
    let page_sidebar = shell.page.sidebar(window, cx);
    let friends = crate::pages::friends::friends_list_for(shell.store.clone(), cx);
    let onboarding = shell.store.read(cx).onboarding.clone();
    let on_library = *shell.router.current() == crate::router::Route::Home;
    let checklist = onboarding
        .as_ref()
        .filter(|c| c.show_checklist)
        .map(|checklist| checklist_card(checklist, on_library, &t, window, cx));
    let store = shell.store.read(cx);
    let mc_signed_in = !store.mc_accounts.is_empty();
    let modrinth_signed_in = store.modrinth.is_some();

    let mut content: Vec<AnyElement> = checklist.into_iter().collect();
    match page_sidebar {
        Some(page) => content.push(page),
        None => {
            let show_accounts = onboarding.as_ref().is_none_or(|c| c.has_logged_into_minecraft) || mc_signed_in;
            let show_friends = modrinth_signed_in || onboarding.as_ref().is_none_or(|c| !c.show_checklist);
            let mut default = div().flex().flex_col().pb(px(8.)).pt(px(4.));
            if show_accounts {
                default = default
                    .child(section(&fl!("app-sidebar-playing-as"), super::super::pages::accounts::accounts_card(store, &t, cx), &t))
                    .child(sidebar_divider(&t));
            }
            if show_friends {
                default = default
                    .child(div().px(px(16.)).py(px(8.)).child(friends))
                    .child(sidebar_divider(&t));
            }
            content.push(default.into_any_element());
        }
    }

    let sidebar = div()
        .id("app-sidebar")
        .flex_none()
        .w(sidebar_width())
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
        );
    crate::ui::with_scrollbar(sidebar, "app-sidebar-scrollbar", None, crate::ui::ScrollbarStyle::Overlay, window, cx)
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
                .child(div().min_w_0().truncate().child(SharedString::from(title.to_string()))),
        )
        .child(body)
}

fn sidebar_divider(t: &Theme) -> impl IntoElement {
    div().mx(px(16.)).my(px(8.)).h(px(1.)).bg(t.surface_5)
}

/// The checklist's `Accordion`: open on Home, collapsed elsewhere, and toggled by its header.
#[derive(Clone, Copy)]
struct ChecklistAccordion {
    open: bool,
    on_library: bool,
}

/// `Collapsible`'s default duration, also the chevron's `duration-300`.
const ACCORDION: std::time::Duration = std::time::Duration::from_millis(300);

fn checklist_card(
    checklist: &theseus::prelude::OnboardingChecklist,
    on_library: bool,
    t: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = window.use_keyed_state("checklist-accordion", cx, move |_, _| ChecklistAccordion { open: on_library, on_library });
    state.update(cx, |s, _| {
        if s.on_library != on_library {
            *s = ChecklistAccordion { open: on_library, on_library };
        }
    });
    let open = state.read(cx).open;
    // `rotate-180` with `transition-transform duration-300`.
    let turn = crate::ui::anim::track("checklist-chevron", open, ACCORDION, window, cx);
    turn.tick(ACCORDION, std::time::Duration::ZERO, window);
    let angle = turn.eased(ACCORDION, std::time::Duration::ZERO, crate::ui::anim::tw_ease) * std::f32::consts::PI;
    // The header's bottom corners round 300ms after closing (`collapsedCornersVisible`).
    let corners = !open && turn.settled(ACCORDION, std::time::Duration::ZERO);
    let steps: [(String, bool, fn(&mut Window, &mut App)); 3] = [
        (fl!("onboarding-checklist-create-instance"), checklist.has_created_instance, |w, cx| crate::pages::create_instance::open(w, cx)),
        (fl!("onboarding-checklist-login-minecraft"), checklist.has_logged_into_minecraft, |w, cx| crate::pages::accounts::minecraft_sign_in(w, cx)),
        (fl!("onboarding-checklist-login-modrinth"), checklist.has_logged_into_modrinth, |w, cx| crate::pages::accounts::modrinth_sign_in(w, cx)),
    ];
    let row_shadow = vec![gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.12)).blur_radius(px(0.5))];
    let body = div()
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
                        .child(icon_sized("radio-button", px(20.), t.base).flex_none())
                })
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(20.))
                        .when(complete, |el| el.text_color(t.secondary).line_through())
                        .child(label),
                )
        }));
    let header_hover = crate::theme::brightness(t.sidebar_button, 1.1);
    let header = div()
        .id("checklist-header")
        .flex()
        .items_center()
        .justify_between()
        .p(px(12.))
        .rounded_t(px(16.))
        .when(corners, |el| el.rounded_b(px(16.)))
        .border_1()
        .border_color(t.button_border)
        .bg(t.sidebar_button)
        .text_color(t.contrast)
        .cursor_pointer()
        .hover(move |s| s.bg(header_hover))
        .on_click(move |_, _, cx| {
            state.update(cx, |s, cx| {
                s.open = !s.open;
                cx.notify();
            })
        })
        .child(div().font_weight(FontWeight::SEMIBOLD).line_height(px(24.)).child(fl!("onboarding-checklist-title")))
        .child(
            icon_sized("dropdown", px(20.), t.contrast)
                .with_transformation(gpui::Transformation::rotate(gpui::radians(angle))),
        );
    div()
        .border_b_1()
        .border_color(t.sidebar_border)
        .px(px(12.))
        .py(px(16.))
        .child(header)
        .child(crate::ui::anim::collapsible("checklist-body", open, ACCORDION, body, window, cx))
        .into_any_element()
}

#[allow(dead_code)]
fn sign_in_button(t: &Theme) -> Button {
    let _ = t;
    Button::new("sign-in").label(fl!("app-instance-share-sign-in-button")).icon("log-in").kind(ButtonKind::Colored(ButtonColor::Brand))
}
