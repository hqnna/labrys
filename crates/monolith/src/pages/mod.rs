//! Routed pages and the global modals they open.

pub mod accounts;
pub mod create_instance;
pub mod home;
pub mod placeholder;
pub mod settings;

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
    Placeholder(Entity<placeholder::PlaceholderPage>),
}

impl Page {
    pub fn new(route: &Route, store: &Entity<Store>, cx: &mut App) -> Self {
        match route {
            Route::Home => Self::Home(cx.new(|cx| home::HomePage::new(store.clone(), cx))),
            other => Self::Placeholder(cx.new(|_| placeholder::PlaceholderPage::new(other.clone()))),
        }
    }

    /// Whether this page can show `route` itself, e.g. by switching a tab.
    pub fn accepts(&self, route: &Route, cx: &mut App) -> bool {
        match self {
            Self::Home(_) => *route == Route::Home,
            Self::Placeholder(page) => page.read(cx).route == *route,
        }
    }

    pub fn view(&self) -> AnyView {
        match self {
            Self::Home(page) => page.clone().into(),
            Self::Placeholder(page) => page.clone().into(),
        }
    }

    pub fn breadcrumbs(&self, cx: &App) -> Vec<Crumb> {
        match self {
            Self::Home(_) => vec![Crumb::new("Home").icon("play")],
            Self::Placeholder(page) => page.read(cx).breadcrumbs(),
        }
    }

    /// Content that replaces the sidebar's default sections on this page.
    pub fn sidebar(&self, _window: &mut Window, _cx: &mut Context<Shell>) -> Option<AnyElement> {
        match self {
            Self::Home(_) | Self::Placeholder(_) => None,
        }
    }
}
