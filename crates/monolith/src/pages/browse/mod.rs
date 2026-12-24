//! The Discover content page (`features/browse/pages/BrowsePage.vue`).

pub mod data;
mod filters;
mod sidebar;

use std::collections::HashSet;
use std::time::Duration;

use gpui::{
    AnyElement, Anchor, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    div, prelude::FluentBuilder as _, px,
};
use theseus::prelude::InstanceLink;

use self::data::Hit;
use self::filters::{FilterType, FilterValue};
use super::Crumb;
use super::project::install::{self, InstallTarget};
use crate::router::{ProjectTab, Route};
use crate::store::Store;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, InputEvent, InputFrame,
    MenuItem, Pagination, TabsStyle, TagItem, TextInput, TextSize as _, TooltipExt as _, compact_number,
    icon_sized, loader_label, open_menu, relative_time, sort_tags_for_display, spinner,
};

fn sorts() -> [(&'static str, String); 5] {

    [
        ("relevance", fl!("monolith-browse-relevance")),
        ("downloads", fl!("app-action-bar-downloads")),
        ("follows", fl!("monolith-browse-followers")),
        ("newest", fl!("project-versions-sort-published")),
        ("updated", fl!("monolith-browse-date-updated")),
    ]

}

const PAGE_SIZES: [u32; 6] = [5, 10, 15, 20, 50, 100];

fn project_types() -> [(&'static str, String); 6] {

    [
        ("modpack", fl!("app-browse-project-type-modpacks")),
        ("mod", fl!("app-browse-project-type-mods")),
        ("resourcepack", fl!("app-browse-project-type-resource-packs")),
        ("datapack", fl!("app-browse-project-type-data-packs")),
        ("shader", fl!("app-browse-project-type-shaders")),
        ("server", fl!("app-browse-project-type-servers")),
    ]

}

fn sentence_plural(project_type: &str) -> String {
    crate::i18n::project_type_sentence(project_type, 2)
}

/// A category the next Browse page starts filtered by (the project page's category tags).
#[derive(Default)]
pub struct PendingCategory(pub Option<String>);

impl gpui::Global for PendingCategory {}

pub struct BrowsePage {
    store: Entity<Store>,
    route: Route,
    project_type: String,
    instance: Option<String>,
    search: Entity<TextInput>,
    sort: usize,
    limit: u32,
    page: u32,
    selected: Vec<FilterValue>,
    overridden: HashSet<String>,
    hide_installed: bool,
    hits: Vec<Hit>,
    total: u32,
    loading: bool,
    offline: bool,
    seq: u64,
    waiting_for_tags: bool,
    installed_ids: Vec<String>,
    pub(crate) expanded: HashSet<String>,
    pub(crate) versions_expanded: bool,
    pub(crate) advanced_open: bool,
    pub(crate) nested_open: Option<String>,
    pub(crate) version_search: Entity<TextInput>,
    pub(crate) dep_search: Entity<TextInput>,
    pub(crate) dep_results: Vec<Hit>,
    pub(crate) dep_names: Vec<(String, String, Option<String>)>,
    dep_seq: u64,
}

impl BrowsePage {
    pub fn new(route: Route, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        data::request_tags(cx);
        let (project_type, instance) = match &route {
            Route::Browse { project_type, instance } => (project_type.to_string(), instance.clone()),
            _ => ("modpack".into(), None),
        };
        let search = cx.new(|cx| TextInput::new(fl!("browse-search-placeholder", projectType = sentence_plural(&project_type)), cx));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                this.page = 1;
                this.refresh_debounced(cx);
            }
        })
        .detach();
        let version_search = cx.new(|cx| TextInput::new(fl!("search-filter-option-search-placeholder"), cx));
        cx.subscribe(&version_search, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        let dep_search = cx.new(|cx| TextInput::new(fl!("version-section-content-search-placeholder"), cx));
        cx.subscribe(&dep_search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                this.search_dependencies(cx);
            }
        })
        .detach();
        let mut page = Self {
            store,
            route,
            project_type,
            instance,
            search,
            sort: 0,
            limit: 20,
            page: 1,
            selected: Vec::new(),
            overridden: HashSet::new(),
            hide_installed: false,
            hits: Vec::new(),
            total: 0,
            loading: true,
            offline: false,
            seq: 0,
            waiting_for_tags: false,
            installed_ids: Vec::new(),
            expanded: HashSet::new(),
            versions_expanded: false,
            advanced_open: true,
            nested_open: None,
            version_search,
            dep_search,
            dep_results: Vec::new(),
            dep_names: Vec::new(),
            dep_seq: 0,
        };
        page.update_placeholders(cx);
        page.load_installed(cx);
        if let Some(category) = cx.try_global::<PendingCategory>().and_then(|p| p.0.clone()) {
            cx.set_global(PendingCategory(None));
            if let Some(tags) = data::tags(cx) {
                let types = filters::filter_types(&page.project_type, &tags);
                if let Some(kind) = types.iter().find(|t| t.is_category() && t.option(&category).is_some()) {
                    page.selected.push(FilterValue::new(&kind.id, &category, false));
                }
            }
        }
        page.refresh(cx);
        page
    }

    /// Whether this page can show `route` itself (e.g. a tab change), instead of being rebuilt.
    pub fn accepts(&mut self, route: &Route, cx: &mut Context<Self>) -> bool {
        let Route::Browse { project_type, instance } = route else { return false };
        if *instance != self.instance {
            return false;
        }
        if project_type.as_ref() != self.project_type {
            self.set_project_type(project_type, cx);
        }
        self.route = route.clone();
        true
    }

    fn set_project_type(&mut self, project_type: &str, cx: &mut Context<Self>) {
        self.project_type = project_type.to_string();
        self.page = 1;
        self.expanded.clear();
        self.versions_expanded = false;
        self.overridden.clear();
        self.dep_names.clear();
        // Keep filters that also exist for the new type (game versions, environment, advanced).
        if let Some(tags) = data::tags(cx) {
            let types = filters::filter_types(project_type, &tags);
            self.selected.retain(|v| {
                v.kind != "compatible_dependency_project_ids"
                    && types.iter().find(|t| t.id == v.kind).is_some_and(|t| t.option(&v.option).is_some())
            });
        } else {
            self.selected.clear();
        }
        self.update_placeholders(cx);
        self.refresh(cx);
        cx.notify();
    }

    fn update_placeholders(&mut self, cx: &mut Context<Self>) {
        let placeholder = fl!("browse-search-placeholder", projectType = sentence_plural(&self.project_type));
        self.search.update(cx, |input, cx| {
            input.set_placeholder(placeholder);
            cx.notify();
        });
        let dep = if self.project_type == "modpack" { fl!("version-section-content-search-placeholder") } else { fl!("search-filter-dependent_project-search_placeholder") };
        self.dep_search.update(cx, |input, cx| {
            input.set_placeholder(dep);
            cx.notify();
        });
    }

    fn load_installed(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.instance.clone() else { return };
        let task = crate::backend::run(async move { theseus::instance::get_installed_project_ids(&id).await });
        cx.spawn(async move |this, cx| {
            if let Ok(ids) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.installed_ids = ids;
                    if this.hide_installed {
                        this.refresh(cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn breadcrumbs(&self, cx: &App) -> Vec<Crumb> {
        let label = if self.project_type == "server" {
            fl!("app-browse-discover-servers")
        } else {
            fl!("app-browse-discover-project-type", projectType = sentence_plural(&self.project_type))
        };
        match self.instance.as_ref().and_then(|id| self.store.read(cx).instance(id).cloned()) {
            Some(meta) => vec![
                Crumb::new(fl!("app-navigation-home")).icon("play").to(Route::Home),
                Crumb::new(meta.instance.name.clone())
                    .avatar(AvatarSource::from_icon(meta.instance.icon_path.as_deref()))
                    .to(Route::Instance { id: meta.instance.id.clone(), tab: Default::default() }),
                Crumb::new(label),
            ],
            None => vec![Crumb::new(label).icon("compass")],
        }
    }

    /// Content that replaces the right sidebar's default sections, if any.
    pub fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(sidebar::render(self, window, cx))
    }

    pub(crate) fn filter_types(&self, cx: &App) -> Vec<FilterType> {
        data::tags(cx).map(|tags| filters::filter_types(&self.project_type, &tags)).unwrap_or_default()
    }

    /// Filters the instance provides (game version, loader) unless the user unlocked them.
    pub(crate) fn provided(&self, cx: &App) -> Vec<FilterValue> {
        let Some(meta) = self.instance.as_ref().and_then(|id| self.store.read(cx).instance(id)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if self.project_type != "shader" {
            out.push(FilterValue::new("game_version", &meta.applied_content_set.game_version, false));
        }
        let loader = meta.applied_content_set.loader.as_str();
        if self.project_type == "mod" && loader != "vanilla" {
            out.push(FilterValue::new("mod_loader", loader, false));
        }
        out
    }

    pub(crate) fn is_locked(&self, kind: &str, cx: &App) -> bool {
        !self.overridden.contains(kind) && self.provided(cx).iter().any(|p| p.kind == kind)
    }

    pub(crate) fn is_overridden(&self, kind: &str, cx: &App) -> bool {
        self.overridden.contains(kind) && self.provided(cx).iter().any(|p| p.kind == kind)
    }

    pub(crate) fn unlock(&mut self, kind: &str, cx: &mut Context<Self>) {
        let provided = self.provided(cx);
        self.overridden.insert(kind.to_string());
        for value in provided.into_iter().filter(|p| p.kind == kind) {
            if !self.selected.contains(&value) {
                self.selected.push(value);
            }
        }
        self.changed(cx);
    }

    pub(crate) fn relock(&mut self, kind: &str, cx: &mut Context<Self>) {
        self.overridden.remove(kind);
        self.selected.retain(|v| v.kind != kind);
        self.changed(cx);
    }

    fn effective_filters(&self, cx: &App) -> Vec<FilterValue> {
        let provided: Vec<FilterValue> =
            self.provided(cx).into_iter().filter(|p| !self.overridden.contains(&p.kind)).collect();
        let mut out: Vec<FilterValue> =
            self.selected.iter().filter(|v| !provided.iter().any(|p| p.kind == v.kind)).cloned().collect();
        out.extend(provided);
        out
    }

    pub(crate) fn option_state(&self, kind: &str, option: &str, cx: &App) -> Option<bool> {
        if self.is_locked(kind, cx) {
            return self.provided(cx).iter().any(|p| p.kind == kind && p.option == option).then_some(false);
        }
        self.selected.iter().find(|v| v.kind == kind && v.option == option).map(|v| v.negative)
    }

    pub(crate) fn toggle_option(&mut self, kind: &str, option: &str, negative: bool, cx: &mut Context<Self>) {
        match self.selected.iter().position(|v| v.kind == kind && v.option == option) {
            Some(i) if self.selected[i].negative == negative => {
                self.selected.remove(i);
            }
            Some(i) => self.selected[i].negative = negative,
            None => self.selected.push(FilterValue::new(kind, option, negative)),
        }
        self.changed(cx);
    }

    pub(crate) fn clear_section(&mut self, kind: &str, cx: &mut Context<Self>) {
        self.selected.retain(|v| v.kind != kind);
        if kind == "compatible_dependency_project_ids" {
            self.dep_names.clear();
        }
        self.changed(cx);
    }

    pub(crate) fn selected_count(&self, kind: &str) -> usize {
        self.selected.iter().filter(|v| v.kind == kind).count()
    }

    pub(crate) fn set_hide_installed(&mut self, value: bool, cx: &mut Context<Self>) {
        self.hide_installed = value;
        self.changed(cx);
    }

    pub(crate) fn hide_installed(&self) -> bool {
        self.hide_installed
    }

    pub(crate) fn project_type(&self) -> &str {
        &self.project_type
    }

    pub(crate) fn instance(&self) -> Option<&String> {
        self.instance.as_ref()
    }

    pub(crate) fn add_dependency(&mut self, hit: &Hit, cx: &mut Context<Self>) {
        let kind = "compatible_dependency_project_ids";
        if !self.selected.iter().any(|v| v.kind == kind && v.option == hit.project_id) {
            self.selected.push(FilterValue::new(kind, &hit.project_id, false));
            self.dep_names.push((hit.project_id.clone(), hit.name.clone(), hit.icon_url.clone()));
        }
        self.dep_results.clear();
        self.dep_search.update(cx, |input, cx| input.set_text("", cx));
        self.changed(cx);
    }

    pub(crate) fn remove_dependency(&mut self, id: &str, cx: &mut Context<Self>) {
        self.selected.retain(|v| !(v.kind == "compatible_dependency_project_ids" && v.option == id));
        self.dep_names.retain(|(i, _, _)| i != id);
        self.changed(cx);
    }

    fn search_dependencies(&mut self, cx: &mut Context<Self>) {
        self.dep_seq += 1;
        let seq = self.dep_seq;
        let query = self.dep_search.read(cx).text().trim().to_string();
        if query.is_empty() {
            self.dep_results.clear();
            cx.notify();
            return;
        }
        let kind = if self.project_type == "modpack" { "mod" } else { &self.project_type };
        let filter = filters::encode(&format!("project_types = `{kind}`"));
        let params = format!("?limit=5&index=relevance&query={}&new_filters={filter}", filters::encode(&query));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            if this.update(cx, |this, _| this.dep_seq != seq).unwrap_or(true) {
                return;
            }
            let result = crate::backend::run(async move { theseus::cache::get_search_results_v3(&params, None).await }).await;
            let _ = this.update(cx, |this, cx| {
                if this.dep_seq != seq {
                    return;
                }
                this.dep_results = result
                    .ok()
                    .flatten()
                    .map(|r| r.result.hits.into_iter().filter_map(|h| serde_json::from_value(h).ok()).collect())
                    .unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn changed(&mut self, cx: &mut Context<Self>) {
        self.page = 1;
        self.refresh(cx);
        cx.notify();
    }

    fn hidden_ids(&self, cx: &App) -> Vec<String> {
        if !self.hide_installed {
            return Vec::new();
        }
        if self.instance.is_some() {
            return self.installed_ids.clone();
        }
        self.store
            .read(cx)
            .instances
            .iter()
            .filter_map(|meta| match &meta.link {
                InstanceLink::ModrinthModpack { project_id, .. } => Some(project_id.clone()),
                _ => None,
            })
            .collect()
    }

    fn params(&self, cx: &App) -> Option<String> {
        let tags = data::tags(cx)?;
        let types = filters::filter_types(&self.project_type, &tags);
        let values = self.effective_filters(cx);
        let expression = filters::new_filters(&self.project_type, &types, &values, &self.hidden_ids(cx));
        let mut params = vec![format!("limit={}", self.limit), format!("index={}", sorts()[self.sort].0)];
        let query = self.search.read(cx).text().trim().to_string();
        if !query.is_empty() {
            params.push(format!("query={}", filters::encode(&query)));
        }
        params.push(format!("new_filters={}", filters::encode(&expression)));
        if self.page > 1 {
            params.push(format!("offset={}", (self.page - 1) * self.limit));
        }
        Some(format!("?{}", params.join("&")))
    }

    fn refresh_debounced(&mut self, cx: &mut Context<Self>) {
        self.seq += 1;
        let seq = self.seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update(cx, |this, cx| {
                if this.seq == seq {
                    this.refresh(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.seq += 1;
        let seq = self.seq;
        let Some(params) = self.params(cx) else {
            self.loading = true;
            self.waiting_for_tags = true;
            return;
        };
        self.waiting_for_tags = false;
        self.loading = true;
        let task = crate::backend::run(async move { theseus::cache::get_search_results_v3(&params, None).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.seq != seq {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(Some(results)) => {
                        this.offline = false;
                        this.total = results.result.total_hits;
                        this.hits = results
                            .result
                            .hits
                            .into_iter()
                            .filter_map(|hit| match serde_json::from_value::<Hit>(hit) {
                                Ok(hit) => Some(hit),
                                Err(error) => {
                                    tracing::warn!("skipping search hit: {error}");
                                    None
                                }
                            })
                            .collect();
                    }
                    Ok(None) => {
                        this.hits.clear();
                        this.total = 0;
                    }
                    Err(error) => {
                        tracing::error!("search failed: {error:#}");
                        this.offline = this.store.read(cx).offline;
                        this.hits.clear();
                        this.total = 0;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_page(&mut self, page: u32, cx: &mut Context<Self>) {
        self.page = page.max(1);
        self.refresh(cx);
        cx.notify();
    }

    fn page_count(&self) -> u32 {
        self.total.div_ceil(self.limit.max(1))
    }

    fn visible_tabs(&self, cx: &App) -> Vec<(&'static str, String)> {
        let meta = self.instance.as_ref().and_then(|id| self.store.read(cx).instance(id));
        project_types()
            .into_iter()
            .filter(|(id, _)| match meta {
                None => true,
                Some(meta) => {
                    let loader = meta.applied_content_set.loader.as_str();
                    match *id {
                        "modpack" | "server" => false,
                        "mod" => loader != "vanilla",
                        "datapack" => version_at_least(&meta.applied_content_set.game_version, 13),
                        _ => true,
                    }
                }
            })
            .collect()
    }

    fn toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.visible_tabs(cx);
        let selected = tabs.iter().position(|(id, _)| *id == self.project_type).unwrap_or(0);
        let instance = self.instance.clone();
        let tab_ids: Vec<&'static str> = tabs.iter().map(|(id, _)| *id).collect();
        let weak = cx.weak_entity();
        let mut tab_bar = crate::ui::Tabs::new("project-types", selected).style(TabsStyle::Toolbar).on_select(
            move |i, _, _, cx| {
                if let Some(id) = tab_ids.get(i) {
                    let route = Route::Browse { project_type: SharedString::from(id.to_string()), instance: instance.clone() };
                    crate::shell::replace_route(route.clone(), cx);
                    let _ = weak.update(cx, |this, cx| this.accepts(&route, cx));
                }
            },
        );
        for (id, _) in &tabs {
            let label = match *id {
                "modpack" => fl!("app-browse-project-type-modpacks"),
                "mod" => fl!("app-browse-project-type-mods"),
                "resourcepack" => fl!("app-browse-project-type-resource-packs"),
                "datapack" => fl!("app-browse-project-type-data-packs"),
                "shader" => fl!("app-browse-project-type-shaders"),
                "plugin" => fl!("app-browse-project-type-plugins"),
                _ => fl!("app-browse-project-type-servers"),
            };
            tab_bar = tab_bar.tab(label, None);
        }
        let sort = self.sort;
        let limit = self.limit;
        let page = self.page;
        let pages = self.page_count();
        let weak = cx.weak_entity();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .when(tabs.len() > 1, |el| el.child(div().flex().child(tab_bar)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(div().flex_1().min_w(px(192.)).child(InputFrame::new(&self.search).icon("search").medium()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                Button::new("results-per-page")
                                    .label(limit.to_string())
                                    .icon("list-ordered")
                                    .trailing_icon("chevrons-up-down")
                                    .size(ButtonSize::Lg)
                                    .tooltip(fl!("browse-results-per-page"))
                                    .on_click({
                                        let weak = weak.clone();
                                        move |event, _, cx| {
                                            let items = PAGE_SIZES
                                                .into_iter()
                                                .map(|size| {
                                                    let weak = weak.clone();
                                                    MenuItem::new(size.to_string(), move |_, cx| {
                                                        let _ = weak.update(cx, |this, cx| {
                                                            this.limit = size;
                                                            this.changed(cx);
                                                        });
                                                    })
                                                    .checked(size == limit)
                                                })
                                                .collect();
                                            open_menu(event.position(), Anchor::TopLeft, items, cx);
                                        }
                                    }),
                            )
                            .child(
                                Button::new("sort")
                                    .label(sorts()[sort].1.clone())
                                    .icon("arrow-up-down")
                                    .trailing_icon("chevrons-up-down")
                                    .size(ButtonSize::Lg)
                                    .on_click({
                                        let weak = weak.clone();
                                        move |event, _, cx| {
                                            let items = sorts()
                                                .into_iter()
                                                .enumerate()
                                                .map(|(i, (_, label))| {
                                                    let weak = weak.clone();
                                                    MenuItem::new(label, move |_, cx| {
                                                        let _ = weak.update(cx, |this, cx| {
                                                            this.sort = i;
                                                            this.changed(cx);
                                                        });
                                                    })
                                                    .checked(i == sort)
                                                })
                                                .collect();
                                            open_menu(event.position(), Anchor::TopLeft, items, cx);
                                        }
                                    }),
                            )
                            .child(Pagination::new("top-pagination", page, pages, {
                                let weak = weak.clone();
                                move |p, _, cx| {
                                    let _ = weak.update(cx, |this, cx| this.set_page(p, cx));
                                }
                            })),
                    ),
            )
    }

    fn install_header(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = cx.theme().clone();
        let meta = self.instance.as_ref().and_then(|id| self.store.read(cx).instance(id))?.clone();
        let id = meta.instance.id.clone();
        let loader = meta.applied_content_set.loader.as_str();
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .mb(px(8.))
                .child(
                    Button::icon_button("back-to-instance", "left-arrow", &fl!("app-project-install-context-back-to-instance"))
                        .size(ButtonSize::Xl)
                        .on_click(move |_, _, cx| {
                            crate::shell::navigate(Route::Instance { id: id.clone(), tab: Default::default() }, cx)
                        }),
                )
                .child(
                    Avatar::new(AvatarSource::from_icon(meta.instance.icon_path.as_deref()), px(64.))
                        .tint_by(meta.instance.id.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_2xl_tw()
                                .line_height(px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.contrast)
                                .child(meta.instance.name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_color(t.base)
                                .font_weight(FontWeight::MEDIUM)
                                .when_some(crate::ui::loader_icon(loader), |el, icon| {
                                    el.child(icon_sized(&icon, px(20.), t.secondary))
                                })
                                .child(format!("{} {}", loader_label(loader), meta.applied_content_set.game_version)),
                        ),
                )
                .into_any_element(),
        )
    }

    fn result_card(&self, hit: &Hit, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let instance = self.instance.clone();
        let route_id: SharedString = hit.slug.clone().unwrap_or_else(|| hit.project_id.clone()).into();
        let group: SharedString = format!("card-{index}").into();
        let is_server = self.project_type == "server";
        let environment = (self.project_type == "mod" || self.project_type == "modpack")
            .then(|| hit.environment())
            .flatten()
            .and_then(|e| environment_tag(&e));
        let deprioritized: Vec<String> = self
            .selected
            .iter()
            .filter(|v| !v.negative && v.kind.starts_with("category_"))
            .map(|v| v.option.clone())
            .collect();
        let exclude_loaders = self.is_locked("mod_loader", cx);
        let tags_all = sort_tags_for_display(&hit.tags(true));
        let visible_tags: Vec<String> = tags_all
            .iter()
            .filter(|tag| !deprioritized.contains(tag))
            .filter(|tag| !(exclude_loaders && crate::ui::is_loader(tag)))
            .take(4 + usize::from(environment.is_none()))
            .cloned()
            .collect();
        let overflow = hit.tags(false).iter().filter(|t| !visible_tags.contains(t)).count();

        // Install action.
        let target = InstallTarget {
            project_id: hit.project_id.clone(),
            project_type: if is_server { "server".into() } else { self.project_type.clone() },
            title: hit.name.clone(),
            icon_url: hit.icon_url.clone(),
        };
        let installed = self.installed_ids.contains(&hit.project_id)
            || install::is_installed(&hit.project_id, if self.project_type == "modpack" { None } else { instance.as_deref() }, cx);
        let installing = install::is_installing(&hit.project_id, if self.project_type == "modpack" { None } else { instance.as_deref() }, cx);
        let label = if installed && (instance.is_some()) {
            fl!("instances-content-install-installed-badge")
        } else if installing {
            fl!("app-instance-card-installing")
        } else if self.project_type == "modpack" || instance.is_some() {
            fl!("instances-content-install-install-button")
        } else {
            fl!("app-browse-add-to-an-instance")
        };
        let modpack_filters = (self.project_type == "modpack" && instance.is_none()).then(|| {
            let filters: Vec<FilterValue> = self.effective_filters(cx).into_iter().filter(|f| !f.negative).collect();
            let pick = |kind: &str| -> Vec<String> {
                let mut values: Vec<String> = Vec::new();
                for f in filters.iter().filter(|f| f.kind == kind) {
                    if !values.contains(&f.option) {
                        values.push(f.option.clone());
                    }
                }
                values
            };
            (pick("game_version"), pick("modpack_loader"))
        });
        let action = (!is_server).then(|| {
            let target = target.clone();
            let instance = instance.clone();
            Button::new(SharedString::from(format!("install-{}", hit.project_id)))
                .label(label)
                .icon(if installed && instance.is_some() { "check" } else if installing { "spinner" } else { "plus" })
                .kind(ButtonKind::Outlined(Some(ButtonColor::Brand)))
                .disabled(installing || (installed && instance.is_some()))
                .on_click(move |_, window, cx| match &modpack_filters {
                    Some((game_versions, loaders)) => {
                        install::install_modpack_matching(target.clone(), game_versions.clone(), loaders.clone(), window, cx)
                    }
                    None => install::install(target.clone(), instance.clone(), None, false, window, cx),
                })
        });

        let author = hit.organization.clone().unwrap_or_else(|| hit.author.clone());
        let org_link = hit.organization_id.clone().map(|id| format!("https://modrinth.com/organization/{id}"));
        let date = if sorts()[self.sort].0 == "newest" { hit.date_created } else { hit.date_modified };
        let date_label = date.map(|d| crate::ui::capitalize(&relative_time(d, false)));
        let date_icon = if sorts()[self.sort].0 == "newest" { "calendar" } else { "history" };

        let stat = |icon: &str, value: u64, tooltip: String| {
            div()
                .id(SharedString::from(format!("{icon}-{index}")))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .tooltip_text(tooltip)
                .child(icon_sized(icon, px(20.), t.secondary))
                .child(compact_number(value))
        };

        let info = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(20.))
                    .line_height(px(20.))
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(20.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .group_hover(group.clone(), |s| s.text_decoration_1())
                            .child(hit.name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(4.))
                            .text_color(t.secondary)
                            .child("by")
                            .child(
                                div()
                                    .id(SharedString::from(format!("author-{index}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .when_some(org_link, |el, link| {
                                        el.cursor_pointer()
                                            .hover(|s| s.text_decoration_1())
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                let _ = open::that_detached(&link);
                                            })
                                            .child(author.clone())
                                            .child(icon_sized("external", px(16.), t.secondary))
                                    })
                                    .when(hit.organization_id.is_none(), |el| el.child(author.clone())),
                            ),
                    ),
            )
            .child(
                div()
                    .line_height(px(18.))
                    .text_color(t.base)
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(hit.summary.clone()),
            );

        let mut tags_row = div().flex().flex_wrap().items_center().gap(px(4.));
        if is_server && let Some(players) = hit.online_players() {
            tags_row = tags_row.child(
                TagItem::new(fl!("project-online-player-count", count = players))
                    .prefix(div().size(px(8.)).rounded_full().bg(t.green)),
            );
        }
        if let Some((icon, label)) = environment {
            tags_row = tags_row.child(TagItem::new(label).icon(icon));
        }
        for tag in &visible_tags {
            tags_row = tags_row.child(TagItem::tag(tag, true, cx));
        }
        if overflow > 0 {
            tags_row = tags_row.child(TagItem::new(format!("+{overflow}")));
        }

        let has_action = action.is_some();
        let right = div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(12.))
            .flex_none()
            .when_some(action, |el, a| el.child(a))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .when(has_action, |el| el.mt(px(8.)))
                    .when(!is_server, |el| {
                        el.child(stat("download", hit.downloads, fl!("project-download-count-tooltip", count = hit.downloads)))
                    })
                    .child(stat("heart", hit.follows, fl!("project-follower-count-tooltip", count = hit.follows))),
            )
            .when_some(date_label, |el, label| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(20.))
                        .child(icon_sized(date_icon, px(20.), t.secondary))
                        .child(label),
                )
            });

        div()
            .id(SharedString::from(format!("result-{}", hit.project_id)))
            .group(group)
            .flex()
            .gap(px(12.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(t.surface_4)
            .bg(t.surface_3)
            .shadow(super::home::card_shadow())
            .text_color(t.base)
            .cursor_pointer()
            .hover(|s| s.bg(t.hover(t.surface_3)).border_color(t.hover(t.surface_4)))
            .on_click(move |_, _, cx| {
                crate::shell::navigate(Route::Project { id: route_id.clone(), tab: ProjectTab::Description, instance: instance.clone() }, cx)
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .gap(px(12.))
                            .child(Avatar::new(AvatarSource::from_icon(hit.icon_url.as_deref()), px(64.)).radius(px(12.)))
                            .child(info),
                    )
                    .child(div().flex_1())
                    .child(tags_row),
            )
            .child(right)
            .into_any_element()
    }
}

fn version_at_least(version: &str, minor: u32) -> bool {
    let mut parts = version.split('.');
    match (parts.next().and_then(|m| m.parse::<u32>().ok()), parts.next().and_then(|m| m.parse::<u32>().ok())) {
        (Some(1), Some(m)) => m >= minor,
        (Some(major), _) => major > 1,
        _ => true,
    }
}

/// `ProjectCardEnvironment`: the icon and label for a v3 environment value.
fn environment_tag(environment: &str) -> Option<(&'static str, String)> {
    Some(match environment {
        "client_or_server" | "client_or_server_prefers_both" => ("globe", fl!("project-card-environment-client-or-server")),
        "client_and_server" => ("globe", fl!("project-card-environment-client-and-server")),
        "client_only" | "client_only_server_optional" => ("client", fl!("project-card-environment-client")),
        "server_only" | "server_only_client_optional" => ("server", fl!("project-card-environment-server")),
        "singleplayer_only" => ("user", fl!("project-card-environment-singleplayer")),
        "dedicated_server_only" => ("server", fl!("project-card-environment-dedicated-server")),
        _ => return None,
    })
}

impl Render for BrowsePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        if self.waiting_for_tags && data::tags(cx).is_some() {
            self.refresh(cx);
        }
        let header = self.install_header(cx);
        let toolbar = self.toolbar(cx).into_any_element();
        let results: AnyElement = if self.loading && self.hits.is_empty() {
            div().py(px(48.)).flex().justify_center().child(spinner("browse-loading", px(32.), t.secondary)).into_any_element()
        } else if self.hits.is_empty() {
            let message = if self.offline {
                fl!("browse-offline")
            } else {
                fl!("browse-no-results")
            };
            div().pt(px(12.)).flex().justify_center().text_color(t.base).child(message).into_any_element()
        } else {
            let hits = self.hits.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(hits.iter().enumerate().map(|(i, hit)| self.result_card(hit, i, cx)))
                .into_any_element()
        };
        let page = self.page;
        let pages = self.page_count();
        let weak = cx.weak_entity();
        let root = div()
            .id("browse")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .p(px(24.))
                    .children(header)
                    .child(toolbar)
                    .child(results)
                    .child(div().flex().justify_end().child(Pagination::new("bottom-pagination", page, pages, move |p, _, cx| {
                        let _ = weak.update(cx, |this, cx| this.set_page(p, cx));
                    }))),
            );
        crate::ui::with_scrollbar(root, "browse-scrollbar", None, crate::ui::ScrollbarStyle::Native, window, cx)
    }
}
