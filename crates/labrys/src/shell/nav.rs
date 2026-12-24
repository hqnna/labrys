//! The left navigation rail (`App.vue` `.app-grid-navbar` + `QuickInstanceSwitcher.vue`).

use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::{NAV_WIDTH, Shell, TITLE_BAR_HEIGHT, navigate};
use crate::router::{InstanceTab, Route};
use crate::theme::ActiveTheme as _;
use crate::ui::{Avatar, AvatarSource, Side, TooltipExt as _, icon_sized};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Active {
    No,
    Yes,
    /// A related page is open, e.g. a project reached from Discover.
    Subpage,
}

fn nav_button(
    id: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    active: Active,
    content: AnyElement,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
    let t = cx.theme();
    let tooltip: SharedString = tooltip.into();
    let id: SharedString = id.into();
    div()
        .id(ElementId::Name(id.clone()))
        // Callers that style icons on hover set the same group name again.
        .group(id.clone())
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(48.))
        .rounded_full()
        .cursor_pointer()
        .when(active == Active::Subpage, |el| el.bg(t.surface_4))
        .hover(|s| s.bg(t.surface_4))
        .child(ActiveFill { id: id.clone(), active: active == Active::Yes })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when(!tooltip.is_empty(), |el| el.tooltip_on(Side::Right, tooltip))
        .child(content)
}

/// `.router-link-active::before`: the selected fill grows from `scale(.4)` and fades in over
/// 0.25s `--ease-out-expo`, and shrinks back out when the route changes. The hover fill paints
/// over it.
#[derive(IntoElement)]
struct ActiveFill {
    id: SharedString,
    active: bool,
}

impl gpui::RenderOnce for ActiveFill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let duration = std::time::Duration::from_millis(250);
        let presence = crate::ui::anim::track((ElementId::Name(self.id.clone()), "active"), self.active, duration, window, cx);
        presence.tick(duration, std::time::Duration::ZERO, window);
        let v = presence.eased(duration, std::time::Duration::ZERO, crate::ui::anim::ease_out_expo);
        let size = px(48. * crate::ui::anim::lerp(0.4, 1., v));
        div()
            .absolute()
            .size(px(48.))
            .flex()
            .items_center()
            .justify_center()
            .when(v > 0., |el| {
                el.child(
                    div()
                        .size(size)
                        .rounded_full()
                        .bg(cx.theme().button_bg_selected)
                        .opacity(v)
                        .group_hover(self.id, |s| s.opacity(0.)),
                )
            })
    }
}

fn nav_icon(name: &str, active: Active, group: &str, cx: &App) -> AnyElement {
    let t = cx.theme();
    let color = match active {
        Active::Yes => t.button_text_selected,
        Active::Subpage => t.contrast,
        Active::No => t.base,
    };
    let hover = if active == Active::Yes { color } else { t.contrast };
    icon_sized(name, px(24.), color)
        .group_hover(group.to_string(), move |s| s.text_color(hover))
        .into_any_element()
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let t = cx.theme().clone();
    let route = shell.router.current().clone();
    let show_screenshots = crate::pages::screenshots::rail_visible(cx);
    let store = shell.store.read(cx);
    let show_skins = store.settings.as_ref().is_none_or(|s| s.show_skin_selector_in_sidebar);

    let home = if route == Route::Home { Active::Yes } else { Active::No };
    let discover = match &route {
        Route::Browse { instance: None, .. } => Active::Yes,
        Route::Project { instance: None, .. } => Active::Subpage,
        _ => Active::No,
    };
    let skins = if route == Route::Skins { Active::Yes } else { Active::No };
    let screenshots = if route == Route::Screenshots { Active::Yes } else { Active::No };

    let mut top: Vec<AnyElement> = vec![
        nav_button("nav-home", fl!("app-nav-home"), home, div().ml(px(2.)).child(nav_icon("play", home, "nav-home", cx)).into_any_element(), cx)
            .group("nav-home")
            .on_click(|_, _, cx| navigate(Route::Home, cx))
            .into_any_element(),
        nav_button("nav-discover", fl!("label-discover-content"), discover, nav_icon("compass", discover, "nav-discover", cx), cx)
            .group("nav-discover")
            .on_click(|_, _, cx| navigate(Route::browse("modpack"), cx))
            .into_any_element(),
    ];
    if show_skins {
        top.push(
            nav_button("nav-skins", fl!("app-skins-title"), skins, nav_icon("shirt", skins, "nav-skins", cx), cx)
                .group("nav-skins")
                .on_click(|_, _, cx| navigate(Route::Skins, cx))
                .into_any_element(),
        );
    }
    if show_screenshots {
        top.push(
            nav_button("nav-screenshots", fl!("app-nav-screenshots"), screenshots, nav_icon("image", screenshots, "nav-screenshots", cx), cx)
                .group("nav-screenshots")
                .on_click(|_, _, cx| navigate(Route::Screenshots, cx))
                .into_any_element(),
        );
    }

    // Most recently used first: max(created, last_played), then by name.
    let mut instances: Vec<_> = store.instances.iter().collect();
    instances.sort_by(|a, b| {
        let key = |i: &&theseus::prelude::InstanceMetadata| {
            i.instance.last_played.unwrap_or(i.instance.created).max(i.instance.created)
        };
        key(b).cmp(&key(a)).then_with(|| a.instance.name.cmp(&b.instance.name))
    });
    let rail_height = window.viewport_size().height - TITLE_BAR_HEIGHT - px(8.);
    let fixed = px(52.) * (top.len() as f32 + 3.) + px(17.) * 2. + px(4.);
    let fit = ((rail_height - fixed) / px(52.)).floor().max(0.) as usize;
    let quick: Vec<AnyElement> = instances
        .into_iter()
        .take(fit)
        .map(|meta| {
            let id = meta.instance.id.clone();
            let active = match &route {
                Route::Instance { id: current, .. } if *current == id => Active::Yes,
                Route::Browse { instance: Some(i), .. } | Route::Project { instance: Some(i), .. }
                    if *i == id =>
                {
                    Active::Subpage
                }
                _ => Active::No,
            };
            let installing = store.active_job(&id).is_some();
            let nav_id = id.clone();
            nav_button(SharedString::from(format!("quick-{id}")), meta.instance.name.clone(), active,
                div()
                    .relative()
                    .child(
                        div()
                            .when(installing, |el| el.opacity(0.25))
                            .child(
                                Avatar::new(AvatarSource::from_icon(meta.instance.icon_path.as_deref()), px(28.))
                                    .radius(px(4.7))
                                    .tint_by(id.clone()),
                            ),
                    )
                    .when(installing, |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(crate::ui::spinner(SharedString::from(format!("quick-spin-{id}")), px(16.), t.contrast)),
                        )
                    })
                    .into_any_element(),
                cx,
            )
            .on_click(move |_, _, cx| navigate(Route::Instance { id: nav_id.clone(), tab: InstanceTab::Content }, cx))
            // `openContextMenu`: the instance menu, whose Play launches like the library cards.
            .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                let items = crate::pages::home::instance_menu(&id, cx);
                crate::ui::open_menu(event.position, gpui::Anchor::TopLeft, items, cx)
            })
            .into_any_element()
        })
        .collect();

    let line = || div().w(px(32.)).h(px(1.)).bg(t.surface_5);
    let signed_in = store.modrinth.is_some();
    let has_accounts = !store.mr_accounts.is_empty();
    let menu_open = crate::ui::overlay(cx).read(cx).menu.is_some();

    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(NAV_WIDTH)
        .h_full()
        .px(px(8.))
        .pb(px(8.))
        .gap(px(4.))
        .bg(t.surface_3)
        .children(top)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(px(4.))
                .when(!quick.is_empty(), |el| {
                    el.child(div().h(px(17.)).flex().items_center().justify_center().child(line()))
                })
                .children(quick)
                .child(div().flex().justify_center().py(px(8.)).child(line()))
                .child(
                    nav_button("nav-create", fl!("app-nav-create-new-instance"), Active::No, nav_icon("plus", Active::No, "nav-create", cx), cx)
                        .group("nav-create")
                        .on_click(|_, window, cx| crate::pages::create_instance::open(window, cx)),
                ),
        )
        .child(
            nav_button("nav-settings", fl!("app-library-instance-action-settings"), Active::No, nav_icon("settings", Active::No, "nav-settings", cx), cx)
                .group("nav-settings")
                .on_click(|_, window, cx| crate::pages::settings::open(window, cx)),
        )
        .child(
            nav_button(
                "nav-account",
                // The menu opens over where the tooltip would be.
                &if menu_open {
                    String::new()
                } else if signed_in {
                    fl!("app-nav-modrinth-account")
                } else {
                    fl!("app-nav-sign-in-to-modrinth-account")
                },
                Active::No,
                match crate::pages::accounts::modrinth_avatar(store) {
                    Some(avatar) => avatar.into_any_element(),
                    None => icon_sized("log-in", px(24.), t.brand).into_any_element(),
                },
                cx,
            )
            .relative()
            .child(crate::pages::accounts::track_modrinth_button())
            .on_click(move |_, window, cx| {
                if has_accounts {
                    crate::pages::accounts::modrinth_account_menu(cx);
                } else {
                    crate::pages::accounts::modrinth_sign_in(window, cx);
                }
            }),
        )
}
