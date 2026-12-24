//! In-app navigation with browser-style back/forward history.

use gpui::SharedString;

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Home,
    Browse { project_type: SharedString, instance: Option<String> },
    Project { id: SharedString, tab: ProjectTab, instance: Option<String> },
    Instance { id: String, tab: InstanceTab },
    Skins,
    Screenshots,
    /// `/user/:user/:projectType?`; `user` is a username or ID, `project_type` e.g. `mods`.
    User { user: SharedString, project_type: Option<SharedString> },
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum ProjectTab {
    #[default]
    Description,
    Versions,
    Gallery,
    /// One version's page (`/project/:id/version/:version`).
    Version(SharedString),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum InstanceTab {
    #[default]
    Content,
    Files,
    Screenshots,
    Worlds,
    Logs,
    Share,
}

impl Route {
    pub fn browse(project_type: &str) -> Self {
        Self::Browse { project_type: SharedString::from(project_type.to_string()), instance: None }
    }

    pub fn user(user: &str) -> Self {
        Self::User { user: SharedString::from(user.to_string()), project_type: None }
    }
}

pub struct Router {
    history: Vec<Route>,
    index: usize,
}

impl Router {
    pub fn new() -> Self {
        Self { history: vec![Route::Home], index: 0 }
    }

    pub fn current(&self) -> &Route {
        &self.history[self.index]
    }

    pub fn push(&mut self, route: Route) {
        if *self.current() == route {
            return;
        }
        self.history.truncate(self.index + 1);
        self.history.push(route);
        self.index += 1;
    }

    /// Changes the current entry without adding history, e.g. switching tabs.
    pub fn replace(&mut self, route: Route) {
        self.history[self.index] = route;
    }

    pub fn can_back(&self) -> bool {
        self.index > 0
    }

    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.history.len()
    }

    pub fn back(&mut self) {
        if self.can_back() {
            self.index -= 1;
        }
    }

    pub fn forward(&mut self) {
        if self.can_forward() {
            self.index += 1;
        }
    }
}
