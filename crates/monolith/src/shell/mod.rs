//! The window chrome: title bar, navigation rail, content frame, and right sidebar.

mod downloads;
mod nav;
mod sidebar;
mod title_bar;

pub use downloads::{running_publish, track_publish, tracker as download_tracker};

use gpui::{
    AnyElement, App, AppContext as _, Context, CursorStyle, Decorations, Entity, Global, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Point, Render, ResizeEdge, Size, Styled,
    WeakEntity, Window, canvas, div, prelude::FluentBuilder as _, px,
};

use crate::pages::Page;
use crate::router::{Route, Router};
use crate::store::{Store, StoreEvent};
use crate::theme::ActiveTheme as _;
use crate::ui;

pub const TITLE_BAR_HEIGHT: Pixels = px(48.);
pub const NAV_WIDTH: Pixels = px(64.);
/// `sidebar-size.ts`: `SIDEBAR_WIDTH`, or `LARGE_SIDEBAR_WIDTH` once the window is at least
/// `LARGE_SIDEBAR_MIN_WINDOW_WIDTH` wide (for users without Modrinth+).
const SIDEBAR_WIDTH: f32 = 300.;
const LARGE_SIDEBAR_WIDTH: f32 = 336.;
const LARGE_SIDEBAR_MIN_WINDOW_WIDTH: Pixels = px(1136.);
/// `animate(widthValue, target, { duration: 0.2, ease: 'easeInOut' })`.
const SIDEBAR_RESIZE: std::time::Duration = std::time::Duration::from_millis(200);

thread_local! {
    static SIDEBAR: std::cell::Cell<Pixels> = const { std::cell::Cell::new(px(SIDEBAR_WIDTH)) };
}

/// The right sidebar's current (animated) width, set by the shell before pages render.
pub fn sidebar_width() -> Pixels {
    SIDEBAR.get()
}

/// Steps the sidebar's width toward its size for this window width.
fn update_sidebar_width(window: &mut Window, cx: &mut App) -> Pixels {
    let large = window.viewport_size().width >= LARGE_SIDEBAR_MIN_WINDOW_WIDTH;
    let presence = ui::anim::track("sidebar-size", large, SIDEBAR_RESIZE, window, cx);
    presence.tick(SIDEBAR_RESIZE, std::time::Duration::ZERO, window);
    let t = presence.eased(SIDEBAR_RESIZE, std::time::Duration::ZERO, ui::anim::ease_in_out);
    let width = px(ui::anim::lerp(SIDEBAR_WIDTH, LARGE_SIDEBAR_WIDTH, t));
    SIDEBAR.set(width);
    width
}
const RESIZE_EDGE: Pixels = px(6.);

pub struct Shell {
    pub store: Entity<Store>,
    pub router: Router,
    pub page: Page,
    /// Set on mouse down in the title bar; the next mouse move starts a window move.
    drag_pending: bool,
    downloads: Entity<downloads::DownloadTracker>,
    /// The running instance the title bar's pill shows ("primary instance").
    selected_process: Option<uuid::Uuid>,
    /// The startup error modal has been shown.
    init_error_shown: bool,
}

struct ShellHandle(WeakEntity<Shell>);

impl Global for ShellHandle {}

/// Navigates the main window to `route`.
pub fn navigate(route: Route, cx: &mut App) {
    if let Some(shell) = cx.try_global::<ShellHandle>().and_then(|h| h.0.upgrade()) {
        shell.update(cx, |shell, cx| shell.go(route, cx));
    }
}

/// Changes the current route in place, without a history entry.
pub fn replace_route(route: Route, cx: &mut App) {
    if let Some(shell) = cx.try_global::<ShellHandle>().and_then(|h| h.0.upgrade()) {
        shell.update(cx, |shell, cx| {
            shell.router.replace(route);
            cx.notify();
        });
    }
}

pub fn store(cx: &App) -> Entity<Store> {
    cx.global::<ShellHandle>().0.upgrade().expect("shell is alive").read(cx).store.clone()
}

impl Shell {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let handle = ShellHandle(cx.weak_entity());
        cx.set_global(handle);
        let mut opening_command_handled = false;
        cx.observe(&store, move |shell, store, cx| {
            if !opening_command_handled && store.read(cx).ready {
                opening_command_handled = true;
                crate::deep_link::handle_opening_command();
            }
            if !shell.init_error_shown
                && let Some(error) = store.read(cx).init_error.clone()
            {
                shell.init_error_shown = true;
                ui::show_state_init_error(error, store.read(cx).init_error_code, cx);
            }
            cx.notify()
        })
        .detach();
        let downloads = cx.new(|cx| downloads::DownloadTracker::new(store.clone(), cx));
        cx.observe(&downloads, |_, _, cx| cx.notify()).detach();
        cx.observe(&ui::notifications(cx), |_, _, cx| cx.notify()).detach();
        cx.observe(&ui::loading_state(cx), |_, _, cx| cx.notify()).detach();
        let overlay = ui::overlay(cx);
        cx.observe(&overlay, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&store, window, |_, _, event, window, cx| match event {
            StoreEvent::MinimizeWindow => window.minimize_window(),
            StoreEvent::FocusWindow => window.activate_window(),
            StoreEvent::Warning(message) => {
                tracing::warn!("{message}");
                ui::notify_warning(cx, message.clone());
            }
            // Run after this handler returns: commands may navigate, which updates the shell.
            StoreEvent::Command(command) => {
                let command = command.clone();
                window.defer(cx, move |window, cx| crate::deep_link::run(&command, window, cx));
            }
        })
        .detach();
        let page = Page::new(&Route::Home, &store, cx);
        // Startup can fail before this observer exists (a failed app directory move fails fast).
        let early_error = store.read(cx).init_error.clone();
        let init_error_shown = early_error.is_some();
        if let Some(error) = early_error {
            ui::show_state_init_error(error, store.read(cx).init_error_code, cx);
        }
        Self {
            store,
            router: Router::new(),
            page,
            drag_pending: false,
            downloads,
            selected_process: None,
            init_error_shown,
        }
    }

    pub fn go(&mut self, route: Route, cx: &mut Context<Self>) {
        self.router.push(route);
        self.open_current(cx);
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        self.router.back();
        self.open_current(cx);
    }

    pub fn forward(&mut self, cx: &mut Context<Self>) {
        self.router.forward();
        self.open_current(cx);
    }

    fn open_current(&mut self, cx: &mut Context<Self>) {
        let route = self.router.current().clone();
        let store = self.store.clone();
        if !self.page.accepts(&route, cx) {
            self.page = Page::new(&route, &store, cx);
        }
        ui::close_menu(cx);
        // The original's route navigation token, released 100ms after the route settles.
        ui::begin_loading_for(std::time::Duration::from_millis(100), cx);
        cx.notify();
    }

    fn sidebar_visible(&self) -> bool {
        // The original shows the sidebar by default; Browse, Project, and User always show it.
        true
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        ui::anim::sync(cx);
        let t = cx.theme().clone();
        let store = self.store.read(cx);
        let ready = store.ready;
        let init_error = store.init_error.clone();
        let sidebar_visible = self.sidebar_visible();
        let sidebar_width = update_sidebar_width(window, cx);
        let decorations = window.window_decorations();
        window.set_client_inset(px(0.));

        let content: AnyElement = if init_error.is_some() || !ready {
            splash(cx).into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .child(
                    div()
                        .id("page-viewport")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(self.page.view()),
                )
                .when(sidebar_visible, |el| el.child(sidebar::render(self, window, cx)))
                .into_any_element()
        };

        div()
            .id("shell")
            .size_full()
            .relative()
            .font_family(crate::assets::FONT_FAMILY)
            .text_color(t.base)
            .text_size(px(16.))
            .bg(t.surface_3)
            .flex()
            .flex_col()
            .child(title_bar::render(self, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(nav::render(self, window, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .relative()
                            .bg(t.surface_1)
                            .rounded_tl(px(20.))
                            .overflow_hidden()
                            .child(content)
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .right(if sidebar_visible && ready { sidebar_width } else { px(0.) })
                                    .h(px(32.))
                                    .child(ui::loading_bar(cx)),
                            )
                            // Scrolled content and the loading bar stay inside the rounded corner.
                            .child(ui::corner_mask(
                                gpui::Corners { top_left: px(20.), ..Default::default() },
                                None,
                                t.surface_3,
                            ))
                            .child(
                                // The 1px frame on the top and left edges, drawn above the page.
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .right(px(-64.))
                                    .bottom(px(-64.))
                                    .rounded(px(20.))
                                    .border_1()
                                    .border_color(t.surface_5)
                                    .shadow(vec![
                                        gpui::BoxShadow::new(px(1.), px(1.), gpui::hsla(0., 0., 0., 0.1))
                                            .blur_radius(px(15.))
                                            .inset(),
                                    ]),
                            ),
                    ),
            )
            .when(ready, |el| {
                let sidebar = sidebar_visible.then_some(sidebar_width);
                let items = title_bar::download_items(self.store.read(cx));
                el.child(ui::popup_layer(items, sidebar, window, cx))
            })
            .child(ui::overlay(cx))
            .child(ui::toast_layer(sidebar_visible.then_some(sidebar_width), window, cx))
            .when(matches!(decorations, Decorations::Client { .. }), |el| {
                el.child(resize_handles(window))
            })
    }
}

/// Invisible hit areas along the window edges that start an interactive resize.
fn resize_handles(window: &mut Window) -> impl IntoElement {
    let size = window.viewport_size();
    div()
        .id("resize-edges")
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if let Some(edge) = resize_edge(event.position, size) {
                cx.stop_propagation();
                window.start_window_resize(edge);
            }
        })
        .child(
            canvas(
                move |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
                move |_, hitbox, window, _| {
                    if let Some(edge) = resize_edge(window.mouse_position(), size) {
                        window.set_cursor_style(edge_cursor(edge), &hitbox);
                    }
                },
            )
            .size_full(),
        )
}

fn resize_edge(pos: Point<Pixels>, size: Size<Pixels>) -> Option<ResizeEdge> {
    let (left, right) = (pos.x < RESIZE_EDGE, pos.x > size.width - RESIZE_EDGE);
    let (top, bottom) = (pos.y < RESIZE_EDGE, pos.y > size.height - RESIZE_EDGE);
    Some(match (top, bottom, left, right) {
        (true, _, true, _) => ResizeEdge::TopLeft,
        (true, _, _, true) => ResizeEdge::TopRight,
        (_, true, true, _) => ResizeEdge::BottomLeft,
        (_, true, _, true) => ResizeEdge::BottomRight,
        (true, ..) => ResizeEdge::Top,
        (_, true, ..) => ResizeEdge::Bottom,
        (_, _, true, _) => ResizeEdge::Left,
        (_, _, _, true) => ResizeEdge::Right,
        _ => return None,
    })
}

fn edge_cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

fn splash(cx: &App) -> impl IntoElement {
    let t = cx.theme();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(16.))
        .child(ui::icon_sized("spinner", px(32.), t.brand))
        .child(div().text_color(t.secondary).child(fl!("monolith-shell-loading")))
}
