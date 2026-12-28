//! The Home page (`features/library/pages/library-page`): welcome screen, Jump in, Library.

use gpui::{
    AnyElement, App, AppContext as _, Context, Anchor, Entity, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, canvas, div, img, point, prelude::FluentBuilder as _, px,
};
use theseus::prelude::InstanceMetadata;

use crate::router::{InstanceTab, Route};
use crate::shell::navigate;
use crate::store::Store;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, InputAppearance, InputEvent,
    InputFrame, MenuItem, TextInput, TextSize as _, heading, icon_sized, loader_label,
    open_menu, time_ago,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortBy {
    Name,
    LastPlayed,
    DateCreated,
    DateModified,
    GameVersion,
}

impl SortBy {
    const ALL: [Self; 5] = [Self::Name, Self::LastPlayed, Self::DateCreated, Self::DateModified, Self::GameVersion];

    fn label(self) -> String {
        match self {
            Self::Name => fl!("app-library-sort-name"),
            Self::LastPlayed => fl!("app-library-sort-last-played"),
            Self::DateCreated => fl!("app-library-sort-date-created"),
            Self::DateModified => fl!("app-library-sort-date-modified"),
            Self::GameVersion => fl!("app-library-sort-game-version"),
        }
    }
}

pub struct HomePage {
    store: Entity<Store>,
    search: Entity<TextInput>,
    sort: SortBy,
    jump_in_open: bool,
    /// Holds keyboard focus on the welcome screen so its `N` shortcut receives keys.
    focus: gpui::FocusHandle,
}

impl HomePage {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let search = cx.new(|cx| TextInput::new("", cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        // WelcomeScreen: a bare `n` keypress outside of inputs opens the creation flow.
        cx.observe_keystrokes(|this, event, window, cx| {
            let key = &event.keystroke;
            let typing = window.focused(cx).is_some_and(|f| f != this.focus);
            if key.key != "n" || key.modifiers.modified() || typing {
                return;
            }
            let store = this.store.read(cx);
            let welcome = store.instances.is_empty()
                && !store.onboarding.as_ref().is_some_and(|c| c.has_created_instance);
            if welcome && crate::ui::overlay(cx).read(cx).modals.is_empty() {
                super::create_instance::open(window, cx);
            }
        })
        .detach();
        Self { store, search, sort: SortBy::LastPlayed, jump_in_open: true, focus: cx.focus_handle() }
    }

    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let kbd = |text: String| div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(20.))
            .min_w(px(20.))
            .px(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_4)
            .text_xs_tw()
            .text_color(t.base)
            .child(text);
        div()
            .flex()
            .flex_col()
            .size_full()
            .px(px(24.))
            .pb(px(24.))
            .pt(px(64.))
            .child(
                div().relative().flex().flex_1().items_center().justify_center().child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(24.))
                        .child(dot_pattern(px(-208.)))
                        .child(img("brand/labrys.svg").size(px(100.)))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(8.))
                                .child(heading(fl!("app-welcome-screen-title"), cx))
                                .child(div().text_base_tw().text_color(t.base).child(fl!("app-welcome-screen-description"))),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(16.))
                                .w(px(288.))
                                .child(
                                    Button::new("welcome-create")
                                        .label(fl!("app-welcome-screen-create-instance"))
                                        .icon("plus")
                                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                                        .size(ButtonSize::Lg)
                                        .on_click(|_, window, cx| super::create_instance::open(window, cx)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .text_sm_tw()
                                        .text_color(t.secondary)
                                        .children(
                                            crate::i18n::rich(&fl!("app-welcome-screen-quick-create-hint"))
                                                .into_iter()
                                                .map(|segment| match segment.tag {
                                                    Some(_) => kbd(segment.text).into_any_element(),
                                                    None => div().child(segment.text.trim().to_string()).into_any_element(),
                                                }),
                                        ),
                                ),
                        ),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .child(div().text_sm_tw().text_color(t.secondary).whitespace_nowrap().child(fl!("app-welcome-screen-import-prompt")))
                    .child(
                        Button::new("welcome-import")
                            .label(fl!("app-welcome-screen-import-from-launcher"))
                            .icon("import")
                            .size(ButtonSize::Lg)
                            .on_click(|_, window, cx| super::create_instance::open_import(window, cx)),
                    ),
            )
    }

    fn jump_in(&self, instances: &[InstanceMetadata], cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let store = self.store.read(cx);
        let mut recent: Vec<_> = instances.iter().collect();
        recent.sort_by_key(|i| std::cmp::Reverse(i.instance.last_played.unwrap_or(i.instance.created)));
        let rows: Vec<AnyElement> = recent
            .into_iter()
            .take(5)
            .map(|meta| {
                let id = meta.instance.id.clone();
                let running = store.is_running(&id);
                let installing = store.active_job(&id).is_some();
                let never_played = meta.instance.last_played.is_none();
                let route_id = id.clone();
                let menu_id = id.clone();
                let subtitle = format!(
                    "{} {}",
                    loader_label(meta.applied_content_set.loader.as_str()),
                    meta.applied_content_set.game_version
                );
                div()
                    .id(SharedString::from(format!("jump-{id}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(80.))
                    .p(px(12.))
                    .rounded(px(20.))
                    .bg(t.surface_3)
                    .border_1()
                    .when(never_played, |el| el.border_dashed().border_color(t.surface_5).bg(t.surface_2))
                    .when(!never_played, |el| el.border_color(t.surface_4))
                    .shadow(card_shadow())
                    .cursor_pointer()
                    .hover(|s| s.bg(crate::theme::brightness(t.surface_3, 1.1)))
                    .on_click(move |_, _, cx| {
                        navigate(Route::Instance { id: route_id.clone(), tab: InstanceTab::Content }, cx)
                    })
                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                        open_menu(event.position, Anchor::TopLeft, instance_menu(&menu_id, cx), cx)
                    })
                    .child(
                        Avatar::new(AvatarSource::from_icon(meta.instance.icon_path.as_deref()), px(56.))
                            .radius(px(14.))
                            .tint_by(id.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_lg_tw()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.contrast)
                                            .truncate()
                                            .child(meta.instance.name.clone()),
                                    )
                                    .when(never_played, |el| {
                                        el.child(
                                            div()
                                                .flex()
                                                .flex_none()
                                                .items_center()
                                                .gap(px(4.))
                                                .whitespace_nowrap()
                                                .text_sm_tw()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.green)
                                                .child(icon_sized("sparkles", px(16.), t.green))
                                                .child(fl!("button-new-instance")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .text_base_tw()
                                    .text_color(t.secondary)
                                    .child(div().min_w_0().truncate().child(subtitle))
                                    .child(div().flex_none().child("•"))
                                    .child(div().flex_none().whitespace_nowrap().child(match meta.instance.last_played {
                                        Some(time) => time_ago(time),
                                        None => fl!("app-home-jump-back-in-never-played").into(),
                                    })),
                            ),
                    )
                    .child(play_button(&id, running, installing, ButtonSize::Lg, cx))
                    .child(
                        Button::icon_button(SharedString::from(format!("jump-more-{id}")), "more-vertical", &fl!("app-home-jump-back-in-more-options"))
                            .kind(ButtonKind::Quiet(None))
                            .size(ButtonSize::Lg)
                            .on_click({
                                let id = id.clone();
                                move |event, _, cx| {
                                    open_menu(event.position(), Anchor::TopRight, instance_menu(&id, cx), cx)
                                }
                            }),
                    )
                    .into_any_element()
            })
            .collect();
        let open = self.jump_in_open;
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("jump-in-toggle")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.jump_in_open = !this.jump_in_open;
                        cx.notify();
                    }))
                    .child(heading(fl!("app-home-jump-back-in-title"), cx))
                    .child(icon_sized(if open { "chevron-up" } else { "chevron-down" }, px(24.), t.secondary)),
            )
            .when(open, |el| el.child(div().pt(px(12.)).flex().flex_col().gap(px(12.)).children(rows)))
    }

    fn library(&self, instances: &[InstanceMetadata], window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let total = instances.len();
        let placeholder = fl!("app-library-search-instances-placeholder", count = total);
        self.search.update(cx, |input, _| input.set_placeholder(placeholder));
        let store = self.store.read(cx);
        let query = self.search.read(cx).text().to_lowercase();
        let mut shown: Vec<_> = instances
            .iter()
            .filter(|i| query.is_empty() || i.instance.name.to_lowercase().contains(&query))
            .collect();
        match self.sort {
            SortBy::Name => shown.sort_by_key(|i| i.instance.name.to_lowercase()),
            SortBy::LastPlayed => shown.sort_by_key(|i| std::cmp::Reverse(i.instance.last_played)),
            SortBy::DateCreated => shown.sort_by_key(|i| std::cmp::Reverse(i.instance.created)),
            SortBy::DateModified => shown.sort_by_key(|i| std::cmp::Reverse(i.instance.modified)),
            SortBy::GameVersion => {
                shown.sort_by(|a, b| b.applied_content_set.game_version.cmp(&a.applied_content_set.game_version))
            }
        }

        // Columns are at least 160px wide (128px under 1280px), with 12px gaps.
        let viewport = window.viewport_size().width;
        let available = viewport - crate::shell::NAV_WIDTH - crate::shell::sidebar_width() - crate::ui::PAGE_GUTTER - px(48.);
        let min = if viewport < px(1280.) { px(128.) } else { px(160.) };
        let cols = ((available + px(12.)) / (min + px(12.))).floor().max(1.);
        let card_w = (available - px(12.) * (cols - 1.)) / cols;

        let cards: Vec<AnyElement> = shown
            .into_iter()
            .map(|meta| instance_card(meta, card_w, store, cx).into_any_element())
            .collect();
        let _ = store;
        let sort = self.sort;
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .pb(px(64.))
            .min_h(px(500.))
            .child(heading(fl!("app-library-title"), cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        InputFrame::new(&self.search)
                            .icon("search")
                            .appearance(InputAppearance::Surface)
                            .width(px(320.)),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("sort-menu")
                            .label(sort.label())
                            .icon("sort-desc")
                            .trailing_icon("chevron-down")
                            .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                                let weak = cx.weak_entity();
                                let items = SortBy::ALL
                                    .into_iter()
                                    .map(|option| {
                                        let weak = weak.clone();
                                        MenuItem::new(option.label(), move |_, cx| {
                                            let _ = weak.update(cx, |this, cx| {
                                                this.sort = option;
                                                cx.notify();
                                            });
                                        })
                                        .checked(option == this.sort)
                                    })
                                    .collect();
                                open_menu(event.position(), Anchor::TopRight, items, cx);
                            })),
                    )
                    .child(
                        Button::new("library-new")
                            .label(fl!("button-new-instance"))
                            .icon("plus")
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .size(ButtonSize::Lg)
                            .on_click(|_, window, cx| super::create_instance::open(window, cx)),
                    ),
            )
            .when(cards.is_empty() && total > 0, |el| {
                el.child(div().text_color(t.secondary).child(fl!("app-library-search-no-results-title")))
            })
            .child(div().flex().flex_wrap().gap(px(12.)).children(cards))
    }
}

impl Render for HomePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let store = store.read(cx);
        let created_any = store.onboarding.as_ref().is_some_and(|c| c.has_created_instance);
        if store.instances.is_empty() && !created_any {
            if window.focused(cx).is_none() {
                window.focus(&self.focus, cx);
            }
            let root = div()
                .id("home")
                .track_focus(&self.focus)
                .size_full()
                .overflow_y_scroll()
                .child(self.welcome(cx));
            return crate::ui::with_scrollbar(root, "home-scrollbar", None, crate::ui::ScrollbarStyle::Page, window, cx).into_any_element();
        }
        let instances: Vec<InstanceMetadata> = store.instances.clone();
        let show_jump_in = store.settings.as_ref().is_none_or(|s| s.show_jump_in) && !instances.is_empty();
        let jump_in = show_jump_in.then(|| self.jump_in(&instances, cx).into_any_element());
        let library = self.library(&instances, window, cx).into_any_element();
        let root = div()
            .id("home")
            .size_full()
            .overflow_y_scroll()
            .child(div().flex().flex_col().gap(px(24.)).p(px(24.)).children(jump_in).child(library));
        crate::ui::with_scrollbar(root, "home-scrollbar", None, crate::ui::ScrollbarStyle::Page, window, cx).into_any_element()
    }
}

pub fn card_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow::new(px(0.), px(2.), gpui::hsla(0., 0., 0., 0.25)).blur_radius(px(4.))]
}

fn instance_card(meta: &InstanceMetadata, width: gpui::Pixels, store: &Store, cx: &App) -> impl IntoElement {
    let t = cx.theme().clone();
    let id = meta.instance.id.clone();
    let running = store.is_running(&id);
    let installing = store.active_job(&id).is_some();
    let group: SharedString = format!("card-{id}").into();
    let icon_size = width - px(24.);
    let route_id = id.clone();
    let menu_id = id.clone();
    div()
        .id(group.clone())
        .group(group.clone())
        .w(width)
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(12.))
        .rounded(px(20.))
        .bg(t.surface_3)
        .border_1()
        .border_color(t.surface_4)
        .shadow(card_shadow())
        .cursor_pointer()
        .hover(|s| s.bg(crate::theme::brightness(t.surface_3, 1.1)))
        .on_click(move |_, _, cx| navigate(Route::Instance { id: route_id.clone(), tab: InstanceTab::Content }, cx))
        .on_mouse_down(MouseButton::Right, move |event, _, cx| {
            open_menu(event.position, Anchor::TopLeft, instance_menu(&menu_id, cx), cx)
        })
        .child(
            div()
                .relative()
                .child(
                    Avatar::new(AvatarSource::from_icon(meta.instance.icon_path.as_deref()), icon_size)
                        .radius(px(16.))
                        .tint_by(id.clone()),
                )
                .when(installing, |el| {
                    el.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(16.))
                            .bg(gpui::hsla(0., 0., 0., 0.3))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(crate::ui::spinner(SharedString::from(format!("card-spin-{id}")), icon_size * 0.3, t.contrast)),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .bottom(px(4.))
                        .right(px(4.))
                        .when(!running, |el| el.invisible().group_hover(group.clone(), |s| s.visible()))
                        .child(play_button(&id, running, installing, ButtonSize::Lg, cx)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(16.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.contrast)
                        .truncate()
                        .child(meta.instance.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.base)
                        .truncate()
                        .child(format!(
                            "{} {}",
                            loader_label(meta.applied_content_set.loader.as_str()),
                            meta.applied_content_set.game_version
                        )),
                ),
        )
}

/// The round play / stop button shown on instance cards and rows. Locked shared instances
/// (`launch_blocked`) can't be played.
pub fn play_button(id: &str, running: bool, installing: bool, size: ButtonSize, cx: &App) -> Button {
    let id_owned = id.to_string();
    let locked = crate::shell::store(cx).read(cx).instance(id).is_some_and(|m| m.launch_blocked);
    if running {
        Button::icon_button(SharedString::from(format!("stop-{id}")), "stop-circle", &fl!("app-library-instance-action-stop"))
            .kind(ButtonKind::Colored(ButtonColor::Red))
            .size(size)
            .on_click(move |_, _, _| stop_instance(&id_owned))
    } else {
        let tooltip = if locked {
            fl!("app-home-jump-back-in-instance-locked")
        } else if installing {
            fl!("app-library-instance-installing")
        } else {
            fl!("app-library-instance-action-play")
        };
        Button::icon_button(SharedString::from(format!("play-{id}")), "play", &tooltip)
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(size)
            .disabled(installing || locked)
            .on_click(move |_, _, cx| play_instance(&id_owned, cx))
    }
}

/// `run(instance.id).catch(handleSevereError)`, as the library cards, Jump back in and the
/// instance menus launch. Shared-instance availability is checked by `run` itself, which marks a
/// deleted, revoked or locked instance in the store before failing.
pub fn play_instance(id: &str, cx: &mut App) {
    if crate::shell::store(cx).read(cx).instance(id).is_none_or(|m| m.launch_blocked) {
        return;
    }
    let id = id.to_string();
    let instance_id = id.clone();
    let task = crate::backend::run(async move { theseus::instance::run(&id, theseus::instance::QuickPlayType::None).await });
    cx.spawn(async move |cx| {
        if let Err(error) = task.await {
            cx.update(|cx| {
                crate::ui::show_error(&error, crate::ui::ErrorContext { instance_id: Some(instance_id) }, cx)
            });
        }
    })
    .detach();
}

pub fn stop_instance(id: &str) {
    let id = id.to_string();
    let _ = crate::backend::run(async move { theseus::instance::kill(&id).await });
}

pub fn open_instance_folder(id: &str) {
    let id = id.to_string();
    let _ = crate::backend::run(async move {
        let path = theseus::instance::get_full_path(&id).await?;
        open::that_detached(path)?;
        Ok(())
    });
}

/// The instance context menu (`use-instance-menu.ts`).
pub fn instance_menu(id: &str, cx: &App) -> Vec<MenuItem> {
    let store = crate::shell::store(cx);
    let store = store.read(cx);
    let running = store.is_running(id);
    let installing = store.active_job(id).is_some();
    let (a, b, c, d) = (id.to_string(), id.to_string(), id.to_string(), id.to_string());
    let mut items = Vec::new();
    let locked = store.instance(id).is_some_and(|m| m.launch_blocked);
    if running {
        items.push(MenuItem::new(fl!("app-library-instance-action-stop"), move |_, _| stop_instance(&a)).icon("stop-circle").tone(|t| t.red));
    } else if !locked {
        items.push(
            MenuItem::new(fl!("app-library-instance-action-play"), move |_, cx| play_instance(&a, cx)).icon("play").tone(|t| t.brand).disabled(installing),
        );
    }
    items.push(MenuItem::Divider);
    items.push(MenuItem::new(fl!("app-library-instance-action-open-folder"), move |_, _| open_instance_folder(&b)).icon("folder-open"));
    if let Some(meta) = store.instance(id).filter(|m| !m.launch_blocked) {
        let (name, id) = (meta.instance.name.clone(), id.to_string());
        items.push(
            MenuItem::new(fl!("instance-action-create-shortcut"), move |_, cx| {
                super::instance::create_shortcut(name.clone(), id.clone(), None, None, cx)
            })
            .icon("external"),
        );
    }
    items.push(
        MenuItem::new(fl!("app-library-instance-action-settings"), move |window, cx| super::instance::instance_settings(&c, window, cx))
            .icon("settings"),
    );
    items.push(MenuItem::Divider);
    items.push(
        MenuItem::new(fl!("app-library-instance-action-delete"), move |window, cx| confirm_delete(&d, window, cx)).icon("trash").tone(|t| t.red),
    );
    items
}

pub fn confirm_delete(id: &str, _window: &mut Window, cx: &mut App) {
    let id = id.to_string();
    let name = crate::shell::store(cx).read(cx).instance(&id).map(|i| i.instance.name.clone()).unwrap_or_default();
    let view = cx.new(|_| super::placeholder::ConfirmModal {
        title: fl!("labrys-home-are-you-sure-you-want-to").into(),
        body: fl!("labrys-home-delete-instance-body", name = name).into(),
        confirm: fl!("app-library-instance-action-delete").into(),
        on_confirm: Box::new(move |_, cx| {
            let id = id.clone();
            let _ = crate::backend::run(async move { theseus::instance::remove(&id).await });
            navigate(Route::Home, cx);
        }),
    });
    crate::ui::open_modal(view, cx);
}

/// The welcome screen's dotted backdrop: 1px dots every 9px, fading out in an ellipse.
pub(crate) fn dot_pattern(top: gpui::Pixels) -> impl IntoElement {
    let (w, h) = (px(415.), px(478.));
    div()
        .absolute()
        .top(top)
        .left(gpui::relative(0.5))
        .ml(-w / 2.)
        .w(w)
        .h(h)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let color = cx.theme().contrast;
                    let (cx_, cy) = (bounds.size.width / 2., bounds.size.height / 2.);
                    let mut y = px(4.5);
                    while y < bounds.size.height {
                        let mut x = px(4.5);
                        while x < bounds.size.width {
                            let dx = (x - cx_) / (bounds.size.width / 2.);
                            let dy = (y - cy) / (bounds.size.height / 2.);
                            let d = (dx * dx + dy * dy).sqrt();
                            let mask = ((0.68 - d) / 0.58).clamp(0., 1.);
                            if mask > 0. {
                                window.paint_quad(gpui::fill(
                                    gpui::Bounds::new(bounds.origin + point(x - px(0.5), y - px(0.5)), gpui::size(px(1.), px(1.))),
                                    crate::theme::with_alpha(color, 0.25 * mask),
                                ));
                            }
                            x += px(9.);
                        }
                        y += px(9.);
                    }
                },
            )
            .size_full(),
        )
}
