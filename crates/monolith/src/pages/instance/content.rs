//! The Content tab (`UI/layouts/shared/content-tab`): type tabs, toolbar, and the content table.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{
    AnyElement, Anchor, App, AppContext as _, ClipboardItem, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, PathPromptOptions, Render, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};
use theseus::prelude::{ContentItem, OwnerType, ProjectType};

use crate::router::{ProjectTab, Route};
use crate::shell::navigate;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, Checkbox, InputEvent, InputFrame,
    MenuItem, TabsStyle, TextInput, TextSize as _, Toggle, Tooltip, icon_sized, open_menu, open_modal, spinner,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortField {
    Name,
    Author,
    Updated,
    Added,
}

impl SortField {
    const ALL: [Self; 4] = [Self::Name, Self::Author, Self::Updated, Self::Added];

    fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Author => "Author",
            Self::Updated => "Last updated",
            Self::Added => "Date added",
        }
    }

    fn alphabetical(self) -> bool {
        matches!(self, Self::Name | Self::Author)
    }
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
}

pub fn type_label(t: ProjectType) -> &'static str {
    match t {
        ProjectType::Mod => "Mods",
        ProjectType::ResourcePack => "Resource Packs",
        ProjectType::DataPack => "Data Packs",
        ProjectType::ShaderPack => "Shaders",
    }
}

/// The lowercase plural used in copy ("No mods installed").
fn type_noun(t: ProjectType) -> &'static str {
    match t {
        ProjectType::Mod => "mods",
        ProjectType::ResourcePack => "resource packs",
        ProjectType::DataPack => "data packs",
        ProjectType::ShaderPack => "shaders",
    }
}

/// The Browse route's project type for a content type.
fn browse_type(t: ProjectType) -> &'static str {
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

fn title(item: &ContentItem) -> String {
    item.project
        .as_ref()
        .map(|p| p.title.clone())
        .or_else(|| item.embedded_metadata.as_ref().and_then(|m| m.name.clone()))
        .unwrap_or_else(|| item.file_name.trim_end_matches(".disabled").to_string())
}

impl ContentTab {
    pub fn new(id: String, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search...", cx));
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
        };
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
    fn run_item<F, Fut>(&mut self, path: String, label: &'static str, f: F, cx: &mut Context<Self>)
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
                    super::show_error(label, &error, cx);
                }
                this.reload(cx);
            })
        })
        .detach();
    }

    fn toggle(&mut self, path: String, enable: bool, cx: &mut Context<Self>) {
        self.run_item(
            path,
            "Couldn't change the project",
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
            "Couldn't delete the project",
            |id, path| async move { theseus::instance::remove_project(&id, &path).await },
            cx,
        );
    }

    fn update_item(&mut self, path: String, cx: &mut Context<Self>) {
        self.run_item(
            path,
            "Couldn't update the project",
            |id, path| async move { theseus::instance::update_project(&id, &path, None).await.map(|_| ()) },
            cx,
        );
    }

    fn set_locked(&mut self, path: String, locked: bool, cx: &mut Context<Self>) {
        self.run_item(
            path,
            "Couldn't change the project",
            move |id, path| async move { theseus::instance::set_project_locked(&id, &path, locked).await },
            cx,
        );
    }

    /// Runs `op` over several rows one at a time, showing progress in the selection bar.
    fn bulk<F, Fut>(&mut self, verb: &'static str, paths: Vec<String>, op: F, cx: &mut Context<Self>)
    where
        F: Fn(String, String) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        if paths.is_empty() || self.bulk.is_some() {
            return;
        }
        let total = paths.len();
        let noun = type_noun(self.active);
        self.bulk = Some((format!("{verb} {{}}/{total} {noun}..."), 0, total));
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
            prompt: Some("Upload files".into()),
        });
        let id = self.id.clone();
        let kind = self.active;
        cx.spawn(async move |this, cx| {
            let paths = match receiver.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(error)) => {
                    cx.update(|cx| super::show_error("Couldn't open the file picker", &error, cx));
                    return;
                }
                _ => return,
            };
            let result = add_files(id, paths, kind).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    super::show_error("Couldn't add the file", &error, cx);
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
        match self.sort {
            SortField::Name => rows.sort_by_key(|i| title(i).to_lowercase()),
            SortField::Author => {
                rows.sort_by_key(|i| i.owner.as_ref().map(|o| o.name.to_lowercase()).unwrap_or_default())
            }
            SortField::Updated => rows.sort_by_key(|i| {
                std::cmp::Reverse(i.version.as_ref().and_then(|v| v.date_published.clone()).unwrap_or_default())
            }),
            SortField::Added => rows.sort_by_key(|i| std::cmp::Reverse(i.date_added.clone().unwrap_or_default())),
        }
        let default_ascending = self.sort.alphabetical();
        if self.ascending != default_ascending {
            rows.reverse();
        }
        rows
    }

    fn sort_menu(&self, event: &gpui::ClickEvent, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let mut items: Vec<MenuItem> = SortField::ALL
            .into_iter()
            .map(|field| {
                let weak = weak.clone();
                MenuItem::new(field.label(), move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if this.sort != field {
                            this.sort = field;
                            this.ascending = field.alphabetical();
                        }
                        cx.notify();
                    });
                })
                .checked(field == self.sort)
            })
            .collect();
        items.push(MenuItem::Divider);
        let (first, second) = if self.sort.alphabetical() { ("A-Z", "Z-A") } else { ("Newest first", "Oldest first") };
        let default_ascending = self.sort.alphabetical();
        for (label, ascending) in [(first, default_ascending), (second, !default_ascending)] {
            let weak = weak.clone();
            items.push(
                MenuItem::new(label, move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.ascending = ascending;
                        cx.notify();
                    });
                })
                .checked(self.ascending == ascending),
            );
        }
        open_menu(event.position(), Anchor::TopRight, items, cx);
    }

    fn filter_menu(&self, event: &gpui::ClickEvent, cx: &mut Context<Self>) {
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
            MenuItem::Heading("Updates".into()),
            entry("Update available", self.filter_updates, |t| t.filter_updates = !t.filter_updates),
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
            input.set_placeholder(format!("Search {count} {}...", type_noun(self.active)))
        });
        let sort_icon = match (self.sort.alphabetical(), self.ascending) {
            (true, true) => "arrow-down-a-z",
            (true, false) => "arrow-up-z-a",
            (false, false) => "clock-arrow-down",
            (false, true) => "clock-arrow-up",
        };
        let quick = |id: &'static str, label: &'static str, icon: &'static str, on: bool, f: fn(&mut Self), cx: &mut Context<Self>| {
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
                                        .label("Update all")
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
                                            this.bulk("Updating", paths, |id, path| async move {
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
                                Button::new("content-sort")
                                    .label(self.sort.label())
                                    .icon(sort_icon)
                                    .trailing_icon("chevrons-up-down")
                                    .size(ButtonSize::Lg)
                                    .on_click(cx.listener(|this, event, _, cx| this.sort_menu(event, cx))),
                            )
                            .child(
                                div().child(
                                    Button::icon_button(
                                        "content-refresh",
                                        "refresh-cw",
                                        if self.refreshing { "Refreshing..." } else { "Refresh" },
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
                            .child(quick("quick-updates", "Updates", "download", self.filter_updates, |t| t.filter_updates = !t.filter_updates, cx))
                            .child(quick("quick-disabled", "Disabled", "history", self.filter_disabled, |t| t.filter_disabled = !t.filter_disabled, cx))
                            .when(self.filter_enabled, |el| {
                                el.child(quick("quick-enabled", "Enabled", "power", true, |t| t.filter_enabled = false, cx))
                            })
                            .child(
                                Button::new("add-filter")
                                    .label("Add filter")
                                    .icon("funnel-plus")
                                    .icon_size(px(16.))
                                    .kind(ButtonKind::Outlined(None))
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, event, _, cx| this.filter_menu(event, cx))),
                            ),
                    ),
            )
            .text_color(t.base)
            .into_any_element()
    }

    fn row(&self, item: &ContentItem, index: usize, last: bool, widths: (f32, f32, f32), cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let path = item.file_path.clone();
        let busy = self.busy.contains(&path) || self.bulk.is_some();
        let selected = self.selected.contains(&path);
        let name = title(item);
        let bg = if selected { t.surface_2_5 } else if index % 2 == 1 { t.surface_1_5 } else { t.surface_2 };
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
                .child(div().text_sm_tw().child("Uploaded file"))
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
                    el.child(
                        div()
                            .truncate()
                            .text_base_tw()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .child(number),
                    )
                },
            )
            .child(div().truncate().text_base_tw().text_color(t.secondary).child(item.file_name.clone()));

        let version_slot: Option<AnyElement> = if item.locked {
            Some(
                Button::icon_button(SharedString::from(format!("lock-{path}")), "lock", "This project is locked to its current version until unfrozen.")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(true)
                    .into_any_element(),
            )
        } else if item.has_update {
            let p = path.clone();
            Some(
                Button::icon_button(SharedString::from(format!("update-{path}")), "download", &format!("Update {name}"))
                    .kind(ButtonKind::QuietFilled(ButtonColor::Green))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.update_item(p.clone(), cx)))
                    .into_any_element(),
            )
        } else if let Some(project) = item.project.as_ref() {
            let (instance, project_id, file_path) = (self.id.clone(), project.id.clone(), path.clone());
            let current = item.version.as_ref().map(|v| v.id.clone());
            let title = name.clone();
            Some(
                Button::icon_button(SharedString::from(format!("switch-{path}")), "arrow-left-right", "Switch version")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(busy)
                    .on_click(move |_, _, cx| {
                        SwitchVersionModal::open(
                            instance.clone(),
                            project_id.clone(),
                            file_path.clone(),
                            current.clone(),
                            title.clone(),
                            cx,
                        )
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
                    .tooltip(Tooltip::text(if enabled { "Disable" } else { "Enable" }))
                    .child(
                        Toggle::new(SharedString::from(format!("toggle-{path}")), enabled)
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle(toggle_path.clone(), !enabled, cx))),
                    )
                    .into_any_element()
            })
            .child(
                Button::icon_button(SharedString::from(format!("remove-{path}")), "trash", &format!("Delete {name}"))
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
            .child(
                Button::icon_button(SharedString::from(format!("more-{path}")), "more-vertical", "More options")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        let items = this.row_menu(&menu_item, cx);
                        open_menu(event.position(), Anchor::TopRight, items, cx);
                    })),
            );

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
            .when(last, |el| el.rounded_b(px(20.)))
            .child(summary)
            .child(version)
            .child(actions)
            .w(px(widths.0 + widths.1 + widths.2 + 32. + 24.))
            .into_any_element()
    }

    fn row_menu(&self, item: &ContentItem, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let weak = cx.weak_entity();
        let id = self.id.clone();
        let path = item.file_path.clone();
        let mut items = vec![MenuItem::new("Show file", move |_, _| {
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
                MenuItem::new("Copy link", move |_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(format!("https://modrinth.com/{kind}/{slug}")))
                })
                .icon("link"),
            );
        }
        items.push(MenuItem::Divider);
        let path = item.file_path.clone();
        let locked = item.locked;
        items.push(
            MenuItem::new(if locked { "Unfreeze version" } else { "Freeze version" }, move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.set_locked(path.clone(), !locked, cx));
            })
            .icon(if locked { "lock-open" } else { "lock" }),
        );
        items
    }

    fn confirm_delete(&mut self, targets: Vec<(String, String)>, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let count = targets.len();
        let noun = if count == 1 { targets[0].1.clone() } else { format!("{count} {}", type_noun(self.active)) };
        let view = cx.new(|_| crate::pages::placeholder::ConfirmModal {
            title: if count == 1 { "Delete project?".into() } else { format!("Delete {count} projects?").into() },
            body: format!("{noun} will be permanently deleted from this instance. This action cannot be undone.").into(),
            confirm: "Delete".into(),
            on_confirm: Box::new(move |_, cx| {
                let paths: Vec<String> = targets.iter().map(|(p, _)| p.clone()).collect();
                let _ = weak.update(cx, |this, cx| {
                    if paths.len() == 1 {
                        this.remove(paths[0].clone(), cx);
                    } else {
                        this.bulk("Deleting", paths, |id, path| async move {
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
            div()
                .ml_auto()
                .pl(px(32.))
                .flex()
                .items_center()
                .gap(px(2.))
                .child(
                    Button::new("bar-enable")
                        .label("Enable")
                        .icon("power")
                        .kind(ButtonKind::Quiet(None))
                        .disabled(all_enabled)
                        .tooltip(if all_enabled { "All selected content is already enabled" } else { "Enable" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.bulk("Enabling", enable_paths.clone(), |id, path| async move {
                                theseus::instance::toggle_disable_project(&id, &path, Some(true)).await.map(|_| ())
                            }, cx)
                        })),
                )
                .child(
                    Button::new("bar-disable")
                        .label("Disable")
                        .icon("power-off")
                        .kind(ButtonKind::Quiet(None))
                        .disabled(all_disabled)
                        .tooltip(if all_disabled { "All selected content is already disabled" } else { "Disable" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.bulk("Disabling", disable_paths.clone(), |id, path| async move {
                                theseus::instance::toggle_disable_project(&id, &path, Some(false)).await.map(|_| ())
                            }, cx)
                        })),
                )
                .when(!updatable.is_empty(), |el| {
                    el.child(
                        Button::icon_button("bar-update", "download", "Update")
                            .kind(ButtonKind::QuietFilled(ButtonColor::Green))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.bulk("Updating", updatable.clone(), |id, path| async move {
                                    theseus::instance::update_project(&id, &path, None).await.map(|_| ())
                                }, cx)
                            })),
                    )
                })
                .child(div().mx(px(4.)).w(px(1.)).h(px(24.)).bg(t.surface_5))
                .child(
                    Button::icon_button("bar-delete", "trash", "Delete")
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
                                        .child(format!("{count} selected")),
                                )
                                .child(div().mx(px(4.)).w(px(1.)).h(px(24.)).bg(t.surface_5))
                                .child(
                                    Button::new("bar-clear")
                                        .label("Clear")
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
            .label("Add content")
            .icon("plus")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Lg)
            .on_click(cx.listener(|this, _, _, cx| this.browse(cx))),
        Button::new("add-content-more")
            .icon("chevron-down")
            .tooltip("More ways to add content")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Lg)
            .on_click(cx.listener(|_, event: &gpui::ClickEvent, _, cx| {
                let weak = cx.weak_entity();
                open_menu(
                    event.position(),
                    Anchor::TopRight,
                    vec![MenuItem::new("Upload files", move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.upload(cx));
                    })
                    .icon("folder-open")],
                    cx,
                );
            })),
    )
    .into_any_element()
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
                            .child(div().text_xl_tw().font_weight(FontWeight::BOLD).text_color(t.contrast).child("Failed to load content"))
                            .child(div().text_color(t.secondary).child(error))
                            .child(
                                Button::new("content-retry")
                                    .label("Retry")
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

        if items.is_empty() {
            return super::empty_state(
                "box",
                "No content installed",
                "Upload or browse for content to get started.",
                vec![
                    Button::new("empty-upload")
                        .label("Upload files")
                        .icon("folder-open")
                        .kind(ButtonKind::Outlined(None))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| this.upload(cx)))
                        .into_any_element(),
                    Button::new("empty-browse")
                        .label("Browse content")
                        .icon("compass")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| this.browse(cx)))
                        .into_any_element(),
                ],
                cx,
            );
        }

        let toolbar = self.toolbar(&items, cx);
        let type_count = items.iter().filter(|i| i.project_type == self.active).count();
        let body: AnyElement = if type_count == 0 {
            let noun = type_noun(self.active);
            super::empty_state(
                type_icon(self.active),
                &format!("No {noun} installed"),
                &format!("Upload or browse for {noun} to get started."),
                vec![
                    Button::new("type-upload")
                        .label("Upload files")
                        .icon("folder-open")
                        .kind(ButtonKind::Outlined(None))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| this.upload(cx)))
                        .into_any_element(),
                    Button::new("type-browse")
                        .label(format!("Browse {noun}"))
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
            let table_w = f32::from(window.viewport_size().width - crate::shell::NAV_WIDTH - crate::shell::SIDEBAR_WIDTH) - 48. - 2.;
            let actions_w = 36. + 48. + 36. + 36. + 3. * 8.;
            let flexible = table_w - 24. - actions_w - 32.;
            let widths = (flexible * 1.2 / 2.2, flexible / 2.2, actions_w);
            let all_selected = !rows.is_empty() && rows.iter().all(|r| self.selected.contains(&r.file_path));
            let some_selected = rows.iter().any(|r| self.selected.contains(&r.file_path));
            let row_paths: Vec<String> = rows.iter().map(|r| r.file_path.clone()).collect();
            let header = div()
                .flex()
                .items_center()
                .gap(px(16.))
                .h(px(48.))
                .px(px(12.))
                .bg(t.surface_3)
                .rounded_t(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.secondary)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .w(px(widths.0))
                        .child(
                            Checkbox::new("select-all", all_selected || some_selected).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if row_paths.iter().all(|p| this.selected.contains(p)) {
                                        this.selected.clear();
                                    } else {
                                        this.selected.extend(row_paths.iter().cloned());
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .child("Project"),
                )
                .child(div().w(px(widths.1)).child("Version"))
                .child(div().flex_1().flex().justify_end().child("Actions"));
            let count = rows.len();
            let rendered: Vec<AnyElement> =
                rows.iter().enumerate().map(|(i, item)| self.row(item, i, i + 1 == count, widths, cx)).collect();
            div()
                .flex()
                .flex_col()
                .rounded(px(20.))
                .border_1()
                .border_color(t.surface_4)
                .shadow(vec![gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.05)).blur_radius(px(2.))])
                .child(header)
                .when(rendered.is_empty(), |el| {
                    el.child(
                        div()
                            .flex()
                            .justify_center()
                            .py(px(48.))
                            .border_t_1()
                            .border_color(t.surface_4)
                            .text_color(t.secondary)
                            .child("No content found."),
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
            .child(toolbar)
            .child(body)
            .into_any_element()
    }
}

/// Lists a project's versions compatible with the instance and switches the installed file to one
/// (`ContentUpdaterModal`, simplified).
pub struct SwitchVersionModal {
    instance: String,
    file_path: String,
    current: Option<String>,
    title: String,
    versions: Option<Result<Vec<theseus::prelude::Version>, String>>,
    switching: Option<String>,
}

impl SwitchVersionModal {
    fn open(
        instance: String,
        project_id: String,
        file_path: String,
        current: Option<String>,
        title: String,
        cx: &mut App,
    ) {
        let meta = crate::shell::store(cx).read(cx).instance(&instance).cloned();
        let view = cx.new(|cx| {
            let task = crate::backend::run(async move {
                theseus::cache::get_project_versions(&project_id, None).await
            });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                this.update(cx, |this: &mut Self, cx| {
                    this.versions = Some(match result {
                        Ok(versions) => {
                            let mut versions = versions.unwrap_or_default();
                            if let Some(meta) = &meta {
                                let set = &meta.applied_content_set;
                                let loader = set.loader.as_str();
                                versions.retain(|v| {
                                    v.game_versions.contains(&set.game_version)
                                        && (set.loader == theseus::prelude::ModLoader::Vanilla
                                            || v.loaders.iter().any(|l| l == loader || l == "minecraft")
                                            || v.loaders.iter().all(|l| {
                                                !matches!(l.as_str(), "fabric" | "forge" | "neoforge" | "quilt")
                                            }))
                                });
                            }
                            versions.sort_by(|a, b| b.date_published.cmp(&a.date_published));
                            Ok(versions)
                        }
                        Err(error) => Err(format!("{error:#}")),
                    });
                    cx.notify();
                })
            })
            .detach();
            Self { instance, file_path, current, title, versions: None, switching: None }
        });
        open_modal(view, cx);
    }

    fn switch(&mut self, version_id: String, cx: &mut Context<Self>) {
        self.switching = Some(version_id.clone());
        cx.notify();
        let (instance, path) = (self.instance.clone(), self.file_path.clone());
        let task = crate::backend::run(async move {
            theseus::instance::switch_project_version_with_dependencies(&instance, &path, &version_id).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.switching = None;
                match result {
                    Ok(_) => crate::ui::close_modal(cx),
                    Err(error) => super::show_error("Couldn't switch the version", &error, cx),
                }
                cx.notify();
            })
        })
        .detach();
    }
}

impl Render for SwitchVersionModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let body: AnyElement = match &self.versions {
            None => div()
                .flex()
                .justify_center()
                .py(px(24.))
                .child(spinner("versions-loading", px(24.), t.secondary))
                .into_any_element(),
            Some(Err(error)) => div().text_color(t.red).child(error.clone()).into_any_element(),
            Some(Ok(versions)) if versions.is_empty() => div()
                .text_color(t.secondary)
                .child("No compatible versions found.")
                .into_any_element(),
            Some(Ok(versions)) => {
                let mut list = div().flex().flex_col().gap(px(4.));
                for (i, version) in versions.iter().enumerate() {
                    let current = self.current.as_deref() == Some(version.id.as_str());
                    let id = version.id.clone();
                    let switching = self.switching.as_deref() == Some(version.id.as_str());
                    let channel_color = match version.version_type.as_str() {
                        "beta" => t.orange,
                        "alpha" => t.red,
                        _ => t.green,
                    };
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(12.))
                            .when(i % 2 == 0, |el| el.bg(t.surface_2))
                            .child(
                                div()
                                    .size(px(24.))
                                    .flex_none()
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(crate::theme::with_alpha(channel_color, 0.15))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(channel_color)
                                    .child(version.version_type.chars().next().unwrap_or('r').to_ascii_uppercase().to_string()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.contrast)
                                            .child(version.version_number.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_sm_tw()
                                            .text_color(t.secondary)
                                            .child(format!("{} • {}", version.name, crate::ui::time_ago(version.date_published))),
                                    ),
                            )
                            .child(
                                Button::new(SharedString::from(format!("switch-to-{}", version.id)))
                                    .label(if current { "Installed" } else if switching { "Switching..." } else { "Switch" })
                                    .kind(if current { ButtonKind::Base } else { ButtonKind::Colored(ButtonColor::Brand) })
                                    .size(ButtonSize::Sm)
                                    .disabled(current || self.switching.is_some())
                                    .on_click(cx.listener(move |this, _, _, cx| this.switch(id.clone(), cx))),
                            ),
                    );
                }
                list.into_any_element()
            }
        };
        crate::ui::ModalFrame::new(format!("Switch version of {}", self.title)).width(px(640.)).child(body)
    }
}
