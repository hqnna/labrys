//! The modpack's managed content: `ManagedContentCard` above the Content tab and
//! `ManagedContentModal` ("Modpack content").

use std::collections::{HashMap, HashSet};

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use theseus::data::LinkedModpackInfo;
use theseus::prelude::{ContentItem, OwnerType, ProjectType};

use crate::router::{ProjectTab, Route};
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonKind, ButtonSize, InputEvent, InputFrame, ModalFrame, TabsStyle, TextInput,
    Toggle, Tooltip, icon_sized, open_modal, spinner, time_ago,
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

/// "Search 41 projects": the active type's count.
fn search_placeholder(managed: &Managed, kind: ProjectType) -> String {
    let n = managed.counts.get(&kind).copied().unwrap_or(0);
    format!("Search {n} {}", if n == 1 { "project" } else { "projects" })
}

/// `ManagedContentModal`: the modpack's own files, with type tabs, search and enable toggles.
pub struct ManagedContentModal {
    instance_id: String,
    managed: Managed,
    items: Option<Result<Vec<ContentItem>, String>>,
    active: ProjectType,
    search: Entity<TextInput>,
    busy: HashSet<String>,
}

impl ManagedContentModal {
    fn new(instance_id: String, managed: Managed, cx: &mut Context<Self>) -> Self {
        let active = TYPES.into_iter().find(|t| managed.counts.get(t).copied().unwrap_or(0) > 0).unwrap_or(ProjectType::Mod);
        let search = cx.new(|cx| TextInput::new(search_placeholder(&managed, active), cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let mut modal = Self { instance_id, managed, items: None, active, search, busy: HashSet::new() };
        modal.reload(cx);
        modal
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let id = self.instance_id.clone();
        let task = crate::backend::run(async move { Ok(theseus::instance::get_linked_modpack_content(&id, None).await?) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.items = Some(result.map_err(|e| format!("{e:#}")));
                cx.notify();
            })
        })
        .detach();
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
}

impl Render for ManagedContentModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let selected = types.iter().position(|k| *k == self.active).unwrap_or(0);
        let mut tabs = crate::ui::Tabs::new("managed-types", selected).style(TabsStyle::Toolbar);
        for kind in &types {
            tabs = tabs.tab(super::content::type_label(*kind), None);
        }
        let ids = types.clone();
        let weak = cx.weak_entity();
        let tabs = tabs.on_select(move |i, _, _, cx| {
            let kind = ids[i];
            let _ = weak.update(cx, |this, cx| {
                this.active = kind;
                let placeholder = search_placeholder(&this.managed, kind);
                this.search.update(cx, |input, _| input.set_placeholder(placeholder));
                cx.notify();
            });
        });

        let query = self.search.read(cx).text().to_lowercase();
        let body: AnyElement = match &self.items {
            None => div()
                .h(px(240.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(spinner("managed-loading", px(24.), t.secondary))
                .child(div().text_color(t.secondary).child("Loading content..."))
                .into_any_element(),
            Some(Err(error)) => div().p(px(24.)).text_color(t.red).child(error.clone()).into_any_element(),
            Some(Ok(items)) => {
                let mut rows: Vec<&ContentItem> = items
                    .iter()
                    .filter(|i| i.project_type == self.active)
                    .filter(|i| {
                        query.is_empty()
                            || super::content::title(i).to_lowercase().contains(&query)
                            || i.file_name.to_lowercase().contains(&query)
                    })
                    .collect();
                rows.sort_by_key(|i| super::content::title(i).to_lowercase());
                if rows.is_empty() {
                    div()
                        .h(px(160.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(t.secondary)
                        .child(if items.is_empty() {
                            "This source does not include any managed content."
                        } else {
                            "No projects match your search."
                        })
                        .into_any_element()
                } else {
                    let mut list = div().flex().flex_col();
                    for (i, item) in rows.into_iter().enumerate() {
                        let path = item.file_path.clone();
                        let enabled = item.enabled;
                        let busy = self.busy.contains(&path);
                        let icon = item.project.as_ref().and_then(|p| p.icon_url.clone());
                        let owner = item.owner.clone();
                        list = list.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(16.))
                                .h(px(74.))
                                .px(px(24.))
                                .border_t_1()
                                .border_color(t.surface_4)
                                .bg(t.surface_2)
                                .child(
                                    div()
                                        .flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap(px(12.))
                                        .child(match &icon {
                                            Some(url) => Avatar::new(AvatarSource::from_icon(Some(url)), px(48.)).into_any_element(),
                                            None => div()
                                                .size(px(48.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(12.))
                                                .bg(t.surface_4)
                                                .child(icon_sized("file", px(24.), t.secondary))
                                                .into_any_element(),
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .min_w_0()
                                                .gap(px(2.))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(t.contrast)
                                                        .child(super::content::title(item)),
                                                )
                                                .when_some(owner, |el, owner| {
                                                    let avatar = Avatar::new(AvatarSource::from_icon(owner.avatar_url.as_deref()), px(20.));
                                                    el.child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(6.))
                                                            .child(if owner.owner_type == OwnerType::User { avatar.circle() } else { avatar })
                                                            .child(div().truncate().text_size(px(14.)).text_color(t.secondary).child(owner.name)),
                                                    )
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.contrast)
                                                .child(item.version.as_ref().map(|v| v.version_number.clone()).unwrap_or_default()),
                                        )
                                        .child(div().truncate().text_color(t.secondary).child(item.file_name.clone())),
                                )
                                .child(
                                    Toggle::new(SharedString::from(format!("managed-toggle-{i}")), enabled)
                                        .disabled(busy)
                                        .on_click(cx.listener(move |this, _, _, cx| this.toggle(path.clone(), !enabled, cx))),
                                ),
                        );
                    }
                    list.into_any_element()
                }
            }
        };

        ModalFrame::new("Modpack content")
            .title_element(title)
            .width(px(928.))
            .flush_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .p(px(24.))
                            .pb(px(16.))
                            .when(types.len() > 1, |el| el.child(div().flex().child(tabs)))
                            .child(InputFrame::new(&self.search).icon("search").medium()),
                    )
                    .child(body),
            )
            .actions(
                div()
                    .mx(px(-16.))
                    .mb(px(-16.))
                    .px(px(24.))
                    .py(px(16.))
                    .border_t_1()
                    .border_color(t.surface_4)
                    .child(summary(&self.managed.counts, true, &t)),
            )
    }
}
