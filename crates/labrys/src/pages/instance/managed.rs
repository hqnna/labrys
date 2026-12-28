//! The modpack's managed content: `ManagedContentCard` above the Content tab and
//! `ManagedContentModal` ("Modpack content").

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, AppContext as _, Bounds, ClickEvent, ClipboardItem, Context, Entity, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};
use theseus::data::LinkedModpackInfo;
use theseus::prelude::{ContentItem, OwnerType, ProjectType};

use crate::router::{ProjectTab, Route};
use crate::theme::ActiveTheme as _;
use super::content::SortField;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonKind, ButtonSize, Checkbox, InputEvent, InputFrame, MenuItem, ModalFrame,
    TabsStyle, TextInput, Toggle, TooltipExt as _, icon_sized, open_menu, open_modal, spinner, time_ago,
};

/// What the card shows: the linked modpack and how much content it provides.
#[derive(Clone)]
pub struct Managed {
    pub info: LinkedModpackInfo,
    pub counts: HashMap<ProjectType, u32>,
}

/// `getLinkedModpackInfo` and the per-type counts, for a modpack-linked instance.
pub async fn load(instance_id: String) -> anyhow::Result<Option<Managed>> {
    let Some(info) = theseus::instance::get_linked_modpack_info(&instance_id, None).await? else {
        return Ok(None);
    };
    let counts = theseus::instance::get_linked_modpack_content_counts(&instance_id).await.unwrap_or_default();
    Ok(Some(Managed { info, counts }))
}

const TYPES: [ProjectType; 4] = [ProjectType::Mod, ProjectType::ResourcePack, ProjectType::DataPack, ProjectType::ShaderPack];

fn type_icon(t: ProjectType) -> &'static str {
    match t {
        ProjectType::Mod => "box",
        ProjectType::ResourcePack => "paintbrush",
        ProjectType::DataPack => "braces",
        ProjectType::ShaderPack => "glasses",
    }
}

/// `formatProjectTypeSentence`: "41 mods", "1 resource pack".
fn count_label(t: ProjectType, n: u32, title: bool) -> String {
    let kind = match t {
        ProjectType::Mod => "mod",
        ProjectType::ResourcePack => "resourcepack",
        ProjectType::DataPack => "datapack",
        ProjectType::ShaderPack => "shader",
    };
    let word = if title { crate::i18n::project_type_title(kind, n) } else { crate::i18n::project_type_sentence(kind, n) };
    format!("{} {word}", crate::i18n::format_number(n))
}

/// The counts row ("41 mods • 3 resource packs").
fn summary(counts: &HashMap<ProjectType, u32>, title: bool, t: &crate::theme::Theme) -> AnyElement {
    let mut row = div().flex().flex_wrap().items_center().gap_y(px(8.)).text_color(t.secondary);
    let mut first = true;
    for kind in TYPES {
        let n = counts.get(&kind).copied().unwrap_or(0);
        if n == 0 {
            continue;
        }
        if !first {
            row = row.child(div().mx(px(8.)).size(px(4.)).rounded_full().bg(t.surface_5));
        }
        first = false;
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .child(icon_sized(type_icon(kind), px(20.), t.secondary))
                .child(div().font_weight(FontWeight::MEDIUM).child(count_label(kind, n, title))),
        );
    }
    if first {
        return div().font_weight(FontWeight::MEDIUM).text_color(t.secondary).child(fl!("content-managed-card-summary-no-provided-content")).into_any_element();
    }
    row.into_any_element()
}

/// `ManagedContentCard` for a modpack. `updating` disables it while a version switch runs.
pub fn card(
    instance_id: &str,
    managed: &Managed,
    updating: bool,
    on_switch: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let t = cx.theme().clone();
    let project = &managed.info.project;
    let project_route = Route::Project { id: project.id.clone().into(), tab: ProjectTab::Description, instance: None };
    let version_route = managed.info.version.as_ref().map(|v| Route::Project {
        id: project.id.clone().into(),
        tab: ProjectTab::Version(v.id.clone().into()),
        instance: None,
    });
    let icon_route = project_route.clone();
    let view_id = instance_id.to_string();
    let settings_id = instance_id.to_string();
    let modal_info = managed.clone();
    let header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .min_h(px(94.))
        .px(px(18.))
        .py(px(16.))
        .rounded_t(px(19.))
        .bg(t.surface_3)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(16.))
                .pl(px(2.))
                .child(
                    div()
                        .id("managed-icon")
                        .flex_none()
                        .cursor_pointer()
                        .on_click(move |_, _, cx| crate::shell::navigate(icon_route.clone(), cx))
                        .child(Avatar::new(AvatarSource::from_icon(project.icon_url.as_deref()), px(64.)).tint_by(project.title.clone())),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(24.))
                                .line_height(px(32.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.contrast)
                                .child(fl!("hosting-content-managed-content-modpack-header")),
                        )
                        .child(summary(&managed.counts, false, &t)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Button::new("managed-view")
                        .label(fl!("content-managed-card-view-content"))
                        .icon("eye")
                        .size(ButtonSize::Lg)
                        .disabled(updating)
                        .on_click(move |_, _, cx| {
                            let (id, info) = (view_id.clone(), modal_info.clone());
                            let modal = cx.new(|cx| ManagedContentModal::new(id, info, cx));
                            open_modal(modal, cx);
                        }),
                )
                .child(
                    Button::icon_button("managed-settings", "wrench", &fl!("content-managed-card-settings"))
                        .kind(ButtonKind::Outlined(None))
                        .size(ButtonSize::Lg)
                        .tooltip(fl!("content-managed-card-settings"))
                        .disabled(updating)
                        .on_click(move |_, _, cx| super::settings::open_installation(&settings_id, cx)),
                ),
        );

    let manager_name = project.title.clone();
    let version = managed.info.version.clone();
    let footer = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .min_h(px(56.))
        .px(px(18.))
        .py(px(16.))
        .rounded_b(px(19.))
        .bg(t.surface_2)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.secondary)
        .child(
            div()
                .flex()
                .flex_wrap()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.))
                        .child(icon_sized("lock", px(20.), t.secondary).flex_none())
                        .child(div().whitespace_nowrap().child(fl!("content-managed-card-provided-by")))
                        .child(
                            div()
                                .id("managed-provider")
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(6.))
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .on_click(move |_, _, cx| crate::shell::navigate(project_route.clone(), cx))
                                .child(
                                    Avatar::new(AvatarSource::from_icon(project.icon_url.as_deref()), px(24.))
                                        .radius(px(6.))
                                        .tint_by(manager_name.clone()),
                                )
                                .child(div().truncate().child(manager_name.clone())),
                        ),
                )
                .when_some(version, |el, version| {
                    let published = version.date_published;
                    el.child(div().size(px(4.)).rounded_full().bg(t.surface_5)).child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .id("managed-version")
                                    .whitespace_nowrap()
                                    .when_some(version_route, |el, route| {
                                        el.cursor_pointer()
                                            .hover(|s| s.underline())
                                            .on_click(move |_, _, cx| crate::shell::navigate(route.clone(), cx))
                                    })
                                    .child(version.version_number.clone()),
                            )
                            .child(div().size(px(4.)).rounded_full().bg(t.surface_5))
                            .child(
                                div()
                                    .id("managed-updated")
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .whitespace_nowrap()
                                    .tooltip_text(
                                        crate::i18n::format_date(published, crate::i18n::DateStyle::LongWithTime),
                                    )
                                    .child(icon_sized("clock", px(20.), t.secondary))
                                    .child(fl!("content-managed-card-updated", time = time_ago(published))),
                            ),
                    )
                }),
        )
        .when(managed.info.version.is_some(), |el| {
            el.child(
                Button::new("managed-switch")
                    .label(if updating { fl!("content-managed-card-updating") } else { fl!("content-managed-card-switch-version") })
                    .icon("arrow-left-right")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(updating)
                    .when(updating, |b| b.custom(spinner("managed-switch-spin", px(20.), t.secondary)))
                    .on_click(move |_, window, cx| on_switch(window, cx)),
            )
        });

    div()
        .flex()
        .flex_col()
        .rounded(px(20.))
        .border_1()
        .border_color(t.surface_4)
        .overflow_hidden()
        .shadow(vec![gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.12)).blur_radius(px(1.))])
        .child(header)
        .child(div().h(px(1.)).bg(t.surface_4))
        .child(footer)
        .into_any_element()
}

/// The `useContentMetadataFilters` categories the instance's modal offers (`showUpdates: false`,
/// no "Enabled for", no shared content). "Warnings" is left out: its values come from
/// `pack_client_retained` / `pack_client_depends`, which instance content never carries, so the
/// original always hides it here.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
enum FilterKey {
    Environment,
    Category,
    State,
    OpenSource,
    External,
}

const FILTER_KEYS: [FilterKey; 5] =
    [FilterKey::Environment, FilterKey::Category, FilterKey::State, FilterKey::OpenSource, FilterKey::External];

/// `openSourceLicenseIds`.
const OPEN_SOURCE_LICENSES: &[&str] = &[
    "0BSD", "AFL-3.0", "AGPL-3.0", "Apache-2.0", "Artistic-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSL-1.0",
    "CDDL-1.0", "ECL-2.0", "EPL-1.0", "EPL-2.0", "EUPL-1.1", "EUPL-1.2", "GPL-2.0", "GPL-3.0", "ISC", "LGPL-2.1",
    "LGPL-3.0", "MIT", "MPL-2.0", "NCSA", "OSL-3.0", "PostgreSQL", "Python-2.0", "Unlicense", "UPL-1.0", "Zlib",
];

/// `environmentFilterMessages`, in `ENVIRONMENT_FILTER_VALUES` order.
fn environment_options() -> [(&'static str, String); 4] {
    [
        ("client", fl!("project-environment-client-only-title")),
        ("server", fl!("project-environment-dedicated-server-only-title")),
        ("client_and_server", fl!("project-card-environment-client-and-server")),
        ("singleplayer", fl!("project-environment-singleplayer-only-title")),
    ]
}

impl FilterKey {
    fn label(self) -> String {
        match self {
            Self::Environment => fl!("search-filter_type-environment"),
            Self::Category => fl!("content-metadata-filter-category"),
            Self::State => fl!("content-metadata-filter-state"),
            Self::OpenSource => fl!("content-metadata-filter-open-source"),
            Self::External => fl!("content-metadata-filter-source-external"),
        }
    }

    /// Direct categories toggle from the add menu without a submenu.
    fn direct(self) -> bool {
        matches!(self, Self::OpenSource | Self::External)
    }

    /// `definition.values(item)`: `(value, label)` pairs.
    fn values(self, item: &ContentItem) -> Vec<(String, String)> {
        let one = |value: &str, label: &str| vec![(value.to_string(), label.to_string())];
        match self {
            Self::Environment => {
                use theseus::prelude::VersionEnvironment as E;
                let value = match item.environment {
                    Some(E::ClientOnly) => "client",
                    Some(E::ServerOnly | E::DedicatedServerOnly) => "server",
                    Some(
                        E::ClientAndServer
                        | E::ClientOnlyServerOptional
                        | E::ServerOnlyClientOptional
                        | E::ClientOrServer
                        | E::ClientOrServerPrefersBoth,
                    ) => "client_and_server",
                    Some(E::SingleplayerOnly) => "singleplayer",
                    _ => return Vec::new(),
                };
                let label = environment_options().into_iter().find(|(v, _)| *v == value).map(|(_, l)| l).unwrap_or_default();
                one(value, &label)
            }
            Self::Category => {
                let Some(project) = &item.project else { return Vec::new() };
                let mut seen = HashSet::new();
                project
                    .categories
                    .iter()
                    .chain(&project.additional_categories)
                    .filter(|c| seen.insert(c.as_str()) && !crate::ui::is_loader(c))
                    .map(|c| (c.clone(), crate::ui::format_category(c)))
                    .collect()
            }
            Self::State => {
                if item.enabled {
                    one("enabled", &fl!("instances-managed-content-modal-enabled"))
                } else {
                    one("disabled", &fl!("instances-managed-content-modal-disabled"))
                }
            }
            Self::OpenSource => {
                let open = item.project.as_ref().is_some_and(|p| {
                    let id = p.license.id.strip_suffix("-only").or(p.license.id.strip_suffix("-or-later")).unwrap_or(&p.license.id);
                    OPEN_SOURCE_LICENSES.contains(&id)
                });
                if open { one("open_source", &fl!("content-metadata-filter-open-source")) } else { Vec::new() }
            }
            Self::External => {
                if item.project.is_none() { one("external", &fl!("content-metadata-filter-source-external")) } else { Vec::new() }
            }
        }
    }

    /// `metadataFilterCategories`: fixed options, or the values found in `items` minus those every
    /// item shares, sorted by label.
    fn options(self, items: &[&ContentItem]) -> Vec<(String, String)> {
        if self == Self::Environment {
            return environment_options().iter().map(|(v, l)| (v.to_string(), l.to_string())).collect();
        }
        let mut options: Vec<(String, String)> = Vec::new();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for item in items {
            let mut seen = HashSet::new();
            for (value, label) in self.values(item) {
                if !seen.insert(value.clone()) {
                    continue;
                }
                if !options.iter().any(|(v, _)| *v == value) {
                    options.push((value.clone(), label));
                }
                *counts.entry(value).or_default() += 1;
            }
        }
        options.retain(|(v, _)| counts.get(v).copied() != Some(items.len()));
        options.sort_by_key(|(_, label)| label.to_lowercase());
        options
    }
}

/// The add menu's categories and their options for the active type, in definition order;
/// categories without options are dropped.
type Categories = Vec<(FilterKey, Vec<(String, String)>)>;

/// `ManagedContentModal` ("Modpack content"): the modpack's own files with type tabs, search,
/// sort, quick filters, a selection column with bulk enable/disable, toggles and row menus.
pub struct ManagedContentModal {
    instance_id: String,
    managed: Managed,
    items: Option<Result<Vec<ContentItem>, String>>,
    active: ProjectType,
    search: Entity<TextInput>,
    busy: HashSet<String>,
    sort: SortField,
    ascending: bool,
    /// `metadataFiltersByType`: selected values per category, per content type.
    filters: HashMap<ProjectType, BTreeMap<FilterKey, Vec<String>>>,
    /// Selected rows, by file path.
    selected: HashSet<String>,
    /// `(label with "{}" for progress, done, total)` while a bulk toggle runs.
    bulk: Option<(String, usize, usize)>,
    sort_bounds: Rc<Cell<Bounds<Pixels>>>,
    filter_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl ManagedContentModal {
    fn new(instance_id: String, managed: Managed, cx: &mut Context<Self>) -> Self {
        let active = TYPES.into_iter().find(|t| managed.counts.get(t).copied().unwrap_or(0) > 0).unwrap_or(ProjectType::Mod);
        let search = cx.new(|cx| TextInput::new(fl!("collection-widget-search-placeholder"), cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let mut modal = Self {
            instance_id,
            managed,
            items: None,
            active,
            search,
            busy: HashSet::new(),
            sort: SortField::Name,
            ascending: true,
            filters: HashMap::new(),
            selected: HashSet::new(),
            bulk: None,
            sort_bounds: Default::default(),
            filter_bounds: Default::default(),
        };
        modal.reload(cx);
        modal
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let id = self.instance_id.clone();
        let task = crate::backend::run(async move { Ok(theseus::instance::get_linked_modpack_content(&id, None).await?) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if let Ok(items) = &result {
                    let paths: HashSet<&String> = items.iter().map(|i| &i.file_path).collect();
                    this.selected.retain(|p| paths.contains(p));
                }
                this.items = Some(result.map_err(|e| format!("{e:#}")));
                cx.notify();
            })
        })
        .detach();
    }

    fn all_items(&self) -> &[ContentItem] {
        self.items.as_ref().and_then(|r| r.as_ref().ok()).map(Vec::as_slice).unwrap_or(&[])
    }

    fn toggle(&mut self, path: String, enable: bool, cx: &mut Context<Self>) {
        self.busy.insert(path.clone());
        cx.notify();
        let id = self.instance_id.clone();
        let p = path.clone();
        let task = crate::backend::run(async move {
            theseus::instance::toggle_disable_project(&id, &p, Some(enable)).await?;
            Ok(())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.busy.remove(&path);
                if let Err(error) = result {
                    super::show_error(&fl!("labrys-instance-managed-couldnt-change-the-project"), &error, cx);
                }
                this.reload(cx);
            })
        })
        .detach();
    }

    /// The selection bar's Enable/Disable (`bulk:enable` / `bulk:disable`), one file at a time.
    fn bulk_toggle(&mut self, enable: bool, cx: &mut Context<Self>) {
        if self.bulk.is_some() {
            return;
        }
        let paths: Vec<String> = self
            .all_items()
            .iter()
            .filter(|i| self.selected.contains(&i.file_path) && i.enabled != enable)
            .map(|i| i.file_path.clone())
            .collect();
        self.selected.clear();
        if paths.is_empty() {
            cx.notify();
            return;
        }
        let total = paths.len();
        let verb = if enable { fl!("labrys-instance-managed-enabling") } else { fl!("labrys-instance-managed-disabling") };
        let noun = crate::i18n::project_type_sentence("project", total as f64);
        self.bulk = Some((fl!("labrys-bulk-progress", verb = verb, progress = "{}", total = total, contentType = noun), 0, total));
        cx.notify();
        let id = self.instance_id.clone();
        cx.spawn(async move |this, cx| {
            for (i, path) in paths.into_iter().enumerate() {
                let id = id.clone();
                let result = crate::backend::run(async move {
                    theseus::instance::toggle_disable_project(&id, &path, Some(enable)).await.map(|_| ())
                })
                .await;
                let stop = this
                    .update(cx, |this, cx| {
                        if let Some(bulk) = &mut this.bulk {
                            bulk.1 = i + 1;
                        }
                        cx.notify();
                        if let Err(error) = &result {
                            super::show_error(&fl!("labrys-instance-managed-couldnt-finish-the-bulk-action"), error, cx);
                        }
                        result.is_err()
                    })
                    .unwrap_or(true);
                if stop {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.bulk = None;
                this.reload(cx);
            });
        })
        .detach();
    }

    fn set_locked(&mut self, path: String, locked: bool, cx: &mut Context<Self>) {
        let id = self.instance_id.clone();
        let task = crate::backend::run(async move { theseus::instance::set_project_locked(&id, &path, locked).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if let Err(error) = result {
                    super::show_error(&fl!("labrys-instance-managed-couldnt-change-the-project"), &error, cx);
                }
                this.reload(cx);
            })
        })
        .detach();
    }

    fn active_filters(&self) -> Option<&BTreeMap<FilterKey, Vec<String>>> {
        self.filters.get(&self.active)
    }

    fn selected_values(&self, key: FilterKey) -> &[String] {
        self.active_filters().and_then(|f| f.get(&key)).map(Vec::as_slice).unwrap_or(&[])
    }

    fn set_values(&mut self, key: FilterKey, values: Vec<String>) {
        let filters = self.filters.entry(self.active).or_default();
        if values.is_empty() {
            filters.remove(&key);
        } else {
            filters.insert(key, values);
        }
    }

    fn toggle_value(&mut self, key: FilterKey, value: &str) {
        let mut values = self.selected_values(key).to_vec();
        if let Some(index) = values.iter().position(|v| v == value) {
            values.remove(index);
        } else {
            values.push(value.to_string());
        }
        self.set_values(key, values);
    }

    /// `matchesSelectedFilters` + `applyMetadataFilters`: in the active type and matching every
    /// category with a selection.
    fn matches_filters(&self, item: &ContentItem) -> bool {
        item.project_type == self.active
            && self.active_filters().is_none_or(|filters| {
                filters.iter().all(|(key, selected)| {
                    selected.is_empty() || key.values(item).iter().any(|(value, _)| selected.contains(value))
                })
            })
    }

    fn categories(&self) -> Categories {
        let items: Vec<&ContentItem> = self.all_items().iter().filter(|i| i.project_type == self.active).collect();
        FILTER_KEYS.into_iter().map(|key| (key, key.options(&items))).filter(|(_, options)| !options.is_empty()).collect()
    }

    /// The `metadataFilterCategories` watcher: drops selected values no longer offered (the
    /// "Disabled" quick filter's value is always kept).
    fn prune_filters(&mut self, categories: &Categories) {
        if self.all_items().is_empty() {
            return;
        }
        let Some(filters) = self.filters.get_mut(&self.active) else { return };
        for (key, values) in filters.iter_mut() {
            let offered = categories.iter().find(|(k, _)| k == key).map(|(_, o)| o.as_slice()).unwrap_or(&[]);
            values.retain(|v| offered.iter().any(|(o, _)| o == v) || (*key == FilterKey::State && v == "disabled"));
        }
        filters.retain(|_, values| !values.is_empty());
    }

    fn matches_search(item: &ContentItem, query: &str) -> bool {
        query.is_empty()
            || super::content::title(item).to_lowercase().contains(query)
            || item.file_name.to_lowercase().contains(query)
            || item.owner.as_ref().is_some_and(|o| o.name.to_lowercase().contains(query))
    }

    fn sort_menu(&self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        super::content::open_sort_menu(
            super::content::below_end(self.sort_bounds.get()),
            self.sort,
            self.ascending,
            Rc::new(move |field, ascending, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.sort = field;
                    this.ascending = ascending;
                    cx.notify();
                });
            }),
            cx,
        );
    }

    /// `appliedFilterPreviews`: a pill per category with a selection that the quick filter doesn't
    /// already show. Direct categories read "Open source ×"; the others "Category: Adventure × ⌄"
    /// and open their options.
    fn filter_pills(&self, categories: &Categories, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.theme().clone();
        let Some(filters) = self.active_filters() else { return Vec::new() };
        let mut pills = Vec::new();
        for (key, selected) in filters {
            let key = *key;
            if selected.is_empty() || (key == FilterKey::State && selected.iter().all(|v| v == "disabled")) {
                continue;
            }
            let Some((_, options)) = categories.iter().find(|(k, _)| *k == key) else { continue };
            let clear = div()
                .id(SharedString::from(format!("managed-filter-clear-{key:?}")))
                .flex()
                .items_center()
                .justify_center()
                .p(px(2.))
                .rounded(px(4.))
                .cursor_pointer()
                .child(icon_sized("x", px(16.), t.base))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.set_values(key, Vec::new());
                    cx.notify();
                }));
            let frame = div()
                .id(SharedString::from(format!("managed-filter-{key:?}")))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .max_w(px(256.))
                .px(px(12.))
                .rounded(px(12.))
                .bg(t.surface_4)
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(t.base);
            let pill = if key.direct() {
                frame
                    .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(key.label()))
                    .child(clear)
            } else {
                let summary = if selected.len() == 1 {
                    options
                        .iter()
                        .find(|(v, _)| *v == selected[0])
                        .map_or_else(|| fl!("content-selection-bar-selected-count-simple", count = 1), |(_, l)| l.clone())
                } else {
                    fl!("content-selection-bar-selected-count-simple", count = selected.len())
                };
                let options = options.clone();
                frame
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover(t.surface_4)))
                    .on_click(cx.listener(move |this, event, _, cx| this.preview_menu(event, key, &options, cx)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(div().flex().child(
                                div().font_weight(FontWeight::MEDIUM).child(format!("{}:", key.label())),
                            ).child(
                                div().ml(px(4.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(summary),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(6.))
                            .child(clear)
                            .child(div().h(px(20.)).w(px(1.)).bg(t.surface_5))
                            .child(icon_sized("chevron-down", px(20.), t.secondary)),
                    )
            };
            pills.push(pill.into_any_element());
        }
        pills
    }

    /// A checkable option row that toggles `value` in `key`.
    fn option_item(&self, key: FilterKey, value: &str, label: &str, cx: &mut Context<Self>) -> MenuItem {
        let weak = cx.weak_entity();
        let selected = self.selected_values(key).iter().any(|v| v == value);
        let value = value.to_string();
        MenuItem::new(label.to_string(), move |_, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.toggle_value(key, &value);
                cx.notify();
            });
        })
        .checked(selected)
    }

    /// The "Add filter" dropdown (`DropdownFilterBar`'s add menu): direct categories toggle in
    /// place, the others open a submenu of their options. A category whose options are all quick
    /// filters is left out.
    fn filter_menu(&self, categories: &Categories, cx: &mut Context<Self>) {
        let mut items = Vec::new();
        for (key, options) in categories {
            if *key == FilterKey::State && options.iter().all(|(v, _)| v == "disabled") {
                continue;
            }
            if key.direct() {
                let (value, _) = &options[0];
                items.push(self.option_item(*key, value, &key.label(), cx));
            } else {
                let submenu = options.iter().map(|(value, label)| self.option_item(*key, value, label, cx)).collect();
                items.push(MenuItem::submenu(key.label(), submenu));
            }
        }
        if items.is_empty() {
            return;
        }
        let trigger = self.filter_bounds.get();
        open_menu(gpui::point(trigger.left(), trigger.bottom() + px(8.)), Anchor::TopLeft, items, cx);
    }

    /// An applied filter's options, opened from its pill (`MultiSelect`).
    fn preview_menu(&self, event: &ClickEvent, key: FilterKey, options: &[(String, String)], cx: &mut Context<Self>) {
        let items = options.iter().map(|(value, label)| self.option_item(key, value, label, cx)).collect();
        open_menu(event.position(), Anchor::TopLeft, items, cx);
    }

    /// The row's "More options" menu (`overflowOptions` + the instance's `menu(item)`).
    fn row_menu(&self, item: &ContentItem, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let weak = cx.weak_entity();
        let mut items = Vec::new();
        if let (false, Some(project), Some(version)) = (item.locked, item.project.clone(), item.version.clone()) {
            let (instance, path, kind) = (self.instance_id.clone(), item.file_path.clone(), super::content::browse_type(item.project_type));
            items.push(
                MenuItem::new(fl!("content-managed-card-switch-version"), move |_, cx| {
                    super::content::open_switch_version(instance.clone(), path.clone(), &project, kind, Some(version.id.clone()), cx)
                })
                .icon("arrow-left-right"),
            );
        }
        let (id, path) = (self.instance_id.clone(), item.file_path.clone());
        items.push(
            MenuItem::new(fl!("button-show-file"), move |_, _| {
                let (id, path) = (id.clone(), path.clone());
                let _ = crate::backend::run(async move {
                    let full = theseus::instance::get_mod_full_path(&id, &path).await?;
                    open::that_detached(full.parent().unwrap_or(&full))?;
                    Ok(())
                });
            })
            .icon("folder-open"),
        );
        if let Some(slug) = item.project.as_ref().and_then(|p| p.slug.clone()) {
            let kind = super::content::browse_type(item.project_type);
            items.push(
                MenuItem::new(fl!("button-copy-link"), move |_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(format!("https://modrinth.com/{kind}/{slug}")))
                })
                .icon("clipboard-copy"),
            );
        }
        items.push(MenuItem::Divider);
        let (path, locked) = (item.file_path.clone(), item.locked);
        items.push(
            MenuItem::new(if locked { fl!("app-instance-mods-unfreeze-content") } else { fl!("app-instance-mods-freeze-content") }, move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.set_locked(path.clone(), !locked, cx));
            })
            .icon(if locked { "lock-open" } else { "lock" }),
        );
        items
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&self, item: &ContentItem, index: usize, widths: (f32, f32, f32), cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let path = item.file_path.clone();
        let busy = self.busy.contains(&path) || self.bulk.is_some();
        let selected = self.selected.contains(&path);
        let enabled = item.enabled;
        let dimmed = !enabled;
        let bg = if selected { t.surface_2_5 } else if index % 2 == 1 { t.surface_1_5 } else { t.surface_2 };
        let icon = item
            .project
            .as_ref()
            .and_then(|p| p.icon_url.clone())
            .map(|u| AvatarSource::Url(u.into()))
            .or_else(|| {
                item.embedded_metadata
                    .as_ref()
                    .and_then(|m| m.icon_path.clone())
                    .map(|p| AvatarSource::Path(std::path::PathBuf::from(p)))
            })
            .unwrap_or(AvatarSource::None);
        let name = super::content::title(item);
        let project_link = item.project.as_ref().map(|p| p.id.clone());
        let instance_id = self.instance_id.clone();
        let title_el = div()
            .id(SharedString::from(format!("managed-title-{path}")))
            .flex()
            .min_w_0()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.contrast)
            .child(div().truncate().child(name.clone()))
            .when_some(project_link, |el, project| {
                el.cursor_pointer().hover(|s| s.underline()).on_click(move |_, _, cx| {
                    crate::ui::close_modal(cx);
                    crate::shell::navigate(
                        Route::Project { id: project.clone().into(), tab: ProjectTab::Description, instance: Some(instance_id.clone()) },
                        cx,
                    )
                })
            });
        let subtitle: AnyElement = match &item.owner {
            Some(owner) => {
                let avatar = Avatar::new(AvatarSource::from_icon(owner.avatar_url.as_deref()), px(24.));
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .child(if owner.owner_type == OwnerType::User { avatar.circle() } else { avatar })
                    .child(div().truncate().text_size(px(14.)).text_color(t.secondary).child(owner.name.clone()))
                    .into_any_element()
            }
            // `overrideFiles`: files without a Modrinth project are the modpack's overrides.
            None if item.project.is_none() => div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_color(t.secondary)
                .child(div().mx(px(4.)).child(icon_sized("file", px(16.), t.secondary)))
                .child(div().text_size(px(14.)).child(fl!("content-card-override-file")))
                .into_any_element(),
            None => div().into_any_element(),
        };
        let version_number = item
            .version
            .as_ref()
            .map(|v| v.version_number.clone())
            .or_else(|| item.embedded_metadata.as_ref().and_then(|m| m.version.clone()));
        let menu_item = item.clone();
        let toggle_path = path.clone();
        div()
            .id(SharedString::from(format!("managed-row-{path}")))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.))
            .h(px(74.))
            .px(px(12.))
            .bg(bg)
            .border_t_1()
            .border_color(t.surface_4)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(16.))
                    .min_w_0()
                    .w(px(widths.0))
                    .child(Checkbox::new(SharedString::from(format!("managed-sel-{path}")), selected).on_click(cx.listener({
                        let path = path.clone();
                        move |this, _, _, cx| {
                            if !this.selected.remove(&path) {
                                this.selected.insert(path.clone());
                            }
                            cx.notify();
                        }
                    })))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .min_w_0()
                            .when(dimmed, |el| el.opacity(0.5))
                            .child(Avatar::new(icon, px(48.)).radius(px(14.)).tint_by(name.clone()))
                            .child(div().flex().flex_col().gap(px(2.)).min_w_0().child(title_el).child(subtitle)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .gap(px(2.))
                    .min_w_0()
                    .w(px(widths.1))
                    .when(dimmed, |el| el.opacity(0.5))
                    .when_some(version_number, |el, number| {
                        el.child(div().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(number))
                    })
                    .child(div().truncate().text_color(t.secondary).child(item.file_name.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(if self.busy.contains(&path) {
                        div()
                            .w(px(48.))
                            .flex()
                            .justify_center()
                            .child(spinner(SharedString::from(format!("managed-busy-{path}")), px(20.), t.secondary))
                            .into_any_element()
                    } else {
                        div()
                            .id(SharedString::from(format!("managed-toggle-wrap-{path}")))
                            .tooltip_text(if enabled { fl!("button-disable") } else { fl!("button-enable") })
                            .child(
                                Toggle::new(SharedString::from(format!("managed-toggle-{path}")), enabled)
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(toggle_path.clone(), !enabled, cx))),
                            )
                            .into_any_element()
                    })
                    .child({
                        let bounds: Rc<Cell<Bounds<Pixels>>> = Default::default();
                        let at = bounds.clone();
                        div()
                            .relative()
                            .child(
                                Button::icon_button(SharedString::from(format!("managed-more-{path}")), "more-vertical", &fl!("app-behavior-settings-hidden-instances-more-options"))
                                    .kind(ButtonKind::Quiet(None))
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let items = this.row_menu(&menu_item, cx);
                                        open_menu(super::content::below_end(at.get()), Anchor::TopRight, items, cx);
                                    })),
                            )
                            .child(super::content::track_bounds(&bounds))
                    }),
            )
            .into_any_element()
    }

    /// `ContentSelectionBar` (Enable / Disable only), floating at the window's bottom.
    fn selection_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.selected.is_empty() && self.bulk.is_none() {
            return None;
        }
        let t = cx.theme().clone();
        let items: Vec<&ContentItem> = self.all_items().iter().filter(|i| self.selected.contains(&i.file_path)).collect();
        let all_enabled = items.iter().all(|i| i.enabled);
        let all_disabled = items.iter().all(|i| !i.enabled);
        let content: AnyElement = if let Some((label, done, _)) = &self.bulk {
            div()
                .ml_auto()
                .px(px(16.))
                .py(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.secondary)
                .child(label.replace("{}", &done.to_string()))
                .into_any_element()
        } else {
            div()
                .ml_auto()
                .pl(px(32.))
                .flex()
                .items_center()
                .gap(px(2.))
                .child(
                    Button::new("managed-bar-enable")
                        .label(fl!("button-enable"))
                        .icon("power")
                        .kind(ButtonKind::Quiet(None))
                        .disabled(all_enabled)
                        .tooltip(if all_enabled { fl!("content-selection-bar-all-already-enabled") } else { fl!("button-enable") })
                        .on_click(cx.listener(|this, _, _, cx| this.bulk_toggle(true, cx))),
                )
                .child(
                    Button::new("managed-bar-disable")
                        .label(fl!("button-disable"))
                        .icon("power-off")
                        .kind(ButtonKind::Quiet(None))
                        .disabled(all_disabled)
                        .tooltip(if all_disabled { fl!("content-selection-bar-all-already-disabled") } else { fl!("button-disable") })
                        .on_click(cx.listener(|this, _, _, cx| this.bulk_toggle(false, cx))),
                )
                .into_any_element()
        };
        let size = window.viewport_size();
        let bar = div()
            .id("managed-selection-bar")
            .occlude()
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w(px(560.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(20.))
            .bg(t.surface_3)
            .border_1()
            .border_color(t.surface_5)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.3)).blur_radius(px(3.)),
                gpui::BoxShadow::new(px(0.), px(6.), gpui::hsla(0., 0., 0., 0.15)).blur_radius(px(10.)),
            ])
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        div()
                            .px(px(16.))
                            .py(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .child(fl!("content-selection-bar-selected-count-simple", count = self.selected.len())),
                    )
                    .child(div().mx(px(4.)).w(px(1.)).h(px(24.)).bg(t.surface_5))
                    .child(
                        Button::new("managed-bar-clear")
                            .label(fl!("filter-bar-clear"))
                            .kind(ButtonKind::Quiet(None))
                            .disabled(self.bulk.is_some())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selected.clear();
                                cx.notify();
                            })),
                    ),
            )
            .child(content);
        Some(
            gpui::deferred(
                gpui::anchored().position(gpui::point(px(0.), px(0.))).child(
                    div()
                        .w(size.width)
                        .h(size.height)
                        .flex()
                        .items_end()
                        .justify_center()
                        .p(px(16.))
                        .child(bar),
                ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

impl Render for ManagedContentModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let project = &self.managed.info.project;
        let title = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(Avatar::new(AvatarSource::from_icon(project.icon_url.as_deref()), px(48.)).tint_by(project.title.clone()))
            .child(
                div()
                    .text_size(px(24.))
                    .line_height(px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.contrast)
                    .child(fl!("hosting-content-managed-content-modpack-header")),
            );
        let types: Vec<ProjectType> =
            TYPES.into_iter().filter(|k| self.managed.counts.get(k).copied().unwrap_or(0) > 0).collect();
        let selected_tab = types.iter().position(|k| *k == self.active).unwrap_or(0);
        let mut tabs = crate::ui::Tabs::new("managed-types", selected_tab).style(TabsStyle::Toolbar);
        for kind in &types {
            tabs = tabs.tab(super::content::type_label(*kind), None);
        }
        let ids = types.clone();
        let weak = cx.weak_entity();
        let tabs = tabs.on_select(move |i, _, _, cx| {
            let kind = ids[i];
            let _ = weak.update(cx, |this, cx| {
                this.active = kind;
                this.selected.clear();
                cx.notify();
            });
        });

        let categories = self.categories();
        self.prune_filters(&categories);
        let query = self.search.read(cx).text().trim().to_lowercase();
        let all = self.all_items();
        // "Search {n} projects": the active type after filters, before the search.
        let searchable = all.iter().filter(|i| self.matches_filters(i)).count();
        self.search.update(cx, |input, _| {
            input.set_placeholder(fl!("instances-managed-content-modal-search-placeholder", count = searchable))
        });
        let searched: Vec<&ContentItem> = all.iter().filter(|i| Self::matches_search(i, &query)).collect();
        let mut rows: Vec<&ContentItem> = searched.iter().copied().filter(|i| self.matches_filters(i)).collect();
        if query.is_empty() {
            super::content::sort_items(&mut rows, self.sort, self.ascending);
        } else {
            rows.sort_by_key(|i| super::content::title(i).to_lowercase());
        }
        // Footer stats count the searched items of every type.
        let mut stats: HashMap<ProjectType, u32> = HashMap::new();
        for item in &searched {
            *stats.entry(item.project_type).or_default() += 1;
        }
        let stats = if self.items.is_some() { stats } else { self.managed.counts.clone() };

        let disabled_on = self.selected_values(FilterKey::State).iter().any(|v| v == "disabled");
        let quick_disabled = super::quick_filter("managed-quick-disabled", &fl!("instances-managed-content-modal-disabled"), Some("history"), disabled_on, cx)
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_value(FilterKey::State, "disabled");
                cx.notify();
            }));
        let pills = self.filter_pills(&categories, cx);
        let add_categories = categories.clone();
        let show_add = categories
            .iter()
            .any(|(key, options)| *key != FilterKey::State || options.iter().any(|(v, _)| v != "disabled"));
        let toolbar = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(16.))
            .px(px(24.))
            .py(px(16.))
            .border_b_1()
            .border_color(t.surface_4)
            .when(types.len() > 1, |el| el.child(div().flex().child(tabs)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w(px(192.)).child(InputFrame::new(&self.search).icon("search").medium()))
                            .child(
                                div()
                                    .relative()
                                    .child(
                                        Button::new("managed-sort")
                                            .label(self.sort.label())
                                            .icon(self.sort.icon(self.ascending))
                                            .trailing_icon("chevrons-up-down")
                                            .size(ButtonSize::Lg)
                                            .on_click(cx.listener(|this, _, _, cx| this.sort_menu(cx))),
                                    )
                                    .child(super::content::track_bounds(&self.sort_bounds)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .pt(px(16.))
                            .child(quick_disabled)
                            .children(pills)
                            .when(show_add, |el| {
                                el.child(
                                    super::quick_filter("managed-add-filter", &fl!("button-add-filter"), Some("funnel-plus"), false, cx)
                                        .relative()
                                        .child(super::content::track_bounds(&self.filter_bounds))
                                        .on_click(cx.listener(move |this, _, _, cx| this.filter_menu(&add_categories, cx))),
                                )
                            }),
                    ),
            );

        let centered = |content: AnyElement| {
            div().flex().flex_1().flex_col().items_center().justify_center().gap(px(8.)).p(px(32.)).child(content)
        };
        let body: AnyElement = match &self.items {
            None => centered(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .text_color(t.secondary)
                    .child(spinner("managed-loading", px(32.), t.secondary))
                    .child(div().text_size(px(14.)).child(fl!("instances-managed-content-modal-loading")))
                    .into_any_element(),
            )
            .into_any_element(),
            Some(Err(error)) => centered(div().text_color(t.red).child(error.clone()).into_any_element()).into_any_element(),
            Some(Ok(items)) if items.is_empty() => centered(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("instances-managed-content-modal-empty-title")))
                    .child(div().text_color(t.secondary).child(fl!("instances-managed-content-modal-empty-description")))
                    .into_any_element(),
            )
            .into_any_element(),
            Some(Ok(_)) if rows.is_empty() => {
                centered(div().text_color(t.secondary).child(fl!("instances-managed-content-modal-no-results")).into_any_element()).into_any_element()
            }
            Some(Ok(_)) => {
                // 1.2fr project / 1fr version, actions sized to the toggle and menu button.
                let actions_w = 48. + 8. + 36.;
                let flexible = 928. - 2. - 24. - 32. - actions_w;
                let widths = (flexible * 1.2 / 2.2, flexible / 2.2, actions_w);
                let row_paths: Vec<String> = rows.iter().map(|r| r.file_path.clone()).collect();
                let all_selected = rows.iter().all(|r| self.selected.contains(&r.file_path));
                let some_selected = !all_selected && rows.iter().any(|r| self.selected.contains(&r.file_path));
                let header = div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(16.))
                    .h(px(48.))
                    .px(px(12.))
                    .bg(t.surface_3)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.secondary)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .w(px(widths.0))
                            .child(Checkbox::new("managed-select-all", all_selected).indeterminate(some_selected).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if row_paths.iter().any(|p| this.selected.contains(p)) {
                                        this.selected.clear();
                                    } else {
                                        this.selected.extend(row_paths.iter().cloned());
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(fl!("update-all-modal-project")),
                    )
                    .child(div().w(px(widths.1)).child(fl!("label-version")))
                    .child(div().flex_1().flex().justify_end().child(fl!("instance-settings-sharing-active-invites-actions")));
                let rendered: Vec<AnyElement> = rows.iter().enumerate().map(|(i, item)| self.row(item, i, widths, cx)).collect();
                crate::ui::with_scrollbar(
                    div().id("managed-table").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().child(header).children(rendered),
                    "managed-table-scrollbar",
                    None,
                    crate::ui::ScrollbarStyle::Native,
                    window,
                    cx,
                )
                .into_any_element()
            }
        };

        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .px(px(24.))
            .py(px(16.))
            .border_t_1()
            .border_color(t.surface_4)
            .child(summary(&stats, true, &t));

        let height = px(600.).min(window.viewport_size().height - px(272.));
        let bar = self.selection_bar(window, cx);
        ModalFrame::new(fl!("hosting-content-managed-content-modpack-header"))
            .title_element(title)
            .width(px(928.))
            .flush()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .h(height)
                    .child(toolbar)
                    .child(body)
                    .child(footer)
                    .children(bar),
            )
    }
}
