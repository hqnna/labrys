//! The modpack's managed content: `ManagedContentCard` above the Content tab and
//! `ManagedContentModal` ("Modpack content").

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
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
    TabsStyle, TextInput, Toggle, Tooltip, icon_sized, open_menu, open_modal, spinner, time_ago,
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
    let (one, many) = match t {
        ProjectType::Mod => ("mod", "mods"),
        ProjectType::ResourcePack => ("resource pack", "resource packs"),
        ProjectType::DataPack => ("data pack", "data packs"),
        ProjectType::ShaderPack => ("shader", "shaders"),
    };
    let word = if n == 1 { one } else { many };
    let word = if title { word.split(' ').map(crate::ui::capitalize).collect::<Vec<_>>().join(" ") } else { word.to_string() };
    format!("{n} {word}")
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
        return div().font_weight(FontWeight::MEDIUM).text_color(t.secondary).child("No provided content").into_any_element();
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
                                .child("Modpack content"),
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
                        .label("View content")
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
                    Button::icon_button("managed-settings", "wrench", "Installation settings")
                        .kind(ButtonKind::Outlined(None))
                        .size(ButtonSize::Lg)
                        .tooltip("Installation settings")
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
                        .child(icon_sized("lock", px(20.), t.secondary))
                        .child("Provided by")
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
                                    .tooltip(Tooltip::text(
                                        published.with_timezone(&chrono::Local).format("%B %-d, %Y at %-I:%M %p").to_string(),
                                    ))
                                    .child(icon_sized("clock", px(20.), t.secondary))
                                    .child(format!("Updated {}", time_ago(published))),
                            ),
                    )
                }),
        )
        .when(managed.info.version.is_some(), |el| {
            el.child(
                Button::new("managed-switch")
                    .label(if updating { "Updating..." } else { "Switch version" })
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
    filter_enabled: bool,
    filter_disabled: bool,
    /// Selected rows, by file path.
    selected: HashSet<String>,
    /// `(label with "{}" for progress, done, total)` while a bulk toggle runs.
    bulk: Option<(String, usize, usize)>,
    sort_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl ManagedContentModal {
    fn new(instance_id: String, managed: Managed, cx: &mut Context<Self>) -> Self {
        let active = TYPES.into_iter().find(|t| managed.counts.get(t).copied().unwrap_or(0) > 0).unwrap_or(ProjectType::Mod);
        let search = cx.new(|cx| TextInput::new("Search projects", cx));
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
            filter_enabled: false,
            filter_disabled: false,
            selected: HashSet::new(),
            bulk: None,
            sort_bounds: Default::default(),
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
                    super::show_error("Couldn't change the project", &error, cx);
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
        let verb = if enable { "Enabling" } else { "Disabling" };
        self.bulk = Some((format!("{verb} {{}}/{total} {}...", if total == 1 { "project" } else { "projects" }), 0, total));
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
                            super::show_error("Couldn't finish the bulk action", error, cx);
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
                    super::show_error("Couldn't change the project", &error, cx);
                }
                this.reload(cx);
            })
        })
        .detach();
    }

    fn matches_filters(&self, item: &ContentItem) -> bool {
        item.project_type == self.active
            && match (self.filter_enabled, self.filter_disabled) {
                (true, false) => item.enabled,
                (false, true) => !item.enabled,
                _ => true,
            }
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

    /// The "Add filter" dropdown (the State category; updates are hidden here).
    fn filter_menu(&self, event: &ClickEvent, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let entry = |label: &'static str, on: bool, f: fn(&mut Self)| {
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
            MenuItem::Heading("State".into()),
            entry("Enabled", self.filter_enabled, |t| t.filter_enabled = !t.filter_enabled),
            entry("Disabled", self.filter_disabled, |t| t.filter_disabled = !t.filter_disabled),
        ];
        open_menu(event.position(), Anchor::TopLeft, items, cx);
    }

    /// The row's "More options" menu (`overflowOptions` + the instance's `menu(item)`).
    fn row_menu(&self, item: &ContentItem, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let weak = cx.weak_entity();
        let mut items = Vec::new();
        if let (false, Some(project), Some(version)) = (item.locked, item.project.clone(), item.version.clone()) {
            let (instance, path, kind) = (self.instance_id.clone(), item.file_path.clone(), super::content::browse_type(item.project_type));
            items.push(
                MenuItem::new("Switch version", move |_, cx| {
                    super::content::open_switch_version(instance.clone(), path.clone(), &project, kind, Some(version.id.clone()), cx)
                })
                .icon("arrow-left-right"),
            );
        }
        let (id, path) = (self.instance_id.clone(), item.file_path.clone());
        items.push(
            MenuItem::new("Show file", move |_, _| {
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
                MenuItem::new("Copy link", move |_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(format!("https://modrinth.com/{kind}/{slug}")))
                })
                .icon("clipboard-copy"),
            );
        }
        items.push(MenuItem::Divider);
        let (path, locked) = (item.file_path.clone(), item.locked);
        items.push(
            MenuItem::new(if locked { "Unfreeze version" } else { "Freeze version" }, move |_, cx| {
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
                .child(div().text_size(px(14.)).child("Override file"))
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
                            .tooltip(Tooltip::text(if enabled { "Disable" } else { "Enable" }))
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
                                Button::icon_button(SharedString::from(format!("managed-more-{path}")), "more-vertical", "More options")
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
                        .label("Enable")
                        .icon("power")
                        .kind(ButtonKind::Quiet(None))
                        .disabled(all_enabled)
                        .tooltip(if all_enabled { "All selected content is already enabled" } else { "Enable" })
                        .on_click(cx.listener(|this, _, _, cx| this.bulk_toggle(true, cx))),
                )
                .child(
                    Button::new("managed-bar-disable")
                        .label("Disable")
                        .icon("power-off")
                        .kind(ButtonKind::Quiet(None))
                        .disabled(all_disabled)
                        .tooltip(if all_disabled { "All selected content is already disabled" } else { "Disable" })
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
                            .child(format!("{} selected", self.selected.len())),
                    )
                    .child(div().mx(px(4.)).w(px(1.)).h(px(24.)).bg(t.surface_5))
                    .child(
                        Button::new("managed-bar-clear")
                            .label("Clear")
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
                    .child("Modpack content"),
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

        let query = self.search.read(cx).text().trim().to_lowercase();
        let all = self.all_items();
        // "Search {n} projects": the active type after filters, before the search.
        let searchable = all.iter().filter(|i| self.matches_filters(i)).count();
        self.search.update(cx, |input, _| {
            input.set_placeholder(format!("Search {searchable} {}", if searchable == 1 { "project" } else { "projects" }))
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

        let quick = |id: &'static str, label: &'static str, icon: &'static str, on: bool, f: fn(&mut Self), cx: &mut Context<Self>| {
            super::quick_filter(id, label, Some(icon), on, cx).on_click(cx.listener(move |this, _, _, cx| {
                f(this);
                cx.notify();
            }))
        };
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
                            .child(quick("managed-quick-disabled", "Disabled", "history", self.filter_disabled, |t| t.filter_disabled = !t.filter_disabled, cx))
                            .when(self.filter_enabled, |el| {
                                el.child(quick("managed-quick-enabled", "Enabled", "power", true, |t| t.filter_enabled = false, cx))
                            })
                            .child(
                                super::quick_filter("managed-add-filter", "Add filter", Some("funnel-plus"), false, cx)
                                    .on_click(cx.listener(|this, event, _, cx| this.filter_menu(event, cx))),
                            ),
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
                    .child(div().text_size(px(14.)).child("Loading content..."))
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
                    .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child("No content found"))
                    .child(div().text_color(t.secondary).child("This source does not include any managed content."))
                    .into_any_element(),
            )
            .into_any_element(),
            Some(Ok(_)) if rows.is_empty() => {
                centered(div().text_color(t.secondary).child("No projects match your search.").into_any_element()).into_any_element()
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
                            .child("Project"),
                    )
                    .child(div().w(px(widths.1)).child("Version"))
                    .child(div().flex_1().flex().justify_end().child("Actions"));
                let rendered: Vec<AnyElement> = rows.iter().enumerate().map(|(i, item)| self.row(item, i, widths, cx)).collect();
                div()
                    .id("managed-table")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(header)
                    .children(rendered)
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
        ModalFrame::new("Modpack content")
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
