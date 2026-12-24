//! The Content tab (`UI/layouts/shared/content-tab`): type tabs, toolbar, and the content table.

mod groups;

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{
    Focusable as _,
    AnyElement, Anchor, App, AppContext as _, ClipboardItem, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, PathPromptOptions, Render, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};
use theseus::instance::InstanceContentGroup;
use theseus::prelude::{ContentItem, OwnerType, ProjectType};

use self::groups::{DraggedRows, GroupBy, Section, UNGROUPED};

use crate::router::{ProjectTab, Route};
use crate::shell::navigate;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, Checkbox, InputEvent, InputFrame,
    MenuItem, TabsStyle, TextInput, TextSize as _, Toggle, TooltipExt as _, icon_sized, open_menu, open_modal, spinner,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SortField {
    Name,
    Author,
    Updated,
    Added,
}

impl SortField {
    pub(super) const ALL: [Self; 4] = [Self::Name, Self::Author, Self::Updated, Self::Added];

    pub(super) fn label(self) -> String {
        match self {
            Self::Name => fl!("app-screenshots-sort-name"),
            Self::Author => fl!("content-page-layout-sort-field-author"),
            Self::Updated => fl!("content-page-layout-sort-field-updated"),
            Self::Added => fl!("content-page-layout-sort-field-added"),
        }
    }

    pub(super) fn alphabetical(self) -> bool {
        matches!(self, Self::Name | Self::Author)
    }

    /// The Sort button's icon for this field and direction.
    pub(super) fn icon(self, ascending: bool) -> &'static str {
        match (self.alphabetical(), ascending) {
            (true, true) => "arrow-down-a-z",
            (true, false) => "arrow-up-z-a",
            (false, false) => "clock-arrow-down",
            (false, true) => "clock-arrow-up",
        }
    }
}

/// `useContentSort`: orders rows by `field`; `ascending` is A-Z / oldest first.
pub(super) fn sort_items(rows: &mut [&ContentItem], field: SortField, ascending: bool) {
    match field {
        SortField::Name => rows.sort_by_key(|i| title(i).to_lowercase()),
        SortField::Author => {
            rows.sort_by_key(|i| i.owner.as_ref().map(|o| o.name.to_lowercase()).unwrap_or_default())
        }
        SortField::Updated => rows.sort_by_key(|i| {
            std::cmp::Reverse(i.version.as_ref().and_then(|v| v.date_published.clone()).unwrap_or_default())
        }),
        SortField::Added => rows.sort_by_key(|i| std::cmp::Reverse(i.date_added.clone().unwrap_or_default())),
    }
    if ascending != field.alphabetical() {
        rows.reverse();
    }
}

pub(super) type SortChange = std::rc::Rc<dyn Fn(SortField, bool, &mut App)>;

/// `SortMenu.vue`: the fields, then the direction as full-width toolbar tabs. It stays open
/// (`remain-open`), so every choice reopens it with the new state.
pub(super) fn open_sort_menu(
    at: gpui::Point<gpui::Pixels>,
    sort: SortField,
    ascending: bool,
    on_change: SortChange,
    cx: &mut App,
) {
    let mut items: Vec<MenuItem> = SortField::ALL
        .into_iter()
        .map(|field| {
            let on_change = on_change.clone();
            MenuItem::new(field.label(), move |_, cx| {
                let ascending = if field == sort { ascending } else { field.alphabetical() };
                on_change(field, ascending, cx);
                open_sort_menu(at, field, ascending, on_change.clone(), cx);
            })
            .checked(field == sort)
        })
        .collect();
    let (first, second) = if sort.alphabetical() { ("A-Z".to_string(), "Z-A".to_string()) } else { (fl!("content-page-layout-sort-direction-date-descending"), fl!("content-page-layout-sort-direction-date-ascending")) };
    let default_ascending = sort.alphabetical();
    items.push(MenuItem::Element(std::rc::Rc::new(move |t| {
        let on_change = on_change.clone();
        let selected = if ascending == default_ascending { 0 } else { 1 };
        // Sized for the widest direction labels, like the original's invisible sizer tabs.
        div()
            .flex()
            .flex_col()
            .min_w(px(244.))
            .child(div().mb(px(8.)).mt(px(4.)).h(px(1.)).bg(t.surface_5))
            .child(
                crate::ui::Tabs::new("sort-direction", selected)
                    .style(TabsStyle::Toolbar)
                    .full_width(true)
                    .tab(first.clone(), None)
                    .tab(second.clone(), None)
                    .on_select(move |i, _, _, cx| {
                        let ascending = if i == 0 { default_ascending } else { !default_ascending };
                        on_change(sort, ascending, cx);
                        open_sort_menu(at, sort, ascending, on_change.clone(), cx);
                    }),
            )
            .into_any_element()
    })));
    open_menu(at, Anchor::TopRight, items, cx);
}

pub struct ContentTab {
    id: String,
    items: Option<Result<Vec<ContentItem>, String>>,
    refreshing: bool,
    search: Entity<TextInput>,
    active: ProjectType,
    filter_updates: bool,
    filter_disabled: bool,
    filter_enabled: bool,
    sort: SortField,
    /// `true` = A-Z / oldest first, the field's non-default direction for dates.
    ascending: bool,
    selected: HashSet<String>,
    /// Rows with an operation in flight, by file path.
    busy: HashSet<String>,
    bulk: Option<(String, usize, usize)>,
    /// The linked modpack's card, for modpack instances.
    managed: Option<super::managed::Managed>,
    /// Set while the modpack switches versions.
    updating_pack: bool,
    /// Custom content groups of this instance (all types), in display order.
    groups: Vec<InstanceContentGroup>,
    /// Group-by modes and collapsed sections (persisted per instance).
    view: groups::ViewState,
    creating_group: bool,
    ungrouping: bool,
    /// A just-created group whose name field opens on the next render.
    pending_rename: Option<String>,
    editing: Option<Editing>,
    /// Groups created while searching/filtering stay visible even when empty.
    created_while_filtering: HashSet<String>,
    /// The section under the pointer while rows are dragged.
    drop_section: Option<String>,
    /// File paths of the rows being dragged.
    dragging: Vec<String>,
    /// Where the Sort and Group by buttons are, so their menus open below them.
    sort_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    group_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
}

/// Records a trigger's bounds while it paints.
pub(super) fn track_bounds(cell: &std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>) -> impl IntoElement {
    let cell = cell.clone();
    gpui::canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// `TeleportOverflowMenu`'s placement: below the trigger, right edges aligned, 8px apart.
pub(super) fn below_end(bounds: gpui::Bounds<gpui::Pixels>) -> gpui::Point<gpui::Pixels> {
    gpui::point(bounds.right(), bounds.bottom() + px(8.))
}

/// The inline name editor of a group header (`InlineEditableText`).
struct Editing {
    group_id: String,
    input: Entity<TextInput>,
    invalid: bool,
    _blur: Option<gpui::Subscription>,
}

pub fn type_label(t: ProjectType) -> String {
    match t {
        ProjectType::Mod => fl!("app-browse-project-type-mods"),
        ProjectType::ResourcePack => fl!("app-browse-project-type-resource-packs"),
        ProjectType::DataPack => fl!("app-browse-project-type-data-packs"),
        ProjectType::ShaderPack => fl!("app-browse-project-type-shaders"),
    }
}

/// The lowercase plural used in copy ("No mods installed").
pub(super) fn type_noun(t: ProjectType) -> String {
    crate::i18n::project_type_sentence(browse_type(t), 2)
}

/// The Browse route's project type for a content type.
pub(super) fn browse_type(t: ProjectType) -> &'static str {
    match t {
        ProjectType::Mod => "mod",
        ProjectType::ResourcePack => "resourcepack",
        ProjectType::DataPack => "datapack",
        ProjectType::ShaderPack => "shader",
    }
}

fn type_icon(t: ProjectType) -> &'static str {
    match t {
        ProjectType::Mod => "box",
        ProjectType::ResourcePack => "paintbrush",
        ProjectType::DataPack => "braces",
        ProjectType::ShaderPack => "glasses",
    }
}

pub(super) fn title(item: &ContentItem) -> String {
    item.project
        .as_ref()
        .map(|p| p.title.clone())
        .or_else(|| item.embedded_metadata.as_ref().and_then(|m| m.name.clone()))
        .unwrap_or_else(|| item.file_name.trim_end_matches(".disabled").to_string())
}

impl ContentTab {
    pub fn new(id: String, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("filter-bar-search-placeholder"), cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let listen_id = id.clone();
        super::listen(cx, move |this: &mut Self, event, cx| {
            if super::is_instance_event(event, &listen_id) {
                this.reload(cx);
            }
        });
        let mut tab = Self {
            id,
            items: None,
            refreshing: false,
            search,
            active: ProjectType::Mod,
            filter_updates: false,
            filter_disabled: false,
            filter_enabled: false,
            sort: SortField::Name,
            ascending: true,
            selected: HashSet::new(),
            busy: HashSet::new(),
            bulk: None,
            managed: None,
            updating_pack: false,
            groups: Vec::new(),
            view: groups::ViewState::default(),
            creating_group: false,
            ungrouping: false,
            pending_rename: None,
            editing: None,
            created_while_filtering: HashSet::new(),
            drop_section: None,
            dragging: Vec::new(),
            sort_bounds: Default::default(),
            group_bounds: Default::default(),
        };
        tab.view = groups::ViewState::load(&tab.id);
        tab.reload(cx);
        tab.refresh_updates(cx);
        tab
    }

    fn types(&self, cx: &App) -> Vec<ProjectType> {
        let vanilla = crate::shell::store(cx)
            .read(cx)
            .instance(&self.id)
            .is_some_and(|m| m.applied_content_set.loader.as_str() == "vanilla");
        if vanilla {
            vec![ProjectType::ResourcePack, ProjectType::DataPack]
        } else {
            vec![ProjectType::Mod, ProjectType::ResourcePack, ProjectType::DataPack, ProjectType::ShaderPack]
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.load_managed(cx);
        self.load_groups(cx);
        let id = self.id.clone();
        let task = crate::backend::run(async move { theseus::instance::get_content_items(&id, None).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(items) => {
                        let paths: HashSet<_> = items.iter().map(|i| i.file_path.clone()).collect();
                        this.selected.retain(|p| paths.contains(p));
                        this.items = Some(Ok(items));
                    }
                    Err(error) => this.items = Some(Err(format!("{error:#}"))),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn load_groups(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move { theseus::instance::list_content_groups(id).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(groups) => this.groups = groups,
                    Err(error) => tracing::warn!("Failed to load content groups: {error:#}"),
                }
                cx.notify();
            })
        })
        .detach();
    }

    // ---- Grouping (`use-content-grouping.ts`) ----

    fn all_items(&self) -> &[ContentItem] {
        self.items.as_ref().and_then(|r| r.as_ref().ok()).map(Vec::as_slice).unwrap_or(&[])
    }

    fn filtering(&self, cx: &App) -> bool {
        !self.search.read(cx).text().trim().is_empty()
            || self.filter_updates
            || self.filter_disabled
            || self.filter_enabled
    }

    fn grouping_supported(&self) -> bool {
        groups::supports(self.active)
    }

    /// `groupByOptions`: Environment only when some item of the type has environment data.
    fn group_by_options(&self) -> Vec<GroupBy> {
        let has_env = self
            .all_items()
            .iter()
            .any(|i| i.project_type == self.active && groups::environment_of(i).is_some());
        GroupBy::ALL.into_iter().filter(|o| *o != GroupBy::Environment || has_env).collect()
    }

    fn group_by(&self) -> GroupBy {
        let value = self.view.group_by.get(groups::content_type(self.active)).copied();
        match value {
            Some(v) if self.group_by_options().contains(&v) => v,
            _ => GroupBy::None,
        }
    }

    fn set_group_by(&mut self, ty: ProjectType, value: GroupBy) {
        self.view.group_by.insert(groups::content_type(ty).to_string(), value);
        self.view.save(&self.id);
    }

    fn type_groups(&self) -> Vec<&InstanceContentGroup> {
        let ty = groups::content_type(self.active);
        self.groups.iter().filter(|g| g.content_type == ty).collect()
    }

    fn group_id_of(&self, item: &ContentItem) -> Option<String> {
        let key = groups::item_key(item);
        let ty = groups::content_type(self.active);
        self.groups
            .iter()
            .find(|g| g.content_type == ty && g.item_keys.contains(&key))
            .map(|g| g.id.clone())
    }

    /// The sections of the grouped table; empty when ungrouped.
    fn sections<'a>(&self, rows: &[&'a ContentItem], cx: &App) -> Vec<Section<'a>> {
        if !self.grouping_supported() {
            return Vec::new();
        }
        match self.group_by() {
            GroupBy::None => Vec::new(),
            GroupBy::Environment => groups::environment_sections(rows),
            GroupBy::Custom => {
                let filtering = self.filtering(cx);
                let mut custom: Vec<Section<'a>> = self
                    .type_groups()
                    .into_iter()
                    .map(|g| Section { id: g.id.clone(), group_id: Some(g.id.clone()), name: g.name.clone(), items: Vec::new() })
                    .collect();
                let mut ungrouped =
                    Section { id: UNGROUPED.to_string(), group_id: None, name: fl!("grouping-ungrouped").to_string(), items: Vec::new() };
                for row in rows {
                    match self.group_id_of(row).and_then(|id| custom.iter_mut().find(|s| s.id == id)) {
                        Some(section) => section.items.push(row),
                        None => ungrouped.items.push(row),
                    }
                }
                custom.push(ungrouped);
                custom.retain(|s| {
                    !s.items.is_empty()
                        || s.group_id.as_ref().is_some_and(|id| !filtering || self.created_while_filtering.contains(id))
                });
                custom
            }
        }
    }

    fn section_key(&self, section: &str, ty: ProjectType) -> String {
        format!("{}:{section}", groups::content_type(ty))
    }

    fn is_collapsed(&self, section: &str, cx: &App) -> bool {
        !self.filtering(cx) && self.view.collapsed.contains(&self.section_key(section, self.active))
    }

    fn set_collapsed(&mut self, section: &str, collapsed: bool, ty: ProjectType) {
        let key = self.section_key(section, ty);
        let changed = if collapsed { self.view.collapsed.insert(key) } else { self.view.collapsed.remove(&key) };
        if changed {
            self.view.save(&self.id);
        }
    }

    fn selected_items(&self) -> Vec<ContentItem> {
        self.all_items().iter().filter(|i| self.selected.contains(&i.file_path)).cloned().collect()
    }

    /// `defaultGroupName`: the first free "Group {n}", counting from the number of groups.
    fn default_group_name(&self) -> String {
        let groups = self.type_groups();
        let names: HashSet<String> = groups.iter().map(|g| g.name.trim().to_lowercase()).collect();
        let mut number = groups.len() + 1;
        while names.contains(&fl!("grouping-default-name", number = number).to_lowercase()) {
            number += 1;
        }
        fl!("grouping-default-name", number = number)
    }

    /// `createGroupFromSelection`: a new group holding the selected rows, opened for renaming.
    fn create_group(&mut self, cx: &mut Context<Self>) {
        if self.creating_group {
            return;
        }
        let ty = self.active;
        let mut keys: Vec<String> = Vec::new();
        for item in self.selected_items() {
            let key = groups::item_key(&item);
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        let name = self.default_group_name();
        self.creating_group = true;
        cx.notify();
        let (id, content_type) = (self.id.clone(), groups::content_type(ty).to_string());
        let task = crate::backend::run(async move {
            theseus::instance::create_content_group(id, content_type, name, keys).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.creating_group = false;
                match result {
                    Ok(group) => {
                        let keys: HashSet<&String> = group.item_keys.iter().collect();
                        for existing in this.groups.iter_mut().filter(|g| g.content_type == group.content_type) {
                            existing.item_keys.retain(|k| !keys.contains(k));
                        }
                        let has_items = !group.item_keys.is_empty();
                        this.set_group_by(ty, GroupBy::Custom);
                        this.set_collapsed(&group.id, false, ty);
                        if this.filtering(cx) {
                            this.created_while_filtering.insert(group.id.clone());
                        }
                        if this.active == ty {
                            this.pending_rename = Some(group.id.clone());
                        }
                        this.groups.insert(0, group);
                        if has_items {
                            this.selected.clear();
                        }
                        this.load_groups(cx);
                    }
                    Err(error) => crate::ui::notify_error(cx, &error),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Runs a group mutation after applying it locally, then re-reads the groups (`settle`).
    fn mutate_groups<Fut>(&mut self, fut: Fut, cx: &mut Context<Self>) -> gpui::Task<bool>
    where
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        cx.notify();
        let task = crate::backend::run(fut);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let ok = match result {
                    Ok(()) => true,
                    Err(error) => {
                        crate::ui::notify_error(cx, &error);
                        false
                    }
                };
                this.load_groups(cx);
                ok
            })
            .unwrap_or(false)
        })
    }

    /// `moveItems`: puts rows into a group (or none), skipping rows already there.
    fn move_items(&mut self, paths: &[String], group_id: Option<String>, cx: &mut Context<Self>) -> gpui::Task<bool> {
        let mut keys: Vec<String> = Vec::new();
        for item in self.all_items().iter().filter(|i| paths.contains(&i.file_path)) {
            if self.group_id_of(item) != group_id {
                let key = groups::item_key(item);
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        if keys.is_empty() {
            return gpui::Task::ready(true);
        }
        let ty = groups::content_type(self.active).to_string();
        let moved: HashSet<&String> = keys.iter().collect();
        for group in self.groups.iter_mut().filter(|g| g.content_type == ty) {
            group.item_keys.retain(|k| !moved.contains(k));
            if Some(&group.id) == group_id.as_ref() {
                group.item_keys.extend(keys.iter().cloned());
            }
        }
        let id = self.id.clone();
        self.mutate_groups(
            async move { theseus::instance::set_content_group_memberships(id, ty, keys, group_id).await },
            cx,
        )
    }

    /// The selection bar's "Ungroup": takes the selected rows out of their groups.
    fn ungroup_selection(&mut self, cx: &mut Context<Self>) {
        if self.ungrouping {
            return;
        }
        self.ungrouping = true;
        let paths: Vec<String> = self.selected.iter().cloned().collect();
        let ty = self.active;
        let task = self.move_items(&paths, None, cx);
        cx.spawn(async move |this, cx| {
            let ok = task.await;
            this.update(cx, |this, cx| {
                this.ungrouping = false;
                if ok {
                    this.set_group_by(ty, GroupBy::Custom);
                    this.selected.clear();
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn rename_group(&mut self, group_id: String, name: String, cx: &mut Context<Self>) -> gpui::Task<bool> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return gpui::Task::ready(false);
        }
        let Some(group) = self.groups.iter_mut().find(|g| g.id == group_id) else { return gpui::Task::ready(false) };
        if group.name == name {
            return gpui::Task::ready(true);
        }
        group.name = name.clone();
        self.mutate_groups(async move { theseus::instance::rename_content_group(group_id, name).await }, cx)
    }

    /// `requestDeleteGroup`: confirms first when the group still has content of this type.
    fn request_delete_group(&mut self, group_id: String, name: String, cx: &mut Context<Self>) {
        let has_items = self.all_items().iter().any(|i| {
            i.project_type == self.active && self.group_id_of(i).as_deref() == Some(group_id.as_str())
        });
        if !has_items {
            self.delete_group(group_id, cx);
            return;
        }
        let weak = cx.weak_entity();
        let view = cx.new(|_| groups::ConfirmDeleteGroup {
            name,
            on_delete: Box::new(move |cx| {
                let _ = weak.update(cx, |this, cx| this.delete_group(group_id.clone(), cx));
            }),
        });
        open_modal(view, cx);
    }

    fn delete_group(&mut self, group_id: String, cx: &mut Context<Self>) {
        self.set_collapsed(&group_id, false, self.active);
        self.groups.retain(|g| g.id != group_id);
        if self.editing.as_ref().is_some_and(|e| e.group_id == group_id) {
            self.editing = None;
        }
        self.mutate_groups(async move { theseus::instance::delete_content_group(group_id).await }, cx).detach();
    }

    fn can_move_group(&self, group_id: &str, direction: isize) -> bool {
        let groups = self.type_groups();
        let Some(index) = groups.iter().position(|g| g.id == group_id) else { return false };
        let target = index as isize + direction;
        target >= 0 && (target as usize) < groups.len()
    }

    fn move_group(&mut self, group_id: &str, direction: isize, cx: &mut Context<Self>) {
        if !self.can_move_group(group_id, direction) {
            return;
        }
        let ty = groups::content_type(self.active).to_string();
        let mut ids: Vec<String> = self.type_groups().iter().map(|g| g.id.clone()).collect();
        let index = ids.iter().position(|id| id == group_id).unwrap_or(0);
        ids.swap(index, (index as isize + direction) as usize);
        // `reorderContentGroups`: reorder this type's groups in place.
        let mut ordered: Vec<InstanceContentGroup> =
            ids.iter().filter_map(|id| self.groups.iter().find(|g| &g.id == id).cloned()).collect();
        ordered.reverse();
        for group in self.groups.iter_mut() {
            if group.content_type == ty
                && let Some(next) = ordered.pop()
            {
                *group = next;
            }
        }
        let id = self.id.clone();
        self.mutate_groups(async move { theseus::instance::set_content_group_order(id, ty, ids).await }, cx)
            .detach();
    }

    /// `startEditing` of the header's `InlineEditableText`: focus the field with the name selected.
    fn start_editing(&mut self, group_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.as_ref().is_some_and(|e| e.group_id == group_id) {
            return;
        }
        let Some(name) = self.groups.iter().find(|g| g.id == group_id).map(|g| g.name.clone()) else { return };
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_text(name, cx);
            input.select_text(cx);
            input
        });
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Submit => this.apply_editing(cx),
            InputEvent::Changed => {
                if let Some(editing) = &mut this.editing {
                    editing.invalid = false;
                }
                cx.notify();
            }
        })
        .detach();
        let handle = input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        let blur = cx.on_blur(&handle, window, |this, _, cx| this.apply_editing(cx));
        self.editing = Some(Editing { group_id: group_id.to_string(), input, invalid: false, _blur: Some(blur) });
        cx.notify();
    }

    /// `applyValue`: Enter or blur saves; an empty or too long name stays open, marked invalid.
    fn apply_editing(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else { return };
        let value = editing.input.read(cx).text().trim().to_string();
        let group_id = editing.group_id.clone();
        let original = self.groups.iter().find(|g| g.id == group_id).map(|g| g.name.clone()).unwrap_or_default();
        if value == original {
            self.editing = None;
            cx.notify();
            return;
        }
        if value.is_empty() || value.chars().count() > groups::MAX_NAME_LENGTH {
            editing.invalid = true;
            cx.notify();
            return;
        }
        self.editing = None;
        self.rename_group(group_id, value, cx).detach();
        cx.notify();
    }

    fn cancel_editing(&mut self, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            cx.notify();
        }
    }

    fn load_managed(&mut self, cx: &mut Context<Self>) {
        // `get_linked_modpack_info` is `None` for instances without a modpack. (The store can't be
        // read here: this also runs while the shell builds the page.)
        let task = crate::backend::run(super::managed::load(self.id.clone()));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(managed) => this.managed = managed,
                    Err(error) => tracing::warn!("Failed to load the linked modpack: {error:#}"),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// The card's "Switch version": `ContentUpdaterModal` for the modpack, then
    /// `update_managed_modrinth_version`.
    fn switch_pack_version(&mut self, cx: &mut Context<Self>) {
        let Some(managed) = self.managed.clone() else { return };
        let Some(meta) = crate::shell::store(cx).read(cx).instance(&self.id).cloned() else { return };
        let current = managed.info.version.as_ref().map(|v| v.id.clone());
        let opts = crate::pages::project::updater::UpdaterOptions {
            project_id: managed.info.project.id.clone(),
            project_type: "modpack".into(),
            project_name: managed.info.project.title.clone(),
            icon_url: managed.info.project.icon_url.clone(),
            game_version: meta.applied_content_set.game_version.clone(),
            loader: meta.applied_content_set.loader.as_str().to_string(),
            current_version: current.clone(),
            initial_version: current,
            mode: crate::pages::project::updater::UpdaterMode::Version { switch: true },
            warning: None,
        };
        let weak = cx.weak_entity();
        crate::pages::project::updater::open(
            opts,
            move |version, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.updating_pack = true;
                    cx.notify();
                    let id = this.id.clone();
                    let task = crate::backend::run(async move {
                        theseus::instance::update_managed_modrinth_version(&id, &version.id).await?;
                        Ok(())
                    });
                    cx.spawn(async move |this, cx| {
                        let result = task.await;
                        this.update(cx, |this, cx| {
                            this.updating_pack = false;
                            if let Err(error) = result {
                                super::show_error(&fl!("monolith-instance-content-couldnt-switch-the-modpack-version"), &error, cx);
                            }
                            this.reload(cx);
                        })
                    })
                    .detach();
                });
            },
            cx,
        );
    }

    fn managed_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let managed = self.managed.as_ref()?;
        let weak = cx.weak_entity();
        Some(super::managed::card(
            &self.id,
            managed,
            self.updating_pack,
            move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.switch_pack_version(cx));
            },
            cx,
        ))
    }

    /// Checks Modrinth for newer versions, then reloads (the refresh button).
    fn refresh_updates(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        cx.notify();
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            theseus::instance::sync_content_files(&id).await?;
            theseus::instance::refresh_content_updates(&id).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.refreshing = false;
                if let Err(error) = result {
                    tracing::warn!("Failed to refresh content updates: {error:#}");
                }
                this.reload(cx);
            })
        })
        .detach();
    }

    /// Runs a per-item backend call, marking the row busy until it finishes.
    fn run_item<F, Fut>(&mut self, path: String, label: String, f: F, cx: &mut Context<Self>)
    where
        F: FnOnce(String, String) -> Fut,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        self.busy.insert(path.clone());
        cx.notify();
        let task = crate::backend::run(f(self.id.clone(), path.clone()));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.busy.remove(&path);
                if let Err(error) = result {
                    super::show_error(&label, &error, cx);
                }
                this.reload(cx);
            })
        })
        .detach();
    }

    fn toggle(&mut self, path: String, enable: bool, cx: &mut Context<Self>) {
        self.run_item(
            path,
            fl!("monolith-instance-content-couldnt-change-the-project"),
            move |id, path| async move {
                theseus::instance::toggle_disable_project(&id, &path, Some(enable)).await.map(|_| ())
            },
            cx,
        );
    }

    fn remove(&mut self, path: String, cx: &mut Context<Self>) {
        self.selected.remove(&path);
        self.run_item(
            path,
            fl!("monolith-instance-content-couldnt-delete-the-project"),
            |id, path| async move { theseus::instance::remove_project(&id, &path).await },
            cx,
        );
    }

    fn update_item(&mut self, path: String, cx: &mut Context<Self>) {
        self.run_item(
            path,
            fl!("monolith-instance-content-couldnt-update-the-project"),
            |id, path| async move { theseus::instance::update_project(&id, &path, None).await.map(|_| ()) },
            cx,
        );
    }

    fn set_locked(&mut self, path: String, locked: bool, cx: &mut Context<Self>) {
        self.run_item(
            path,
            fl!("monolith-instance-content-couldnt-change-the-project"),
            move |id, path| async move { theseus::instance::set_project_locked(&id, &path, locked).await },
            cx,
        );
    }

    /// Runs `op` over several rows one at a time, showing progress in the selection bar.
    fn bulk<F, Fut>(&mut self, verb: String, paths: Vec<String>, op: F, cx: &mut Context<Self>)
    where
        F: Fn(String, String) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        if paths.is_empty() || self.bulk.is_some() {
            return;
        }
        let total = paths.len();
        let noun = type_noun(self.active);
        self.bulk = Some((fl!("monolith-bulk-progress", verb = verb, progress = "{}", total = total, contentType = noun), 0, total));
        cx.notify();
        let id = self.id.clone();
        cx.spawn(async move |this, cx| {
            let op = std::sync::Arc::new(op);
            for (i, path) in paths.into_iter().enumerate() {
                let (op, id) = (op.clone(), id.clone());
                let result = crate::backend::run(async move { op(id, path).await }).await;
                let stop = this
                    .update(cx, |this, cx| {
                        if let Some(bulk) = &mut this.bulk {
                            bulk.1 = i + 1;
                        }
                        cx.notify();
                        if let Err(error) = &result {
                            super::show_error(&fl!("monolith-instance-content-couldnt-finish-the-bulk-action"), error, cx);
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
                this.selected.clear();
                this.reload(cx);
            });
        })
        .detach();
    }

    fn upload(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(fl!("button-upload-files").into()),
        });
        let id = self.id.clone();
        let kind = self.active;
        cx.spawn(async move |this, cx| {
            let paths = match receiver.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(error)) => {
                    cx.update(|cx| super::show_error(&fl!("monolith-instance-content-couldnt-open-the-file-picker"), &error, cx));
                    return;
                }
                _ => return,
            };
            let paths = confirm_unknown_files(id.clone(), paths, cx).await;
            let result = add_files(id, paths, kind).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    super::show_error(&fl!("monolith-instance-content-couldnt-add-the-file"), &error, cx);
                }
                this.reload(cx);
            });
        })
        .detach();
    }

    fn browse(&self, cx: &mut App) {
        navigate(
            Route::Browse { project_type: browse_type(self.active).into(), instance: Some(self.id.clone()) },
            cx,
        );
    }

    /// The items of the active type after search, filters, and sorting.
    fn visible<'a>(&self, items: &'a [ContentItem], cx: &App) -> Vec<&'a ContentItem> {
        let query = self.search.read(cx).text().to_lowercase();
        let mut rows: Vec<&ContentItem> = items
            .iter()
            .filter(|i| i.project_type == self.active)
            .filter(|i| {
                query.is_empty()
                    || title(i).to_lowercase().contains(&query)
                    || i.file_name.to_lowercase().contains(&query)
                    || i.owner.as_ref().is_some_and(|o| o.name.to_lowercase().contains(&query))
            })
            .filter(|i| !self.filter_updates || i.has_update)
            .filter(|i| {
                // State filters are OR'ed together, like the original's multi-select category.
                match (self.filter_enabled, self.filter_disabled) {
                    (true, false) => i.enabled,
                    (false, true) => !i.enabled,
                    _ => true,
                }
            })
            .collect();
        sort_items(&mut rows, self.sort, self.ascending);
        rows
    }

    fn sort_menu(&self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        open_sort_menu(
            below_end(self.sort_bounds.get()),
            self.sort,
            self.ascending,
            std::rc::Rc::new(move |field, ascending, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.sort = field;
                    this.ascending = ascending;
                    cx.notify();
                });
            }),
            cx,
        );
    }

    /// `GroupMenu.vue`.
    fn group_menu(&self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let current = self.group_by();
        let items = self
            .group_by_options()
            .into_iter()
            .map(|option| {
                let weak = weak.clone();
                MenuItem::new(option.label(), move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.set_group_by(this.active, option);
                        cx.notify();
                    });
                })
                .checked(option == current)
            })
            .collect();
        open_menu(below_end(self.group_bounds.get()), Anchor::TopRight, items, cx);
    }

    fn filter_menu(&self, event: &gpui::ClickEvent, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let entry = |label: String, on: bool, f: fn(&mut Self)| {
            let weak = weak.clone();
            MenuItem::new(label, move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    f(this);
                    cx.notify();
                });
            })
            .checked(on)
        };
        let items = vec![
            MenuItem::Heading(fl!("content-metadata-filter-state").into()),
            entry(fl!("content-metadata-filter-state-enabled"), self.filter_enabled, |t| t.filter_enabled = !t.filter_enabled),
            entry(fl!("content-metadata-filter-state-disabled"), self.filter_disabled, |t| t.filter_disabled = !t.filter_disabled),
            MenuItem::Heading(fl!("content-metadata-filter-quick-updates").into()),
            entry(fl!("content-metadata-filter-update-available"), self.filter_updates, |t| t.filter_updates = !t.filter_updates),
        ];
        open_menu(event.position(), Anchor::TopLeft, items, cx);
    }

    fn toolbar(&self, items: &[ContentItem], cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let types = self.types(cx);
        let selected = types.iter().position(|ty| *ty == self.active).unwrap_or(0);
        let tab_types = types.clone();
        let weak = cx.weak_entity();
        let mut tabs = crate::ui::Tabs::new("content-types", selected).style(TabsStyle::Toolbar).on_select(
            move |i, _, _, cx| {
                let ty = tab_types[i];
                let _ = weak.update(cx, |this, cx| {
                    this.active = ty;
                    this.selected.clear();
                    cx.notify();
                });
            },
        );
        for ty in &types {
            tabs = tabs.tab(type_label(*ty), None);
        }
        let outdated = items.iter().filter(|i| i.project_type == self.active && i.has_update).count();
        let count = items.iter().filter(|i| i.project_type == self.active).count();
        self.search.update(cx, |input, _| {
            input.set_placeholder(fl!("content-page-layout-search-placeholder", count = count,
                contentType = crate::i18n::project_type_sentence(browse_type(self.active), count as f64)))
        });
        let sort_icon = self.sort.icon(self.ascending);
        let quick = |id: &'static str, label: &str, icon: &'static str, on: bool, f: fn(&mut Self), cx: &mut Context<Self>| {
            super::quick_filter(id, label, Some(icon), on, cx).on_click(cx.listener(move |this, _, _, cx| {
                f(this);
                cx.notify();
            }))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .min_h(px(42.))
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .when(types.len() > 1, |el| el.child(tabs))
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .when(outdated > 0, |el| {
                                el.child(
                                    Button::new("update-all")
                                        .label(fl!("content-page-layout-update-all"))
                                        .icon("download")
                                        .kind(ButtonKind::QuietFilled(ButtonColor::Brand))
                                        .size(ButtonSize::Lg)
                                        .disabled(self.bulk.is_some())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let paths = this
                                                .items
                                                .as_ref()
                                                .and_then(|r| r.as_ref().ok())
                                                .map(|items| {
                                                    items
                                                        .iter()
                                                        .filter(|i| i.project_type == this.active && i.has_update && !i.locked)
                                                        .map(|i| i.file_path.clone())
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            this.bulk(fl!("monolith-instance-content-updating"), paths, |id, path| async move {
                                                theseus::instance::update_project(&id, &path, None).await.map(|_| ())
                                            }, cx);
                                        })),
                                )
                            })
                            .child(split_add_button(cx)),
                    ),
            )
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
                                div().relative().child(
                                    Button::new("content-sort")
                                        .label(self.sort.label())
                                        .icon(sort_icon)
                                        .trailing_icon("chevrons-up-down")
                                        .size(ButtonSize::Lg)
                                        .on_click(cx.listener(|this, _, _, cx| this.sort_menu(cx))),
                                )
                                .child(track_bounds(&self.sort_bounds)),
                            )
                            .when(self.grouping_supported(), |el| {
                                el.child(
                                    div()
                                        .relative()
                                        .child(
                                            Button::new("content-group-by")
                                                .label(self.group_by().label())
                                                .icon("list-tree")
                                                .trailing_icon("chevrons-up-down")
                                                .size(ButtonSize::Lg)
                                                .on_click(cx.listener(|this, _, _, cx| this.group_menu(cx))),
                                        )
                                        .child(track_bounds(&self.group_bounds)),
                                )
                                .child(
                                    Button::icon_button("content-new-group", "square-plus", &fl!("grouping-new-group"))
                                        .kind(ButtonKind::Outlined(None))
                                        .size(ButtonSize::Lg)
                                        .disabled(self.creating_group || count == 0)
                                        .on_click(cx.listener(|this, _, _, cx| this.create_group(cx))),
                                )
                            })
                            .child(
                                div().child(
                                    Button::icon_button(
                                        "content-refresh",
                                        "refresh-cw",
                                        &if self.refreshing { fl!("label-refreshing") } else { fl!("button-refresh") },
                                    )
                                    .kind(ButtonKind::Outlined(None))
                                    .size(ButtonSize::Lg)
                                    .disabled(self.refreshing)
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh_updates(cx))),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .pt(px(16.))
                            .child(quick("quick-updates", &fl!("content-metadata-filter-quick-updates"), "download", self.filter_updates, |t| t.filter_updates = !t.filter_updates, cx))
                            .child(quick("quick-disabled", &fl!("content-metadata-filter-state-disabled"), "history", self.filter_disabled, |t| t.filter_disabled = !t.filter_disabled, cx))
                            .when(self.filter_enabled, |el| {
                                el.child(quick("quick-enabled", &fl!("content-metadata-filter-state-enabled"), "power", true, |t| t.filter_enabled = false, cx))
                            })
                            .child(
                                super::quick_filter("add-filter", &fl!("button-add-filter"), Some("funnel-plus"), false, cx)
                                    .on_click(cx.listener(|this, event, _, cx| this.filter_menu(event, cx))),
                            ),
                    ),
            )
            .text_color(t.base)
            .into_any_element()
    }

    /// One table row. `drag` shows the grip and makes the row draggable between groups;
    /// `drop_active` paints it as part of the section under a drag.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        item: &ContentItem,
        index: usize,
        last: bool,
        widths: (f32, f32, f32),
        drag: Option<bool>,
        drop_active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme().clone();
        let path = item.file_path.clone();
        let busy = self.busy.contains(&path) || self.bulk.is_some();
        let selected = self.selected.contains(&path);
        let name = title(item);
        let bg = if drop_active {
            t.surface_3
        } else if selected {
            t.surface_2_5
        } else if index % 2 == 1 {
            t.surface_1_5
        } else {
            t.surface_2
        };
        let dragged = cx.has_active_drag() && self.dragging.contains(&path);
        let dimmed = !item.enabled;
        let key = SharedString::from(path.clone());

        let icon = item
            .project
            .as_ref()
            .and_then(|p| p.icon_url.clone())
            .map(|u| AvatarSource::Url(u.into()))
            .or_else(|| {
                item.embedded_metadata
                    .as_ref()
                    .and_then(|m| m.icon_path.clone())
                    .map(|p| AvatarSource::Path(PathBuf::from(p)))
            })
            .unwrap_or(AvatarSource::None);
        let project_link = item.project.as_ref().map(|p| p.id.clone());
        let instance_id = self.id.clone();
        let title_el = div()
            .id(SharedString::from(format!("title-{path}")))
            .flex()
            .items_center()
            .min_w_0()
            .text_base_tw()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.contrast)
            .child(div().truncate().child(name.clone()))
            .when_some(project_link, |el, project| {
                el.cursor_pointer().hover(|s| s.underline()).on_click(move |_, _, cx| {
                    navigate(
                        Route::Project {
                            id: project.clone().into(),
                            tab: ProjectTab::Description,
                            instance: Some(instance_id.clone()),
                        },
                        cx,
                    )
                })
            });
        let subtitle: AnyElement = if let Some(owner) = &item.owner {
            let avatar = Avatar::new(AvatarSource::from_icon(owner.avatar_url.as_deref()), px(24.));
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .min_w_0()
                .child(if owner.owner_type == OwnerType::User { avatar.circle() } else { avatar })
                .child(div().truncate().text_sm_tw().text_color(t.secondary).child(owner.name.clone()))
                .into_any_element()
        } else if item.project.is_none() {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_color(t.secondary)
                .child(div().mx(px(4.)).child(icon_sized("upload", px(16.), t.secondary)))
                .child(div().text_sm_tw().child(fl!("content-card-uploaded-file")))
                .into_any_element()
        } else {
            div().into_any_element()
        };

        let toggle_path = path.clone();
        let enabled = item.enabled;
        let summary = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .min_w_0()
            .w(px(widths.0))
            .flex_none()
            .when(drag.is_some(), |el| {
                el.child(icon_sized("grip-vertical", px(20.), t.secondary).cursor(gpui::CursorStyle::OpenHand))
            })
            .child(Checkbox::new(SharedString::from(format!("sel-{path}")), selected).on_click(cx.listener({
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
                    .child(Avatar::new(icon, px(48.)).radius(px(14.)).tint_by(item.project.as_ref().map(|p| p.id.clone()).unwrap_or_else(|| path.clone())))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .min_w_0()
                            .child(title_el)
                            .child(subtitle),
                    ),
            );

        let version = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .min_w_0()
            .w(px(widths.1))
            .flex_none()
            .when(dimmed, |el| el.opacity(0.5))
            .when_some(
                item.version
                    .as_ref()
                    .map(|v| v.version_number.clone())
                    .or_else(|| item.embedded_metadata.as_ref().and_then(|m| m.version.clone())),
                |el, number| {
                    // `versionLink`: the version number opens its version page.
                    let link = item.project.as_ref().zip(item.version.as_ref()).map(|(p, v)| (p.id.clone(), v.id.clone()));
                    let instance = self.id.clone();
                    el.child(
                        div()
                            .id(SharedString::from(format!("version-{path}")))
                            .flex()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_base_tw()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.contrast)
                                    .child(number),
                            )
                            .when_some(link, |el, (project, version)| {
                                el.cursor_pointer().hover(|s| s.underline()).on_click(move |_, _, cx| {
                                    navigate(
                                        Route::Project {
                                            id: project.clone().into(),
                                            tab: ProjectTab::Version(version.clone().into()),
                                            instance: Some(instance.clone()),
                                        },
                                        cx,
                                    )
                                })
                            }),
                    )
                },
            )
            .child(div().truncate().text_base_tw().text_color(t.secondary).child(item.file_name.clone()));

        let version_slot: Option<AnyElement> = if item.locked {
            Some(
                Button::icon_button(SharedString::from(format!("lock-{path}")), "lock", &fl!("content-card-frozen"))
                    .kind(ButtonKind::Quiet(None))
                    .disabled(true)
                    .into_any_element(),
            )
        } else if item.has_update {
            let p = path.clone();
            Some(
                Button::icon_button(SharedString::from(format!("update-{path}")), "download", &fl!("monolith-instance-content-update-project", name = name.clone()))
                    .kind(ButtonKind::QuietFilled(ButtonColor::Green))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.update_item(p.clone(), cx)))
                    .into_any_element(),
            )
        } else if let Some(project) = item.project.as_ref() {
            let (instance, file_path) = (self.id.clone(), path.clone());
            let current = item.version.as_ref().map(|v| v.id.clone());
            let project = project.clone();
            let kind = match item.project_type {
                ProjectType::Mod => "mod",
                ProjectType::ResourcePack => "resourcepack",
                ProjectType::DataPack => "datapack",
                ProjectType::ShaderPack => "shader",
            };
            Some(
                Button::icon_button(SharedString::from(format!("switch-{path}")), "arrow-left-right", &fl!("instances-updater-modal-header-switch"))
                    .kind(ButtonKind::Quiet(None))
                    .disabled(busy)
                    .on_click(move |_, _, cx| {
                        open_switch_version(instance.clone(), file_path.clone(), &project, kind, current.clone(), cx)
                    })
                    .into_any_element(),
            )
        } else {
            None
        };

        let remove_path = path.clone();
        let remove_name = name.clone();
        let menu_item = item.clone();
        let actions = div()
            .flex()
            .flex_1()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .child(div().w(px(36.)).flex().justify_center().children(version_slot))
            .child(if busy && self.busy.contains(&path) {
                div().w(px(48.)).flex().justify_center().child(spinner(SharedString::from(format!("busy-{path}")), px(20.), t.secondary)).into_any_element()
            } else {
                div()
                    .id(SharedString::from(format!("toggle-wrap-{path}")))
                    .tooltip_text(if enabled { fl!("button-disable") } else { fl!("button-enable") })
                    .child(
                        Toggle::new(SharedString::from(format!("toggle-{path}")), enabled)
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle(toggle_path.clone(), !enabled, cx))),
                    )
                    .into_any_element()
            })
            .child(
                Button::icon_button(SharedString::from(format!("remove-{path}")), "trash", &fl!("monolith-instance-content-delete-named", name = name.clone()))
                    .kind(ButtonKind::Quiet(None))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if window.modifiers().shift {
                            this.remove(remove_path.clone(), cx);
                        } else {
                            this.confirm_delete(vec![(remove_path.clone(), remove_name.clone())], cx);
                        }
                    })),
            )
            .child({
                let bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>> = Default::default();
                let at = bounds.clone();
                div()
                    .relative()
                    .child(
                        Button::icon_button(SharedString::from(format!("more-{path}")), "more-vertical", &fl!("app-behavior-settings-hidden-instances-more-options"))
                            .kind(ButtonKind::Quiet(None))
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let items = this.row_menu(&menu_item, cx);
                                open_menu(below_end(at.get()), Anchor::TopRight, items, cx);
                            })),
                    )
                    .child(track_bounds(&bounds))
            });

        // Dragging a selected row carries the whole selection along (grabbed row first).
        let drag_paths: Vec<String> = if selected {
            let mut paths = vec![path.clone()];
            paths.extend(
                self.all_items()
                    .iter()
                    .filter(|i| i.file_path != path && self.selected.contains(&i.file_path))
                    .map(|i| i.file_path.clone()),
            );
            paths
        } else {
            vec![path.clone()]
        };
        let weak = cx.weak_entity();
        div()
            .id(key)
            .flex()
            .items_center()
            .gap(px(16.))
            .h(px(74.))
            .px(px(12.))
            .bg(bg)
            .border_t_1()
            .border_color(t.surface_4)
            .when(last, |el| el.rounded_b(px(19.)))
            .when(dragged, |el| el.opacity(0.5))
            .when(drag == Some(true), |el| {
                el.on_drag(DraggedRows { paths: drag_paths, item: item.clone() }, move |drag, _, _, cx| {
                    let paths = drag.paths.clone();
                    let _ = weak.update(cx, |this, cx| {
                        this.dragging = paths;
                        cx.notify();
                    });
                    cx.new(|_| groups::DragPreview { item: drag.item.clone(), count: drag.paths.len() })
                })
            })
            .child(summary)
            .child(version)
            .child(actions)
            .w(px(widths.0 + widths.1 + widths.2 + 32. + 24.))
            .into_any_element()
    }

    /// The grouped table body: per section a header, then its rows (or the empty-group hint).
    fn grouped_rows(
        &mut self,
        sections: &[Section<'_>],
        widths: (f32, f32, f32),
        can_drag: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = cx.theme().clone();
        if let Some(id) = self.pending_rename.take() {
            self.start_editing(&id, window, cx);
        }
        let dragging = cx.has_active_drag() && !self.dragging.is_empty();
        let section_of = |path: &String| {
            sections.iter().find(|s| s.items.iter().any(|i| &i.file_path == path)).map(|s| s.id.as_str())
        };
        let drop_target = self.drop_section.clone().filter(|target| {
            dragging && self.dragging.iter().any(|p| section_of(p) != Some(target.as_str()))
        });
        let drag = can_drag.then_some(self.bulk.is_none());
        let n = sections.len();
        let mut out = Vec::with_capacity(n);
        for (si, section) in sections.iter().enumerate() {
            let collapsed = self.is_collapsed(&section.id, cx);
            let last_section = si + 1 == n;
            let active = drop_target.as_deref() == Some(section.id.as_str());
            let show_empty = !collapsed && section.items.is_empty() && section.group_id.is_some();
            let header_last = last_section && (collapsed || (section.items.is_empty() && !show_empty));
            let mut children = vec![self.section_header(section, collapsed, header_last, active, window, cx)];
            if show_empty {
                children.push(
                    div()
                        .flex()
                        .items_center()
                        .h(px(56.))
                        .px(px(16.))
                        .border_t_1()
                        .border_color(t.surface_4)
                        .bg(if active { t.surface_3 } else { t.surface_2 })
                        .text_color(t.secondary)
                        .when(last_section, |el| el.rounded_b(px(19.)))
                        .child(fl!("content-page-layout-groups-empty"))
                        .into_any_element(),
                );
            } else if !collapsed {
                let len = section.items.len();
                for (i, item) in section.items.iter().enumerate() {
                    children.push(self.row(item, i, last_section && i + 1 == len, widths, drag, active, cx));
                }
            }
            let (id, group_id) = (section.id.clone(), section.group_id.clone());
            let move_id = id.clone();
            out.push(
                div()
                    .id(SharedString::from(format!("section-{id}")))
                    .flex()
                    .flex_col()
                    .children(children)
                    .when(can_drag, |el| {
                        el.on_drag_move::<DraggedRows>(cx.listener(move |this, event: &gpui::DragMoveEvent<DraggedRows>, _, cx| {
                            let inside = event.bounds.contains(&event.event.position);
                            if inside && this.drop_section.as_deref() != Some(move_id.as_str()) {
                                this.drop_section = Some(move_id.clone());
                                cx.notify();
                            } else if !inside && this.drop_section.as_deref() == Some(move_id.as_str()) {
                                this.drop_section = None;
                                cx.notify();
                            }
                        }))
                        .on_drop(cx.listener(move |this, drag: &DraggedRows, _, cx| {
                            this.drop_section = None;
                            this.dragging.clear();
                            this.move_items(&drag.paths, group_id.clone(), cx).detach();
                            cx.notify();
                        }))
                    })
                    .into_any_element(),
            );
        }
        out
    }

    /// `section-header.vue` with `ContentGroupHeader.vue` in its slot.
    fn section_header(
        &self,
        section: &Section<'_>,
        collapsed: bool,
        last: bool,
        drop_active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme().clone();
        let id = section.id.clone();
        let hover_group: SharedString = format!("content-group-{id}").into();
        let ty = self.active;
        let toggle = {
            let id = id.clone();
            move |this: &mut Self, cx: &mut Context<Self>| {
                let collapsed = this.view.collapsed.contains(&this.section_key(&id, ty));
                this.set_collapsed(&id, !collapsed, ty);
                cx.notify();
            }
        };
        let editable = section.group_id.is_some();
        let editing = self.editing.as_ref().filter(|e| Some(&e.group_id) == section.group_id.as_ref());
        let name: AnyElement = if let Some(editing) = editing {
            // Size the field to its text like the original's `after:content-[attr(data-value)]`.
            let text: SharedString = editing.input.read(cx).text().to_string().into();
            let style = window.text_style();
            let run = gpui::TextRun {
                len: text.len(),
                font: gpui::Font { weight: FontWeight::SEMIBOLD, ..style.font() },
                color: t.base,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let width = window.text_system().shape_line(text.clone(), px(16.), &[run], None).width;
            div()
                .id(SharedString::from(format!("group-name-edit-{id}")))
                .flex()
                .items_center()
                .h(px(24.))
                .w(width + px(2.))
                .min_w(px(12.))
                .max_w(px(384.))
                .border_b_1()
                .border_color(if editing.invalid { t.red } else { t.contrast })
                .text_base_tw()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.base)
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.cancel_editing(cx);
                    }
                }))
                .child(editing.input.clone())
                .into_any_element()
        } else if let Some(group_id) = section.group_id.clone() {
            div()
                .id(SharedString::from(format!("group-name-{id}")))
                .h(px(24.))
                .flex()
                .items_center()
                .max_w(px(384.))
                .min_w_0()
                .border_b_1()
                .border_color(gpui::transparent_black())
                .cursor(gpui::CursorStyle::IBeam)
                .text_base_tw()
                .font_weight(FontWeight::SEMIBOLD)
                .child(div().truncate().child(section.name.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.start_editing(&group_id, window, cx)))
                .into_any_element()
        } else {
            div().truncate().child(section.name.clone()).into_any_element()
        };
        let count = section.items.len();
        let chevron = icon_sized("dropdown", px(20.), t.secondary)
            .group_hover(format!("chevron-{id}"), |s| s.text_color(t.base))
            .when(!collapsed, |el| el.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5))));
        let toggle_chevron = toggle.clone();
        let toggle_fill = toggle.clone();
        div()
            .group(hover_group.clone())
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(48.))
            .px(px(16.))
            .border_t_1()
            .border_color(t.surface_4)
            .when(drop_active, |el| el.bg(t.surface_3))
            .when(last, |el| el.rounded_b(px(19.)))
            .child(
                div()
                    .id(SharedString::from(format!("toggle-{id}")))
                    .group(SharedString::from(format!("chevron-{id}")))
                    .flex()
                    .flex_none()
                    .cursor_pointer()
                    .tooltip_text(if collapsed { fl!("grouping-expand") } else { fl!("grouping-collapse") })
                    .on_click(cx.listener(move |this, _, _, cx| toggle_chevron(this, cx)))
                    .child(chevron),
            )
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.base)
                    .group_hover(hover_group.clone(), |s| s.text_color(t.contrast))
                    .child(name)
                    .when(count > 0, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .px(px(8.))
                                .py(px(4.))
                                .rounded_full()
                                .border_1()
                                .border_color(t.surface_3)
                                .bg(t.surface_2)
                                .text_size(px(14.))
                                .line_height(px(14.))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(t.secondary)
                                .child(count.to_string()),
                        )
                    }),
            )
            .child(
                div()
                    .id(SharedString::from(format!("toggle-fill-{id}")))
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| toggle_fill(this, cx))),
            )
            .when_some(section.group_id.clone().filter(|_| editable), |el, group_id| {
                let (up, down, rename, delete) = (group_id.clone(), group_id.clone(), group_id.clone(), group_id.clone());
                let name = section.name.clone();
                el.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .opacity(0.)
                        .group_hover(hover_group.clone(), |s| s.opacity(1.))
                        .child(
                            Button::icon_button(SharedString::from(format!("group-up-{id}")), "arrow-up", &fl!("grouping-move-up"))
                                .kind(ButtonKind::Quiet(None))
                                .size(ButtonSize::Sm)
                                .disabled(!self.can_move_group(&group_id, -1))
                                .on_click(cx.listener(move |this, _, _, cx| this.move_group(&up, -1, cx))),
                        )
                        .child(
                            Button::icon_button(SharedString::from(format!("group-down-{id}")), "arrow-down", &fl!("grouping-move-down"))
                                .kind(ButtonKind::Quiet(None))
                                .size(ButtonSize::Sm)
                                .disabled(!self.can_move_group(&group_id, 1))
                                .on_click(cx.listener(move |this, _, _, cx| this.move_group(&down, 1, cx))),
                        )
                        .child(
                            Button::icon_button(SharedString::from(format!("group-rename-{id}")), "edit", &fl!("content-groups-rename"))
                                .kind(ButtonKind::Quiet(None))
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |this, _, window, cx| this.start_editing(&rename, window, cx))),
                        )
                        .child(
                            Button::icon_button(SharedString::from(format!("group-delete-{id}")), "trash", &fl!("external-files-permissions-card-remove-group"))
                                .kind(ButtonKind::Quiet(None))
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.request_delete_group(delete.clone(), name.clone(), cx)
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn row_menu(&self, item: &ContentItem, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let weak = cx.weak_entity();
        let id = self.id.clone();
        let path = item.file_path.clone();
        let mut items = vec![MenuItem::new(fl!("button-show-file"), move |_, _| {
            let (id, path) = (id.clone(), path.clone());
            let _ = crate::backend::run(async move {
                let full = theseus::instance::get_mod_full_path(&id, &path).await?;
                open::that_detached(full.parent().unwrap_or(&full))?;
                Ok(())
            });
        })
        .icon("folder-open")];
        if let Some(project) = &item.project {
            let slug = project.slug.clone().unwrap_or_else(|| project.id.clone());
            let kind = browse_type(item.project_type);
            items.push(
                MenuItem::new(fl!("button-copy-link"), move |_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(format!("https://modrinth.com/{kind}/{slug}")))
                })
                .icon("clipboard-copy"),
            );
        }
        items.push(MenuItem::Divider);
        let path = item.file_path.clone();
        let locked = item.locked;
        items.push(
            MenuItem::new(if locked { fl!("app-instance-mods-unfreeze-content") } else { fl!("app-instance-mods-freeze-content") }, move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.set_locked(path.clone(), !locked, cx));
            })
            .icon(if locked { "lock-open" } else { "lock" }),
        );
        items
    }

    fn confirm_delete(&mut self, targets: Vec<(String, String)>, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let count = targets.len();
        let noun = if count == 1 { targets[0].1.clone() } else { format!("{} {}", crate::i18n::format_number(count as f64), type_noun(self.active)) };
        let view = cx.new(|_| crate::pages::placeholder::ConfirmModal {
            title: if count == 1 { fl!("monolith-instance-content-delete-project").into() } else { fl!("monolith-instance-content-delete-projects-title", count = count).into() },
            body: fl!("monolith-instance-content-delete-body", items = noun.clone()).into(),
            confirm: fl!("app-library-instance-action-delete").into(),
            on_confirm: Box::new(move |_, cx| {
                let paths: Vec<String> = targets.iter().map(|(p, _)| p.clone()).collect();
                let _ = weak.update(cx, |this, cx| {
                    if paths.len() == 1 {
                        this.remove(paths[0].clone(), cx);
                    } else {
                        this.bulk(fl!("content-dependency-warning-deleting-label"), paths, |id, path| async move {
                            theseus::instance::remove_project(&id, &path).await
                        }, cx);
                    }
                });
            }),
        });
        open_modal(view, cx);
    }

    /// The floating bar shown while rows are selected (`ContentSelectionBar.vue`).
    pub fn selection_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.selected.is_empty() && self.bulk.is_none() {
            return None;
        }
        let t = cx.theme().clone();
        let items: Vec<ContentItem> = self
            .items
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(|items| items.iter().filter(|i| self.selected.contains(&i.file_path)).cloned().collect())
            .unwrap_or_default();
        let all_enabled = items.iter().all(|i| i.enabled);
        let all_disabled = items.iter().all(|i| !i.enabled);
        let updatable: Vec<String> = items.iter().filter(|i| i.has_update && !i.locked).map(|i| i.file_path.clone()).collect();
        let paths: Vec<String> = items.iter().map(|i| i.file_path.clone()).collect();
        let targets: Vec<(String, String)> = items.iter().map(|i| (i.file_path.clone(), title(i))).collect();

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
            let (enable_paths, disable_paths) = (paths.clone(), paths.clone());
            let supported = self.grouping_supported();
            let any_grouped = items.iter().any(|i| self.group_id_of(i).is_some());
            div()
                .ml_auto()
                .pl(px(32.))
                .flex()
                .items_center()
                .gap(px(2.))
                .when(supported, |el| {
                    el.child(
                        Button::new("bar-group")
                            .label(fl!("grouping-group"))
                            .icon("square-plus")
                            .kind(ButtonKind::Quiet(None))
                            .tooltip(fl!("grouping-group"))
                            .disabled(self.ungrouping || self.creating_group)
                            .on_click(cx.listener(|this, _, _, cx| this.create_group(cx))),
                    )
                })
                .when(supported && any_grouped, |el| {
                    el.child(
                        Button::new("bar-ungroup")
                            .label(fl!("grouping-ungroup"))
                            .icon("minus")
                            .kind(ButtonKind::Quiet(None))
                            .tooltip(fl!("grouping-ungroup"))
                            .disabled(self.creating_group || self.ungrouping)
                            .on_click(cx.listener(|this, _, _, cx| this.ungroup_selection(cx))),
                    )
                })
                .child(
                    Button::new("bar-enable")
                        .label(fl!("button-enable"))
                        .icon("power")
                        .kind(ButtonKind::Quiet(None))
                        .disabled(all_enabled)
                        .tooltip(if all_enabled { fl!("content-selection-bar-all-already-enabled") } else { fl!("button-enable") })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.bulk(fl!("monolith-instance-content-enabling"), enable_paths.clone(), |id, path| async move {
                                theseus::instance::toggle_disable_project(&id, &path, Some(true)).await.map(|_| ())
                            }, cx)
                        })),
                )
                .child(
                    Button::new("bar-disable")
                        .label(fl!("button-disable"))
                        .icon("power-off")
                        .kind(ButtonKind::Quiet(None))
                        .disabled(all_disabled)
                        .tooltip(if all_disabled { fl!("content-selection-bar-all-already-disabled") } else { fl!("button-disable") })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.bulk(fl!("monolith-instance-content-disabling"), disable_paths.clone(), |id, path| async move {
                                theseus::instance::toggle_disable_project(&id, &path, Some(false)).await.map(|_| ())
                            }, cx)
                        })),
                )
                .when(!updatable.is_empty(), |el| {
                    el.child(
                        Button::icon_button("bar-update", "download", &fl!("app-action-bar-update"))
                            .kind(ButtonKind::QuietFilled(ButtonColor::Green))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.bulk(fl!("monolith-instance-content-updating"), updatable.clone(), |id, path| async move {
                                    theseus::instance::update_project(&id, &path, None).await.map(|_| ())
                                }, cx)
                            })),
                    )
                })
                .child(div().mx(px(4.)).w(px(1.)).h(px(24.)).bg(t.surface_5))
                .child(
                    Button::icon_button("bar-delete", "trash", &fl!("app-library-instance-action-delete"))
                        .kind(ButtonKind::QuietFilled(ButtonColor::Red))
                        .on_click(cx.listener(move |this, _, _, cx| this.confirm_delete(targets.clone(), cx))),
                )
                .into_any_element()
        };
        let count = self.selected.len();
        Some(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .p(px(16.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("selection-bar")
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
                                        .child(fl!("content-selection-bar-selected-count-simple", count = count)),
                                )
                                .child(div().mx(px(4.)).w(px(1.)).h(px(24.)).bg(t.surface_5))
                                .child(
                                    Button::new("bar-clear")
                                        .label(fl!("filter-bar-clear"))
                                        .kind(ButtonKind::Quiet(None))
                                        .disabled(self.bulk.is_some())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.selected.clear();
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(content),
                )
                .into_any_element(),
        )
    }
}

/// The brand "Add content" split button with its "More ways to add content" menu.
fn split_add_button(cx: &mut Context<ContentTab>) -> AnyElement {
    super::split_button(
        Button::new("add-content")
            .label(fl!("content-page-layout-add-content"))
            .icon("plus")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Lg)
            .on_click(cx.listener(|this, _, _, cx| this.browse(cx))),
        Button::new("add-content-more")
            .icon("chevron-down")
            .tooltip(fl!("content-page-layout-more-add-options"))
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Lg)
            .on_click(cx.listener(|_, event: &gpui::ClickEvent, _, cx| {
                let weak = cx.weak_entity();
                open_menu(
                    event.position(),
                    Anchor::TopRight,
                    vec![MenuItem::new(fl!("button-upload-files"), move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.upload(cx));
                    })
                    .icon("folder-open")],
                    cx,
                );
            })),
    )
    .into_any_element()
}

/// `confirmUnknownFileInstallation`: asks about each file that isn't on Modrinth, one at a time,
/// and returns the files to add. "Sandbox and install" turns the instance's sandbox on first.
async fn confirm_unknown_files(id: String, paths: Vec<PathBuf>, cx: &mut gpui::AsyncApp) -> Vec<PathBuf> {
    use crate::pages::unknown_file::{Choice, Mode, UnknownFileWarning, disable_warning, enable_instance_sandbox};
    let checked = paths.clone();
    let recognized = crate::backend::run(async move {
        let mut recognized = Vec::new();
        for path in &checked {
            recognized.push(theseus::instance::is_file_on_modrinth(path).await.unwrap_or(true));
        }
        Ok(recognized)
    })
    .await
    .unwrap_or_default();
    let mut confirmed = Vec::new();
    for (path, recognized) in paths.into_iter().zip(recognized) {
        let (warn, overrides) = cx.update(|cx| {
            let store = crate::shell::store(cx).read(cx);
            let warn = store.settings.as_ref().is_none_or(|s| s.warn_on_unknown_modpacks);
            let overrides = store
                .instances
                .iter()
                .find(|meta| meta.instance.id == id)
                .map(|meta| meta.launch_overrides.sandbox.clone());
            (warn, overrides)
        });
        if recognized || !warn {
            confirmed.push(path);
            continue;
        }
        let offer = crate::pages::unknown_file::offer_sandbox(overrides).await;
        let (sender, receiver) = futures::channel::oneshot::channel();
        let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        cx.update(|cx| {
            UnknownFileWarning::show(Mode::Mod, file_name, Vec::new(), offer, move |choice, _| {
                let _ = sender.send(choice);
            }, cx)
        });
        match receiver.await.unwrap_or(Choice::Cancel) {
            Choice::Cancel => {}
            Choice::Continue { dont_show_again } => {
                if dont_show_again {
                    cx.update(|cx| {
                        crate::shell::store(cx).update(cx, |store, _| {
                            if let Some(settings) = store.settings.as_mut() {
                                settings.warn_on_unknown_modpacks = false;
                            }
                        });
                        disable_warning(cx);
                    });
                }
                confirmed.push(path);
            }
            Choice::Sandbox => match enable_instance_sandbox(id.clone()).await {
                Ok(()) => confirmed.push(path),
                Err(error) => cx.update(|cx| crate::ui::notify_error(cx, &error)),
            },
        }
    }
    confirmed
}

async fn add_files(id: String, paths: Vec<PathBuf>, kind: ProjectType) -> anyhow::Result<()> {
    crate::backend::run(async move {
        for path in paths {
            theseus::instance::add_project_from_path(&id, &path, Some(kind)).await?;
        }
        Ok(())
    })
    .await
}

impl Render for ContentTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let items = match &self.items {
            None => {
                return div()
                    .flex()
                    .justify_center()
                    .py(px(48.))
                    .child(spinner("content-loading", px(32.), t.secondary))
                    .into_any_element();
            }
            Some(Err(error)) => {
                let error = error.clone();
                return div()
                    .flex()
                    .justify_center()
                    .p(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(16.))
                            .p(px(24.))
                            .rounded(px(16.))
                            .bg(t.surface_3)
                            .child(div().text_xl_tw().font_weight(FontWeight::BOLD).text_color(t.contrast).child(fl!("content-page-layout-failed-to-load")))
                            .child(div().text_color(t.secondary).child(error))
                            .child(
                                Button::new("content-retry")
                                    .label(fl!("servers-play-retry"))
                                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.items = None;
                                        this.reload(cx);
                                    })),
                            ),
                    )
                    .into_any_element();
            }
            Some(Ok(items)) => items.clone(),
        };

        let card = self.managed_card(cx);
        if items.is_empty() {
            let empty = super::empty_state(
                "box",
                &if card.is_some() { fl!("content-page-layout-empty-no-extra-content-installed") } else { fl!("content-page-layout-empty-no-content-installed") },
                &fl!("content-page-layout-empty-projects-hint"),
                vec![
                    Button::new("empty-upload")
                        .label(fl!("button-upload-files"))
                        .icon("folder-open")
                        .kind(ButtonKind::Outlined(None))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| this.upload(cx)))
                        .into_any_element(),
                    Button::new("empty-browse")
                        .label(fl!("content-page-layout-empty-browse-content"))
                        .icon("compass")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| this.browse(cx)))
                        .into_any_element(),
                ],
                cx,
            );
            return div().flex().flex_col().gap(px(16.)).children(card).child(empty).into_any_element();
        }

        let toolbar = self.toolbar(&items, cx);
        let type_count = items.iter().filter(|i| i.project_type == self.active).count();
        let body: AnyElement = if type_count == 0 {
            super::empty_state(
                type_icon(self.active),
                &fl!("content-page-layout-empty-no-type-installed", contentType = browse_type(self.active)),
                &fl!("content-page-layout-empty-type-hint", contentType = browse_type(self.active)),
                vec![
                    Button::new("type-upload")
                        .label(fl!("button-upload-files"))
                        .icon("folder-open")
                        .kind(ButtonKind::Outlined(None))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| this.upload(cx)))
                        .into_any_element(),
                    Button::new("type-browse")
                        .label(fl!("content-page-layout-empty-browse-type", contentType = browse_type(self.active)))
                        .icon("compass")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| this.browse(cx)))
                        .into_any_element(),
                ],
                cx,
            )
        } else {
            let rows = self.visible(&items, cx);
            // Column widths: 1.2fr project, 1fr version, actions sized to their buttons.
            let table_w = f32::from(window.viewport_size().width - crate::shell::NAV_WIDTH - crate::shell::sidebar_width()) - 48. - 2.;
            let actions_w = 36. + 48. + 36. + 36. + 3. * 8.;
            let flexible = table_w - 24. - actions_w - 32.;
            let widths = (flexible * 1.2 / 2.2, flexible / 2.2, actions_w);
            let all_selected = !rows.is_empty() && rows.iter().all(|r| self.selected.contains(&r.file_path));
            let some_selected = !all_selected && rows.iter().any(|r| self.selected.contains(&r.file_path));
            let row_paths: Vec<String> = rows.iter().map(|r| r.file_path.clone()).collect();
            let sections = self.sections(&rows, cx);
            let can_drag = !sections.is_empty() && self.group_by() == GroupBy::Custom && sections.len() > 1;
            let header = div()
                .flex()
                .items_center()
                .gap(px(16.))
                .h(px(48.))
                .px(px(12.))
                .bg(t.surface_3)
                .rounded_t(px(19.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.secondary)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .w(px(widths.0))
                        .when(can_drag, |el| el.child(div().size(px(20.)).flex_none()))
                        .child(
                            Checkbox::new("select-all", all_selected).indeterminate(some_selected).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    // `toggleSelectAll`: any selection clears, otherwise select every row.
                                    if row_paths.iter().any(|p| this.selected.contains(p)) {
                                        this.selected.clear();
                                    } else {
                                        this.selected.extend(row_paths.iter().cloned());
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .child(fl!("update-all-modal-project")),
                )
                .child(div().w(px(widths.1)).child(fl!("version-content-version")))
                .child(div().flex_1().flex().justify_end().child(fl!("instance-settings-sharing-active-invites-actions")));
            let count = rows.len();
            let rendered: Vec<AnyElement> = if sections.is_empty() {
                rows.iter().enumerate().map(|(i, item)| self.row(item, i, i + 1 == count, widths, None, false, cx)).collect()
            } else {
                self.grouped_rows(&sections, widths, can_drag, window, cx)
            };
            div()
                .flex()
                .flex_col()
                .rounded(px(20.))
                .border_1()
                .border_color(t.surface_4)
                .shadow(vec![gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.05)).blur_radius(px(2.))])
                .child(header)
                .when(rendered.is_empty() && sections.is_empty(), |el| {
                    el.child(
                        div()
                            .flex()
                            .justify_center()
                            .py(px(48.))
                            .border_t_1()
                            .border_color(t.surface_4)
                            .text_color(t.secondary)
                            .child(fl!("content-page-layout-no-content-found")),
                    )
                })
                .children(rendered)
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .pb(if self.selected.is_empty() { px(0.) } else { px(88.) })
            .when_some(card, |el, card| {
                el.child(card).child(
                    div()
                        .text_size(px(24.))
                        .line_height(px(32.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.contrast)
                        .child(fl!("content-page-layout-additional-content")),
                )
            })
            .child(toolbar)
            .child(body)
            .into_any_element()
    }
}

/// Opens `ContentUpdaterModal` in switch mode and swaps the installed file for the chosen version.
pub(super) fn open_switch_version(
    instance: String,
    file_path: String,
    project: &theseus::prelude::ContentItemProject,
    project_type: &str,
    current: Option<String>,
    cx: &mut App,
) {
    let Some(meta) = crate::shell::store(cx).read(cx).instance(&instance).cloned() else { return };
    let opts = crate::pages::project::updater::UpdaterOptions {
        project_id: project.id.clone(),
        project_type: project_type.to_string(),
        project_name: project.title.clone(),
        icon_url: project.icon_url.clone(),
        game_version: meta.applied_content_set.game_version.clone(),
        loader: meta.applied_content_set.loader.as_str().to_string(),
        current_version: current.clone(),
        initial_version: current,
        mode: crate::pages::project::updater::UpdaterMode::Version { switch: true },
        warning: None,
    };
    crate::pages::project::updater::open(
        opts,
        move |version, _, cx| {
            let (instance, path) = (instance.clone(), file_path.clone());
            let task = crate::backend::run(async move {
                theseus::instance::switch_project_version_with_dependencies(&instance, &path, &version.id).await
            });
            cx.spawn(async move |cx| {
                if let Err(error) = task.await {
                    cx.update(|cx| super::show_error(&fl!("monolith-instance-content-couldnt-switch-the-version"), &error, cx));
                }
            })
            .detach();
        },
        cx,
    );
}
