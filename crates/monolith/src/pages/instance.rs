//! The Instance page.

use gpui::{AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px};

use super::Crumb;
use crate::router::Route;
use crate::store::Store;
use crate::ui::heading;

pub struct InstancePage {
    #[allow(dead_code)]
    store: Entity<Store>,
    route: Route,
}

impl InstancePage {
    pub fn new(route: Route, store: Entity<Store>, _cx: &mut Context<Self>) -> Self {
        Self { store, route }
    }

    /// Whether this page can show `route` itself (e.g. a tab change), instead of being rebuilt.
    pub fn accepts(&mut self, route: &Route, _cx: &mut Context<Self>) -> bool {
        *route == self.route
    }

    pub fn breadcrumbs(&self, _cx: &App) -> Vec<Crumb> {
        vec![Crumb::new("Instance")]
    }

    /// Content that replaces the right sidebar's default sections, if any.
    pub fn sidebar(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
}

impl Render for InstancePage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().p(px(24.)).child(heading("Instance", cx))
    }
}
