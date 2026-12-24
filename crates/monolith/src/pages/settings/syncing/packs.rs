//! `synced-packs-modal.vue`: the shared pack library in a `ManagedContentModal` (status filter,
//! search, sort, enable toggles, bulk enable/disable and delete), with the `SyncedContentModal`
//! confirmations.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, AppContext as _, Bounds, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, canvas, div,
    prelude::FluentBuilder as _, px,
};
use theseus::prelude::{ContentItem, OwnerType, ProjectType};

use super::SyncingSettings;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Admonition, AdmonitionKind, Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, Checkbox,
    InputEvent, InputFrame, MenuItem, ModalFrame, TabsStyle, TextInput, Toggle, TooltipExt as _, close_modal, icon_sized,
    open_menu, open_modal, spinner,
};

pub fn open(kind: ProjectType, parent: WeakEntity<SyncingSettings>, cx: &mut App) {
    if !matches!(kind, ProjectType::ResourcePack) {
        return;
    }
    let modal = cx.new(|cx| SyncedPacksModal::new(kind, parent, cx));
    open_modal(modal, cx);
}

fn title(item: &ContentItem) -> String {
    item.project
        .as_ref()
        .map(|p| p.title.clone())
        .or_else(|| item.embedded_metadata.as_ref().and_then(|m| m.name.clone()))
        .unwrap_or_else(|| item.file_name.clone())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortField {
    Name,
    Author,
    Updated,
    Added,
}

impl SortField {
    const ALL: [Self; 4] = [Self::Name, Self::Author, Self::Updated, Self::Added];

    fn label(self) -> String {
        match self {
            Self::Name => fl!("app-library-sort-name"),
            Self::Author => fl!("content-page-layout-sort-field-author"),
            Self::Updated => fl!("content-page-layout-sort-field-updated"),
            Self::Added => fl!("content-page-layout-sort-field-added"),
        }
    }

    fn alphabetical(self) -> bool {
        matches!(self, Self::Name | Self::Author)
    }

    fn icon(self, ascending: bool) -> &'static str {
        match (self.alphabetical(), ascending) {
            (true, true) => "arrow-down-a-z",
            (true, false) => "arrow-up-z-a",
            (false, false) => "clock-arrow-down",
            (false, true) => "clock-arrow-up",
        }
    }

    fn key(self, item: &ContentItem) -> Option<String> {
        match self {
            Self::Name => Some(title(item).to_lowercase()),
            Self::Author => item.owner.as_ref().map(|o| o.name.to_lowercase()),
            Self::Updated => item.version.as_ref().and_then(|v| v.date_published.clone()),
            Self::Added => item.date_added.clone(),
        }
    }
}

/// `sortContentItems`: by the field's key, items without one last, ties by name.
fn sort_items(items: &mut [&ContentItem], field: SortField, ascending: bool) {
    let by_name = |a: &ContentItem, b: &ContentItem| {
        title(a).to_lowercase().cmp(&title(b).to_lowercase()).then_with(|| a.file_name.cmp(&b.file_name))
    };
    items.sort_by(|a, b| match (field.key(a), field.key(b)) {
        (Some(x), Some(y)) => {
            let order = if ascending { x.cmp(&y) } else { y.cmp(&x) };
            order.then_with(|| by_name(a, b))
        }
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => by_name(a, b),
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusFilter {
    Enabled,
    Disabled,
}

/// The `useContentMetadataFilters` categories (no "Enabled for", no shared content). "Warnings" is
/// left out: its values come from `pack_client_retained` / `pack_client_depends`, which synced packs
/// never carry, so the original always hides it here.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
enum FilterKey {
    Environment,
    Category,
    State,
    Updates,
    OpenSource,
    External,
}

const FILTER_KEYS: [FilterKey; 6] = [
    FilterKey::Environment,
    FilterKey::Category,
    FilterKey::State,
    FilterKey::Updates,
    FilterKey::OpenSource,
    FilterKey::External,
];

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
            Self::Environment => fl!("content-page-layout-group-by-environment"),
            Self::Category => fl!("content-metadata-filter-category"),
            Self::State => fl!("content-metadata-filter-state"),
            Self::Updates => fl!("content-metadata-filter-update-available"),
            Self::OpenSource => fl!("content-metadata-filter-open-source"),
            Self::External => fl!("content-metadata-filter-source-external"),
        }
    }

    /// Direct categories toggle from the add menu without a submenu.
    fn direct(self) -> bool {
        matches!(self, Self::Updates | Self::OpenSource | Self::External)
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
                    one("enabled", &fl!("content-metadata-filter-state-enabled"))
                } else {
                    one("disabled", &fl!("content-metadata-filter-state-disabled"))
                }
            }
            Self::Updates => {
                if item.has_update { one("available", &fl!("content-metadata-filter-update-available")) } else { Vec::new() }
            }
            Self::OpenSource => {
                let open = item.project.as_ref().is_some_and(|p| {
                    let id = p.license.id.strip_suffix("-only").or(p.license.id.strip_suffix("-or-later")).unwrap_or(&p.license.id);
                    OPEN_SOURCE_LICENSES.contains(&id)
                });
                if open { one("open_source", &fl!("content-metadata-filter-open-source")) } else { Vec::new() }
            }
            // `isExternal`: `external` (no project, set by `synced-packs.ts`) or no license.
            Self::External => {
                if item.project.is_none() { one("external", &fl!("content-metadata-filter-source-external")) } else { Vec::new() }
            }
        }
    }

    /// `metadataFilterCategories`: fixed options, or the values found in `items` minus those every
    /// item shares, sorted by label.
    fn options(self, items: &[ContentItem]) -> Vec<(String, String)> {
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

/// The add menu's categories and their options, in definition order; categories without options
/// are dropped.
type Categories = Vec<(FilterKey, Vec<(String, String)>)>;

fn track(cell: &Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    let cell = cell.clone();
    canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

pub struct SyncedPacksModal {
    kind: ProjectType,
    parent: WeakEntity<SyncingSettings>,
    items: Option<Result<Vec<ContentItem>, String>>,
    search: Entity<TextInput>,
    filter: Option<StatusFilter>,
    sort: SortField,
    ascending: bool,
    selected: HashSet<String>,
    busy: bool,
    /// `selectedMetadataFilters`: selected values per category.
    metadata: BTreeMap<FilterKey, Vec<String>>,
    sort_bounds: Rc<Cell<Bounds<Pixels>>>,
    filter_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl SyncedPacksModal {
    fn new(kind: ProjectType, parent: WeakEntity<SyncingSettings>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("", cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            kind,
            parent,
            items: None,
            search,
            filter: None,
            sort: SortField::Name,
            ascending: true,
            selected: HashSet::new(),
            busy: false,
            metadata: BTreeMap::new(),
            sort_bounds: Default::default(),
            filter_bounds: Default::default(),
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let kind = self.kind;
        let task = crate::backend::run(async move { theseus::instance::list_synced_packs(kind).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(items) => {
                        let ids: HashSet<&String> = items.iter().map(|i| &i.id).collect();
                        this.selected.retain(|id| ids.contains(id));
                        this.items = Some(Ok(items));
                    }
                    Err(error) => {
                        crate::ui::notify_error(cx, &error);
                        if !matches!(this.items, Some(Ok(_))) {
                            this.items = Some(Err(format!("{error:#}")));
                        }
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn items(&self) -> &[ContentItem] {
        self.items.as_ref().and_then(|r| r.as_ref().ok()).map(Vec::as_slice).unwrap_or(&[])
    }

    /// `togglePacks`: asks first, then changes each pack in turn.
    fn toggle(&mut self, ids: Vec<String>, enabled: bool, cx: &mut Context<Self>) {
        let changing: Vec<ContentItem> =
            self.items().iter().filter(|i| ids.contains(&i.id) && i.enabled != enabled).cloned().collect();
        if changing.is_empty() || self.busy {
            return;
        }
        let weak = cx.weak_entity();
        let run = move |cx: &mut App| {
            let _ = weak.update(cx, |this, cx| {
                let ids: Vec<String> = changing.iter().map(|i| i.id.clone()).collect();
                this.run(
                    async move {
                        for id in ids {
                            theseus::instance::set_synced_pack_enabled(&id, enabled).await?;
                        }
                        Ok(())
                    },
                    cx,
                );
            });
        };
        let synced = self.items().iter().filter(|i| ids.contains(&i.id) && i.enabled != enabled && i.synced_pack.is_some()).count();
        if synced == 0 {
            run(cx);
            return;
        }
        let confirm = cx.new(|_| ConfirmModal { mode: Mode::Change(enabled), count: synced, resource_packs: false, on_confirm: Rc::new(run) });
        open_modal(confirm, cx);
    }

    /// `deletePack`.
    fn delete(&mut self, item: &ContentItem, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let weak = cx.weak_entity();
        let id = item.id.clone();
        let run = move |cx: &mut App| {
            let id = id.clone();
            let _ = weak.update(cx, |this, cx| {
                this.run(async move { theseus::instance::remove_synced_pack(&id).await }, cx);
            });
        };
        let confirm = cx.new(|_| ConfirmModal {
            mode: Mode::Delete,
            count: usize::from(item.synced_pack.is_some()),
            resource_packs: item.synced_pack.is_some() && item.project_type == ProjectType::ResourcePack,
            on_confirm: Rc::new(run),
        });
        open_modal(confirm, cx);
    }

    fn run(&mut self, operation: impl Future<Output = anyhow::Result<()>> + Send + 'static, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let task = crate::backend::run(operation);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                if let Err(error) = result {
                    crate::ui::notify_error(cx, &error);
                }
                this.reload(cx);
                let _ = this.parent.update(cx, |parent, cx| parent.load(cx));
                cx.notify();
            })
        })
        .detach();
    }

    fn sort_fields(&self) -> Vec<SortField> {
        SortField::ALL
            .into_iter()
            .filter(|f| *f == SortField::Name || self.items().iter().any(|i| f.key(i).is_some()))
            .collect()
    }

    /// `ContentSortMenu`: the available fields, then the direction tabs.
    fn open_sort_menu(&self, cx: &mut Context<Self>) {
        let b = self.sort_bounds.get();
        let at = gpui::point(b.right(), b.bottom() + px(8.));
        Self::sort_menu(at, self.sort, self.ascending, self.sort_fields(), cx.weak_entity(), cx);
    }

    fn sort_menu(
        at: gpui::Point<Pixels>,
        sort: SortField,
        ascending: bool,
        fields: Vec<SortField>,
        weak: WeakEntity<Self>,
        cx: &mut App,
    ) {
        let set = {
            let weak = weak.clone();
            Rc::new(move |field: SortField, ascending: bool, cx: &mut App| {
                let _ = weak.update(cx, |this, cx| {
                    this.sort = field;
                    this.ascending = ascending;
                    cx.notify();
                });
            })
        };
        let mut items: Vec<MenuItem> = fields
            .iter()
            .map(|&field| {
                let (set, weak, fields) = (set.clone(), weak.clone(), fields.clone());
                MenuItem::new(field.label(), move |_, cx| {
                    let ascending = if field == sort { ascending } else { field.alphabetical() };
                    set(field, ascending, cx);
                    Self::sort_menu(at, field, ascending, fields.clone(), weak.clone(), cx);
                })
                .checked(field == sort)
            })
            .collect();
        let (first, second) = if sort.alphabetical() { ("A-Z".to_string(), "Z-A".to_string()) } else { (fl!("content-page-layout-sort-direction-date-descending"), fl!("content-page-layout-sort-direction-date-ascending")) };
        let default_ascending = sort.alphabetical();
        items.push(MenuItem::Element(Rc::new(move |t| {
            let (set, weak, fields) = (set.clone(), weak.clone(), fields.clone());
            let selected = if ascending == default_ascending { 0 } else { 1 };
            div()
                .flex()
                .flex_col()
                .min_w(px(244.))
                .child(div().mb(px(8.)).mt(px(4.)).h(px(1.)).bg(t.surface_5))
                .child(
                    crate::ui::Tabs::new("synced-packs-sort-direction", selected)
                        .style(TabsStyle::Toolbar)
                        .full_width(true)
                        .tab(first.clone(), None)
                        .tab(second.clone(), None)
                        .on_select(move |i, _, _, cx| {
                            let ascending = if i == 0 { default_ascending } else { !default_ascending };
                            set(sort, ascending, cx);
                            Self::sort_menu(at, sort, ascending, fields.clone(), weak.clone(), cx);
                        }),
                )
                .into_any_element()
        })));
        open_menu(at, Anchor::TopRight, items, cx);
    }

    fn matches_filter(&self, item: &ContentItem) -> bool {
        match self.filter {
            None => true,
            Some(StatusFilter::Enabled) => item.enabled,
            Some(StatusFilter::Disabled) => !item.enabled,
        }
    }

    /// `applyMetadataFilters`: matches every category with a selection.
    fn matches_metadata(&self, item: &ContentItem) -> bool {
        self.metadata
            .iter()
            .all(|(key, selected)| selected.is_empty() || key.values(item).iter().any(|(value, _)| selected.contains(value)))
    }

    fn categories(&self) -> Categories {
        FILTER_KEYS.into_iter().map(|key| (key, key.options(self.items()))).filter(|(_, options)| !options.is_empty()).collect()
    }

    /// The `metadataFilterCategories` watcher: drops selected values no longer offered.
    fn prune_metadata(&mut self, categories: &Categories) {
        if self.items().is_empty() {
            return;
        }
        for (key, values) in self.metadata.iter_mut() {
            let offered = categories.iter().find(|(k, _)| k == key).map(|(_, o)| o.as_slice()).unwrap_or(&[]);
            values.retain(|v| offered.iter().any(|(o, _)| o == v));
        }
        self.metadata.retain(|_, values| !values.is_empty());
    }

    fn toggle_metadata(&mut self, key: FilterKey, value: &str) {
        let values = self.metadata.entry(key).or_default();
        if let Some(index) = values.iter().position(|v| v == value) {
            values.remove(index);
        } else {
            values.push(value.to_string());
        }
        self.metadata.retain(|_, values| !values.is_empty());
    }

    /// A checkable option row that toggles `value` in `key`.
    fn option_item(&self, key: FilterKey, value: &str, label: &str, cx: &mut Context<Self>) -> MenuItem {
        let weak = cx.weak_entity();
        let selected = self.metadata.get(&key).is_some_and(|values| values.iter().any(|v| v == value));
        let value = value.to_string();
        MenuItem::new(label.to_string(), move |_, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.toggle_metadata(key, &value);
                cx.notify();
            });
        })
        .checked(selected)
    }

    /// The "Add filter" dropdown (`DropdownFilterBar`'s add menu): direct categories toggle in
    /// place, the others open a submenu of their options.
    fn filter_menu(&self, categories: &Categories, cx: &mut Context<Self>) {
        let items: Vec<MenuItem> = categories
            .iter()
            .map(|(key, options)| {
                if key.direct() {
                    self.option_item(*key, &options[0].0, &key.label(), cx)
                } else {
                    let submenu = options.iter().map(|(value, label)| self.option_item(*key, value, label, cx)).collect();
                    MenuItem::submenu(key.label(), submenu)
                }
            })
            .collect();
        if items.is_empty() {
            return;
        }
        let trigger = self.filter_bounds.get();
        open_menu(gpui::point(trigger.left(), trigger.bottom() + px(8.)), Anchor::TopLeft, items, cx);
    }

    /// `appliedFilterPreviews`: a pill per category with a selection. Direct categories read
    /// "Open source ×"; the others "Category: Adventure × ⌄" and open their options.
    fn filter_pills(&self, categories: &Categories, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.theme().clone();
        let mut pills = Vec::new();
        for (key, selected) in &self.metadata {
            let key = *key;
            let Some((_, options)) = categories.iter().find(|(k, _)| *k == key) else { continue };
            let clear = div()
                .id(SharedString::from(format!("synced-packs-filter-clear-{key:?}")))
                .flex()
                .items_center()
                .justify_center()
                .p(px(2.))
                .rounded(px(4.))
                .cursor_pointer()
                .child(icon_sized("x", px(16.), t.base))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.metadata.remove(&key);
                    cx.notify();
                }));
            let frame = div()
                .id(SharedString::from(format!("synced-packs-filter-{key:?}")))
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
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        let items = options.iter().map(|(value, label)| this.option_item(key, value, label, cx)).collect();
                        open_menu(event.position(), Anchor::TopLeft, items, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .truncate()
                            .child(div().font_weight(FontWeight::MEDIUM).child(format!("{}:", key.label())))
                            .child(div().ml(px(4.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(summary)),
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

    fn row(&self, item: &ContentItem, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let id = item.id.clone();
        let selected = self.selected.contains(&id);
        let enabled = item.enabled;
        let busy = self.busy;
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
        let name = title(item);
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
            // `external` (no project): "Uploaded file".
            None if item.project.is_none() => div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_color(t.secondary)
                .child(div().mx(px(4.)).child(icon_sized("upload", px(16.), t.secondary)))
                .child(div().text_size(px(14.)).child(fl!("content-card-uploaded-file")))
                .into_any_element(),
            None => div().into_any_element(),
        };
        // `row.synced`: the blue link chip, with `syncStatusLabel` as its tooltip.
        let synced_chip = item.synced_pack.as_ref().map(|pack| {
            let label = if pack.update_pending {
                fl!("content-card-sync-update-pending")
            } else {
                fl!("content-card-synced")
            };
            div()
                .id(SharedString::from(format!("synced-pack-chip-{id}")))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .px(px(10.))
                .py(px(4.))
                .rounded_full()
                .border_1()
                .border_color(t.blue)
                .bg(t.blue_highlight)
                .tooltip_text(label)
                .child(icon_sized("link-2", px(20.), t.blue))
        });
        let bounds: Rc<Cell<Bounds<Pixels>>> = Default::default();
        let at = bounds.clone();
        let menu_item = item.clone();
        let (select_id, toggle_id) = (id.clone(), id.clone());
        div()
            .id(SharedString::from(format!("synced-pack-row-{id}")))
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
                    .flex_1()
                    .items_center()
                    .gap(px(16.))
                    .min_w_0()
                    .child(Checkbox::new(SharedString::from(format!("synced-pack-sel-{id}")), selected).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if !this.selected.remove(&select_id) {
                                this.selected.insert(select_id.clone());
                            }
                            cx.notify();
                        },
                    )))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .min_w_0()
                            .when(!enabled, |el| el.opacity(0.5))
                            .child(Avatar::new(icon, px(48.)).radius(px(14.)).tint_by(name.clone()))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .min_w_0()
                                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(name))
                                    .child(subtitle),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .children(synced_chip)
                    .child(
                        div()
                            .id(SharedString::from(format!("synced-pack-toggle-wrap-{id}")))
                            .tooltip_text(if enabled { fl!("button-disable") } else { fl!("button-enable") })
                            .child(
                                Toggle::new(SharedString::from(format!("synced-pack-toggle-{id}")), enabled)
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(vec![toggle_id.clone()], !enabled, cx))),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .child(
                                Button::icon_button(SharedString::from(format!("synced-pack-more-{id}")), "more-vertical", fl!("button-more-options"))
                                    .kind(ButtonKind::Quiet(None))
                                    .disabled(busy)
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        let weak = cx.weak_entity();
                                        let item = menu_item.clone();
                                        let items = vec![
                                            MenuItem::new(fl!("app-settings-game-options-keybind-key-delete"), move |_, cx| {
                                                let item = item.clone();
                                                let _ = weak.update(cx, |this, cx| this.delete(&item, cx));
                                            })
                                            .icon("trash")
                                            .tone(|t| t.red),
                                        ];
                                        let b = at.get();
                                        open_menu(gpui::point(b.right(), b.bottom() + px(8.)), Anchor::TopRight, items, cx);
                                    })),
                            )
                            .child(track(&bounds)),
                    ),
            )
            .into_any_element()
    }

    /// `ContentSelectionBar` (Enable / Disable).
    fn selection_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.selected.is_empty() {
            return None;
        }
        let t = cx.theme().clone();
        let items: Vec<&ContentItem> = self.items().iter().filter(|i| self.selected.contains(&i.id)).collect();
        let all_enabled = items.iter().all(|i| i.enabled);
        let all_disabled = items.iter().all(|i| !i.enabled);
        let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
        let (enable_ids, disable_ids) = (ids.clone(), ids);
        let size = window.viewport_size();
        let bar = div()
            .id("synced-packs-selection-bar")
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
                        Button::new("synced-packs-bar-clear")
                            .label(fl!("button-clear"))
                            .kind(ButtonKind::Quiet(None))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selected.clear();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .ml_auto()
                    .pl(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        Button::new("synced-packs-bar-enable")
                            .label(fl!("button-enable"))
                            .icon("power")
                            .kind(ButtonKind::Quiet(None))
                            .disabled(all_enabled || self.busy)
                            .tooltip(if all_enabled { fl!("content-selection-bar-all-already-enabled") } else { fl!("button-enable") })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected.clear();
                                this.toggle(enable_ids.clone(), true, cx);
                            })),
                    )
                    .child(
                        Button::new("synced-packs-bar-disable")
                            .label(fl!("button-disable"))
                            .icon("power-off")
                            .kind(ButtonKind::Quiet(None))
                            .disabled(all_disabled || self.busy)
                            .tooltip(if all_disabled { fl!("content-selection-bar-all-already-disabled") } else { fl!("button-disable") })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected.clear();
                                this.toggle(disable_ids.clone(), false, cx);
                            })),
                    ),
            );
        Some(
            gpui::deferred(
                gpui::anchored().position(gpui::point(px(0.), px(0.))).child(
                    div().w(size.width).h(size.height).flex().items_end().justify_center().p(px(16.)).child(bar),
                ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

impl Render for SyncedPacksModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let header = if self.kind == ProjectType::ResourcePack { fl!("app-synced-packs-resource-packs-title") } else { fl!("app-synced-packs-data-packs-title") };
        let query = self.search.read(cx).text().trim().to_lowercase();
        let categories = self.categories();
        self.prune_metadata(&categories);
        let all = self.items();
        let searchable = all.iter().filter(|i| self.matches_filter(i) && self.matches_metadata(i)).count();
        self.search.update(cx, |input, _| {
            input.set_placeholder(fl!("instances-managed-content-modal-search-placeholder", count = searchable))
        });
        let searched: Vec<&ContentItem> = all
            .iter()
            .filter(|i| {
                query.is_empty()
                    || title(i).to_lowercase().contains(&query)
                    || i.file_name.to_lowercase().contains(&query)
                    || i.owner.as_ref().is_some_and(|o| o.name.to_lowercase().contains(&query))
            })
            .collect();
        let mut rows: Vec<&ContentItem> =
            searched.iter().copied().filter(|i| self.matches_filter(i) && self.matches_metadata(i)).collect();
        if query.is_empty() {
            sort_items(&mut rows, self.sort, self.ascending);
        }

        let pill = |id: &'static str, label: String, value: Option<StatusFilter>, this: &Self, cx: &mut Context<Self>| {
            let active = this.filter == value;
            div()
                .id(id)
                .px(px(12.))
                .py(px(6.))
                .rounded(px(12.))
                .border_1()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .map(|el| {
                    if active {
                        el.border_color(t.brand).bg(t.brand_highlight).text_color(t.brand)
                    } else {
                        el.border_color(t.surface_5).text_color(t.base).hover(|s| s.bg(t.surface_3))
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    // `updateFilters`: only the last picked status stays selected.
                    this.filter = if value.is_some() && this.filter == value { None } else { value };
                    cx.notify();
                }))
                .child(label)
        };
        let pills = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icon_sized("filter", px(20.), t.secondary))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(pill("synced-packs-all", fl!("app-settings-game-options-choice-all"), None, self, cx))
                    .child(pill("synced-packs-enabled", fl!("content-metadata-filter-state-enabled"), Some(StatusFilter::Enabled), self, cx))
                    .child(pill("synced-packs-disabled", fl!("content-metadata-filter-state-disabled"), Some(StatusFilter::Disabled), self, cx)),
            );
        let failed = matches!(self.items, Some(Err(_)));
        let filter_pills = self.filter_pills(&categories, cx);
        let toolbar = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(16.))
            .px(px(24.))
            .py(px(16.))
            .border_b_1()
            .border_color(t.surface_4)
            .when(failed, |el| {
                el.child(div().flex().child(
                    Button::new("synced-packs-refresh").label(fl!("button-refresh")).on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                ))
            })
            .child(pills)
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
                                Button::new("synced-packs-sort")
                                    .label(self.sort.label())
                                    .icon(self.sort.icon(self.ascending))
                                    .trailing_icon("chevrons-up-down")
                                    .size(ButtonSize::Lg)
                                    .on_click(cx.listener(|this, _, _, cx| this.open_sort_menu(cx))),
                            )
                            .child(track(&self.sort_bounds)),
                    ),
            )
            .when(!categories.is_empty(), |el| {
                // `DropdownFilterBar`: the "Add filter" button and the applied filters' pills.
                let add = div()
                    .id("synced-packs-add-filter")
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .h(px(32.))
                    .px(px(12.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.surface_5)
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.base)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_4))
                    .child(icon_sized("funnel-plus", px(16.), t.base))
                    .child(fl!("button-add-filter"))
                    .child(track(&self.filter_bounds))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let categories = this.categories();
                        this.filter_menu(&categories, cx);
                    }));
                el.child(div().flex().flex_wrap().items_center().gap(px(8.)).child(add).children(filter_pills))
            });

        let centered = |content: AnyElement| {
            div().flex().flex_1().flex_col().items_center().justify_center().gap(px(8.)).p(px(32.)).text_center().child(content)
        };
        let body: AnyElement = match &self.items {
            None => centered(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .text_color(t.secondary)
                    .child(spinner("synced-packs-loading", px(32.), t.secondary))
                    .child(div().text_size(px(14.)).child(fl!("instances-managed-content-modal-loading")))
                    .into_any_element(),
            )
            .into_any_element(),
            Some(result) if result.as_ref().map_or(true, |items| items.is_empty()) => centered(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("instances-managed-content-modal-empty-title")))
                    .child(div().text_color(t.secondary).child(if failed {
                        fl!("app-synced-packs-load-failed")
                    } else {
                        fl!("app-synced-packs-empty")
                    }))
                    .into_any_element(),
            )
            .into_any_element(),
            Some(_) if rows.is_empty() => {
                centered(div().text_color(t.secondary).child(fl!("instances-managed-content-modal-no-results")).into_any_element()).into_any_element()
            }
            Some(_) => {
                let row_ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
                let all_selected = rows.iter().all(|r| self.selected.contains(&r.id));
                let some_selected = !all_selected && rows.iter().any(|r| self.selected.contains(&r.id));
                let header_row = div()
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
                            .flex_1()
                            .items_center()
                            .gap(px(16.))
                            .child(Checkbox::new("synced-packs-select-all", all_selected).indeterminate(some_selected).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if row_ids.iter().any(|id| this.selected.contains(id)) {
                                        this.selected.clear();
                                    } else {
                                        this.selected.extend(row_ids.iter().cloned());
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(fl!("label-project")),
                    )
                    .child(div().flex_none().child(fl!("label-actions")));
                let rendered: Vec<AnyElement> = rows.iter().enumerate().map(|(i, item)| self.row(item, i, cx)).collect();
                crate::ui::with_scrollbar(
                    div().id("synced-packs-table").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().child(header_row).children(rendered),
                    "synced-packs-table-scrollbar",
                    None,
                    crate::ui::ScrollbarStyle::Native,
                    window,
                    cx,
                )
                .into_any_element()
            }
        };

        let count = searched.len();
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .px(px(24.))
            .py(px(16.))
            .border_t_1()
            .border_color(t.surface_4)
            .when(count > 0, |el| {
                let (icon, one, many) = if self.kind == ProjectType::ResourcePack {
                    ("paintbrush", fl!("tag-loader-minecraft"), fl!("project-type-resourcepack-category"))
                } else {
                    ("braces", fl!("tag-loader-datapack"), fl!("project-type-datapack-category"))
                };
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(icon_sized(icon, px(20.), t.secondary))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .line_height(px(20.))
                                .text_color(t.base)
                                .child(format!("{} {}", crate::i18n::format_number(count as f64), if count == 1 { one } else { many })),
                        ),
                )
            });

        let height = px(600.).min(window.viewport_size().height - px(272.));
        let bar = self.selection_bar(window, cx);
        ModalFrame::new(header)
            .width(px(928.))
            .flush()
            .child(div().flex().flex_col().w_full().h(height).child(toolbar).child(body).child(footer).children(bar))
    }
}

enum Mode {
    Change(bool),
    Delete,
}

/// `SyncedContentModal` without the per-instance override (`canOverride` is false here).
struct ConfirmModal {
    mode: Mode,
    count: usize,
    resource_packs: bool,
    on_confirm: Rc<dyn Fn(&mut App)>,
}

impl Render for ConfirmModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let plural = self.count != 1;
        let synced_title = if self.resource_packs {
            if plural { fl!("monolith-settings-syncing-packs-these-resource-packs-are-synced") } else { fl!("monolith-settings-syncing-packs-this-resource-pack-is-synced") }
        } else {
            fl!("app-synced-content-warning-title")
        };
        let (title, confirm_label, color, icon): (&str, &str, ButtonColor, Option<&str>) = match self.mode {
            Mode::Change(true) => (&fl!("app-synced-content-change-enable-title"), &fl!("app-synced-content-change-enable-everywhere"), ButtonColor::Orange, None),
            Mode::Change(false) => (&fl!("app-synced-content-change-disable-title"), &fl!("app-synced-content-change-disable-everywhere"), ButtonColor::Orange, None),
            Mode::Delete => (&synced_title, &fl!("app-synced-content-delete-delete-everywhere"), ButtonColor::Red, Some("shredder")),
        };
        let body: AnyElement = match self.mode {
            Mode::Delete => div()
                .text_color(t.base)
                .child(fl!("app-synced-content-delete-description"))
                .into_any_element(),
            Mode::Change(enable) => Admonition::new(AdmonitionKind::Warning)
                .header(fl!("app-synced-content-warning-title"))
                .child(if enable {
                    fl!("app-synced-content-change-enable-everywhere-description")
                } else {
                    fl!("app-synced-content-change-disable-everywhere-description")
                })
                .into_any_element(),
        };
        let on_confirm = self.on_confirm.clone();
        let mut confirm = Button::new("synced-confirm").label(confirm_label).kind(ButtonKind::Colored(color)).on_click(move |_, _, cx| {
            close_modal(cx);
            on_confirm(cx);
        });
        if let Some(icon) = icon {
            confirm = confirm.icon(icon);
        }
        // `max-width="560px"`: the modal is as wide as its content, up to 560px.
        ModalFrame::new(title)
            .flush_scroll()
            .child(div().flex().flex_col().gap(px(24.)).max_w(px(558.)).px(px(24.)).pt(px(24.)).child(body))
            .actions(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.))
                    .pt(px(12.))
                    .child(
                        Button::new("synced-confirm-cancel")
                            .label(fl!("app-library-group-create-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(confirm),
            )
    }
}
