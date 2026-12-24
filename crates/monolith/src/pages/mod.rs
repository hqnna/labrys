//! Routed pages and the global modals they open.

pub mod accounts;
pub mod browse;
pub mod create_instance;
pub mod friends;
pub mod home;
pub mod icon_editor;
pub mod instance;
pub mod project;
pub mod placeholder;
pub mod screenshots;
pub mod settings;
pub mod shared;
pub mod unknown_file;
pub mod skins;
pub mod user;

use gpui::{AnyElement, AnyView, App, AppContext as _, Context, Entity, SharedString, Window};

use crate::router::Route;
use crate::shell::Shell;
use crate::store::Store;
use crate::ui::AvatarSource;

pub struct Crumb {
    pub label: SharedString,
    pub icon: Option<&'static str>,
    pub avatar: Option<AvatarSource>,
    pub route: Option<Route>,
}

impl Crumb {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), icon: None, avatar: None, route: None }
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn avatar(mut self, avatar: AvatarSource) -> Self {
        self.avatar = Some(avatar);
        self
    }

    pub fn to(mut self, route: Route) -> Self {
        self.route = Some(route);
        self
    }
}

pub enum Page {
    Home(Entity<home::HomePage>),
    Browse(Entity<browse::BrowsePage>),
    Project(Entity<project::ProjectPage>),
    Instance(Entity<instance::InstancePage>),
    User(Entity<user::UserPage>),
    Skins(Entity<skins::SkinsPage>),
    Screenshots(Entity<screenshots::ScreenshotsPage>),
    Placeholder(Entity<placeholder::PlaceholderPage>),
}

impl Page {
    pub fn new(route: &Route, store: &Entity<Store>, cx: &mut App) -> Self {
        let store = store.clone();
        let r = route.clone();
        match route {
            Route::Home => Self::Home(cx.new(|cx| home::HomePage::new(store, cx))),
            Route::Browse { .. } => Self::Browse(cx.new(|cx| browse::BrowsePage::new(r, store, cx))),
            Route::Project { .. } => Self::Project(cx.new(|cx| project::ProjectPage::new(r, store, cx))),
            Route::Instance { .. } => Self::Instance(cx.new(|cx| instance::InstancePage::new(r, store, cx))),
            Route::User { .. } => Self::User(cx.new(|cx| user::UserPage::new(r, store, cx))),
            Route::Skins => Self::Skins(cx.new(|cx| skins::SkinsPage::new(store, cx))),
            Route::Screenshots => Self::Screenshots(cx.new(|cx| screenshots::ScreenshotsPage::new(None, true, store, cx))),
            #[allow(unreachable_patterns)]
            other => Self::Placeholder(cx.new(|_| placeholder::PlaceholderPage::new(other.clone()))),
        }
    }

    /// Whether this page can show `route` itself, e.g. by switching a tab.
    pub fn accepts(&self, route: &Route, cx: &mut App) -> bool {
        match self {
            Self::Home(_) => *route == Route::Home,
            Self::Browse(page) => matches!(route, Route::Browse { .. }) && page.update(cx, |p, cx| p.accepts(route, cx)),
            Self::Project(page) => matches!(route, Route::Project { .. }) && page.update(cx, |p, cx| p.accepts(route, cx)),
            Self::Instance(page) => matches!(route, Route::Instance { .. }) && page.update(cx, |p, cx| p.accepts(route, cx)),
            Self::User(page) => matches!(route, Route::User { .. }) && page.update(cx, |p, cx| p.accepts(route, cx)),
            Self::Skins(_) => *route == Route::Skins,
            Self::Screenshots(_) => *route == Route::Screenshots,
            Self::Placeholder(page) => page.read(cx).route == *route,
        }
    }

    pub fn view(&self) -> AnyView {
        match self {
            Self::Home(page) => page.clone().into(),
            Self::Browse(page) => page.clone().into(),
            Self::Project(page) => page.clone().into(),
            Self::Instance(page) => page.clone().into(),
            Self::User(page) => page.clone().into(),
            Self::Skins(page) => page.clone().into(),
            Self::Screenshots(page) => page.clone().into(),
            Self::Placeholder(page) => page.clone().into(),
        }
    }

    pub fn breadcrumbs(&self, cx: &App) -> Vec<Crumb> {
        match self {
            Self::Home(_) => vec![Crumb::new(fl!("app-navigation-home")).icon("play")],
            Self::Browse(page) => page.read(cx).breadcrumbs(cx),
            Self::Project(page) => page.read(cx).breadcrumbs(cx),
            Self::Instance(page) => page.read(cx).breadcrumbs(cx),
            Self::User(page) => page.read(cx).breadcrumbs(cx),
            Self::Skins(page) => page.read(cx).breadcrumbs(cx),
            Self::Screenshots(_) => vec![Crumb::new(fl!("app-screenshots-heading")).icon("image")],
            Self::Placeholder(page) => page.read(cx).breadcrumbs(),
        }
    }

    /// Content that replaces the sidebar's default sections on this page.
    pub fn sidebar(&self, window: &mut Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
        match self {
            Self::Home(_) | Self::Skins(_) | Self::Screenshots(_) | Self::Placeholder(_) => None,
            Self::Browse(page) => page.clone().update(cx, |p, cx| p.sidebar(window, cx)),
            Self::Project(page) => page.clone().update(cx, |p, cx| p.sidebar(window, cx)),
            Self::Instance(page) => page.clone().update(cx, |p, cx| p.sidebar(window, cx)),
            Self::User(page) => page.clone().update(cx, |p, cx| p.sidebar(window, cx)),
        }
    }
}
