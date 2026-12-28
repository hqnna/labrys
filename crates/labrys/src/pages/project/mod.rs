//! The Project page (`pages/project/Index.vue`): header, Description / Versions / Gallery tabs and
//! the project info sidebar.

mod gallery;
pub mod install;
mod sidebar;
pub mod updater;
mod version;
mod versions;

use std::rc::Rc;

use gpui::{
    AnyElement, Anchor, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};
use theseus::prelude::*;
use theseus::data::{Organization, Project, TeamMember, Version};

use self::install::InstallTarget;
use super::Crumb;
use super::browse::data;
use crate::router::{ProjectTab, Route};
use crate::store::Store;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, InputEvent, MarkdownDoc,
    MarkdownView, MenuItem, TabsStyle, TagItem, TextInput, TextSize as _, TooltipExt as _,
    compact_number_short, icon_sized, loader_label, open_menu, spinner,
};

/// Everything the page shows about the project.
pub struct Data {
    pub project: Project,
    /// The v3 project (`environment`, `link_urls`, `mrpack_loaders`, …) as raw JSON.
    pub v3: serde_json::Value,
    /// Newest first.
    pub versions: Vec<Version>,
    pub members: Vec<TeamMember>,
    pub organization: Option<Organization>,
    pub body: MarkdownDoc,
}

impl Data {
    pub fn v3_str_list(&self, key: &str) -> Vec<String> {
        self.v3
            .get(key)
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }

    pub fn link_url(&self, key: &str) -> Option<String> {
        self.v3.pointer(&format!("/link_urls/{key}/url")).and_then(|v| v.as_str()).map(str::to_string)
    }

    pub fn project_type(&self) -> &str {
        &self.project.project_type
    }

    pub fn modrinth_url(&self) -> String {
        format!(
            "https://modrinth.com/{}/{}",
            self.project.project_type,
            self.project.slug.as_deref().unwrap_or(&self.project.id)
        )
    }

    fn target(&self) -> InstallTarget {
        InstallTarget {
            project_id: self.project.id.clone(),
            project_type: self.project.project_type.clone(),
            title: self.project.title.clone(),
            icon_url: self.project.icon_url.clone(),
        }
    }
}

pub struct ProjectPage {
    store: Entity<Store>,
    route: Route,
    id: SharedString,
    tab: ProjectTab,
    instance: Option<String>,
    data: Option<Rc<Data>>,
    error: bool,
    installed_ids: Vec<String>,
    /// `(project id, file path, version id)` for content in the target instance.
    installed_items: Vec<(String, String, Option<String>)>,
    pub(crate) version_view: Option<version::VersionView>,
    // Versions tab.
    pub(crate) version_search: Entity<TextInput>,
    pub(crate) version_sort: usize,
    pub(crate) version_sort_desc: bool,
    pub(crate) channel_filter: Vec<String>,
    pub(crate) game_version_filter: Vec<String>,
    pub(crate) platform_filter: Vec<String>,
    pub(crate) version_page: u32,
    pub(crate) refreshing: bool,
}

impl ProjectPage {
    pub fn new(route: Route, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        data::request_tags(cx);
        let (id, tab, instance) = match &route {
            Route::Project { id, tab, instance } => (id.clone(), tab.clone(), instance.clone()),
            _ => (SharedString::default(), ProjectTab::Description, None),
        };
        let version_search = cx.new(|cx| TextInput::new(fl!("labrys-project-search-versions"), cx));
        cx.subscribe(&version_search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                this.version_page = 1;
                cx.notify();
            }
        })
        .detach();
        let mut page = Self {
            store,
            route,
            id,
            tab,
            instance,
            data: None,
            error: false,
            installed_ids: Vec::new(),
            installed_items: Vec::new(),
            version_view: None,
            version_search,
            version_sort: 0,
            version_sort_desc: true,
            channel_filter: Vec::new(),
            game_version_filter: Vec::new(),
            platform_filter: Vec::new(),
            version_page: 1,
            refreshing: false,
        };
        page.load(CacheBehaviour::MustRevalidate, cx);
        page.load_installed(cx);
        page
    }

    /// Whether this page can show `route` itself (e.g. a tab change), instead of being rebuilt.
    pub fn accepts(&mut self, route: &Route, cx: &mut Context<Self>) -> bool {
        let Route::Project { id, tab, instance } = route else { return false };
        if *id != self.id || *instance != self.instance {
            return false;
        }
        self.tab = tab.clone();
        self.route = route.clone();
        cx.notify();
        true
    }

    fn load(&mut self, behaviour: CacheBehaviour, cx: &mut Context<Self>) {
        let id = self.id.to_string();
        let task = crate::backend::run(async move {
            let (project, v3) = futures::join!(
                theseus::cache::get_project(&id, Some(behaviour)),
                theseus::cache::get_project_v3(&id, Some(behaviour)),
            );
            let project = project?.ok_or_else(|| anyhow::anyhow!("project not found"))?;
            let v3 = v3.ok().flatten().map(|p| p.extra).unwrap_or_default();
            let (versions, members, organization) = futures::join!(
                theseus::cache::get_project_versions(&project.id, Some(behaviour)),
                theseus::cache::get_team(&project.team, None),
                async {
                    match &project.organization {
                        Some(org) => theseus::cache::get_organization(org, None).await.ok().flatten(),
                        None => None,
                    }
                },
            );
            let mut versions = versions?.unwrap_or_default();
            versions.sort_by_key(|v| std::cmp::Reverse(v.date_published));
            let mut members = members.ok().flatten().unwrap_or_default();
            members.sort_by_key(|m| (!m.is_owner, m.ordering));
            Ok((project, v3, versions, members, organization))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.refreshing = false;
                match result {
                    Ok((project, v3, versions, members, organization)) => {
                        let body = MarkdownDoc::parse(&project.body);
                        let data = Data { project, v3, versions, members, organization, body };
                        let count = data.versions.len();
                        this.data = Some(Rc::new(data));
                        this.version_search.update(cx, |input, cx| {
                            input.set_placeholder(fl!("project-versions-search-placeholder", count = count));
                            cx.notify();
                        });
                    }
                    Err(error) => {
                        tracing::error!("failed to load project: {error:#}");
                        if this.data.is_none() {
                            this.error = true;
                        }
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    pub(crate) fn refresh_versions(&mut self, cx: &mut Context<Self>) {
        self.refreshing = true;
        self.load(CacheBehaviour::Bypass, cx);
        cx.notify();
    }

    fn load_installed(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.instance.clone() else { return };
        let task = crate::backend::run(async move {
            let ids = theseus::instance::get_installed_project_ids(&id).await?;
            let items = theseus::instance::get_content_items(&id, None).await.unwrap_or_default();
            Ok((ids, items))
        });
        cx.spawn(async move |this, cx| {
            if let Ok((ids, items)) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.installed_ids = ids;
                    this.installed_items = items
                        .into_iter()
                        .filter_map(|item| {
                            let project = item.project?;
                            Some((project.id, item.file_path, item.version.map(|v| v.id)))
                        })
                        .collect();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The installed version of this project in the target instance (`installedVersion`).
    pub(crate) fn installed_version_id(&self) -> Option<String> {
        let data = self.data.as_ref()?;
        self.installed_items.iter().find(|(p, ..)| *p == data.project.id).and_then(|(_, _, v)| v.clone())
    }

    /// The version page's button: install, or switch the installed file to `version_id`.
    pub(crate) fn install_or_switch(&mut self, version_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = self.data.clone() else { return };
        let installed = self.instance.clone().zip(
            self.installed_items.iter().find(|(p, ..)| *p == data.project.id).map(|(_, path, _)| path.clone()),
        );
        match installed {
            Some((instance, path)) if data.project_type() != "modpack" => self.switch_version(instance, path, version_id, cx),
            _ => self.install(Some(version_id), window, cx),
        }
    }

    fn switch_version(&mut self, instance: String, path: String, version_id: String, cx: &mut Context<Self>) {
        let Some(data) = self.data.clone() else { return };
        let project = data.project.id.clone();
        install::set_installing(&project, Some(&instance), true, cx);
        let id = instance.clone();
        let task = crate::backend::run(async move {
            theseus::instance::switch_project_version_with_dependencies(&id, &path, &version_id).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                install::set_installing(&project, Some(&instance), false, cx);
                if let Err(error) = result {
                    crate::pages::instance::show_error(&fl!("labrys-project-couldnt-switch-the-version"), &error, cx);
                }
                this.load_installed(cx);
            })
        })
        .detach();
    }

    /// The header's "Switch version": `ContentUpdaterModal` in switch mode.
    fn open_switch_version(&mut self, cx: &mut Context<Self>) {
        let (Some(data), Some(instance)) = (self.data.clone(), self.instance.clone()) else { return };
        let Some(meta) = self.store.read(cx).instance(&instance).cloned() else { return };
        let current = self.installed_version_id();
        let opts = updater::UpdaterOptions {
            project_id: data.project.id.clone(),
            project_type: data.project_type().to_string(),
            project_name: data.project.title.clone(),
            icon_url: data.project.icon_url.clone(),
            game_version: meta.applied_content_set.game_version.clone(),
            loader: meta.applied_content_set.loader.as_str().to_string(),
            current_version: current.clone(),
            initial_version: current,
            mode: updater::UpdaterMode::Version { switch: true },
            warning: None,
        };
        let weak = cx.weak_entity();
        updater::open(
            opts,
            move |version, window, cx| {
                let _ = weak.update(cx, |this, cx| this.install_or_switch(version.id, window, cx));
            },
            cx,
        );
    }

    /// Whether the project is installed in the target instance.
    pub(crate) fn installed(&self, cx: &App) -> bool {
        let Some(data) = &self.data else { return false };
        let Some(instance) = &self.instance else { return false };
        data.project_type() != "modpack"
            && (self.installed_ids.contains(&data.project.id)
                || install::is_installed(&data.project.id, Some(instance), cx))
    }

    pub(crate) fn installing(&self, cx: &App) -> bool {
        let Some(data) = &self.data else { return false };
        let instance = if data.project_type() == "modpack" { None } else { self.instance.as_deref() };
        install::is_installing(&data.project.id, instance, cx)
    }

    pub(crate) fn install(&self, version_id: Option<String>, window: &mut Window, cx: &mut App) {
        let Some(data) = &self.data else { return };
        install::install(data.target(), self.instance.clone(), version_id, true, window, cx);
    }

    pub fn breadcrumbs(&self, cx: &App) -> Vec<Crumb> {
        let Some(data) = &self.data else {
            return vec![Crumb::new(fl!("update-all-modal-project"))];
        };
        let project_type = data.project_type().to_string();
        let discover = match project_type.as_str() {
            "minecraft_java_server" | "server" => fl!("app-browse-discover-servers"),
            other => fl!("app-browse-discover-project-type", projectType = crate::i18n::project_type_sentence(other, 2)),
        };
        let browse_type = if project_type == "minecraft_java_server" { "server".into() } else { project_type };
        let mut crumbs = Vec::new();
        if let Some(meta) = self.instance.as_ref().and_then(|id| self.store.read(cx).instance(id)) {
            crumbs.push(
                Crumb::new(meta.instance.name.clone())
                    .avatar(AvatarSource::from_icon(meta.instance.icon_path.as_deref()))
                    .to(Route::Instance { id: meta.instance.id.clone(), tab: Default::default() }),
            );
        }
        crumbs.push(
            Crumb::new(discover)
                .icon("compass")
                .to(Route::Browse { project_type: browse_type.into(), instance: self.instance.clone() }),
        );
        let mut project_crumb =
            Crumb::new(data.project.title.clone()).avatar(AvatarSource::from_icon(data.project.icon_url.as_deref()));
        if let ProjectTab::Version(version) = &self.tab {
            project_crumb = project_crumb.to(Route::Project {
                id: self.id.clone(),
                tab: ProjectTab::Description,
                instance: self.instance.clone(),
            });
            crumbs.push(project_crumb);
            crumbs.push(Crumb::new(version::crumb_label(data, version, self.version_view.as_ref())).icon("version"));
        } else {
            crumbs.push(project_crumb);
        }
        crumbs
    }

    /// Content that replaces the right sidebar's default sections, if any.
    pub fn sidebar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let data = self.data.clone()?;
        Some(sidebar::render(&data, cx))
    }

    pub(crate) fn set_tab(&mut self, tab: ProjectTab, cx: &mut Context<Self>) {
        let route = Route::Project { id: self.id.clone(), tab, instance: self.instance.clone() };
        crate::shell::replace_route(route.clone(), cx);
        self.accepts(&route, cx);
    }

    /// `InstanceIndicator`: the instance being installed to, with a way back.
    fn instance_indicator(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = cx.theme().clone();
        let meta = self.instance.as_ref().and_then(|id| self.store.read(cx).instance(id))?.clone();
        let id = meta.instance.id.clone();
        let loader = meta.applied_content_set.loader.as_str();
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .pb(px(16.))
                .border_b_1()
                .border_color(t.divider)
                .child(
                    Avatar::new(AvatarSource::from_icon(meta.instance.icon_path.as_deref()), px(48.))
                        .tint_by(meta.instance.id.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .flex_1()
                        .child(
                            div()
                                .font_weight(FontWeight::EXTRA_BOLD)
                                .text_color(t.contrast)
                                .child(meta.instance.name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.secondary)
                                .when_some(crate::ui::loader_icon(loader), |el, icon| {
                                    el.child(icon_sized(&icon, px(20.), t.secondary))
                                })
                                .child(format!("{} {}", loader_label(loader), meta.applied_content_set.game_version)),
                        ),
                )
                .child(
                    Button::new("back-to-instance")
                        .label(fl!("app-project-install-context-back-to-instance"))
                        .icon("left-arrow")
                        .kind(ButtonKind::Quiet(None))
                        .on_click(move |_, _, cx| {
                            crate::shell::navigate(Route::Instance { id: id.clone(), tab: Default::default() }, cx)
                        }),
                )
                .into_any_element(),
        )
    }

    fn more_menu(data: &Data) -> Vec<MenuItem> {
        let url = data.modrinth_url();
        let report = format!("https://modrinth.com/report?item=project&itemID={}", data.project.id);
        vec![
            MenuItem::new(fl!("button-follow"), |_, _| {}).icon("heart").disabled(true),
            MenuItem::new(fl!("sharing-invite-players-modal-save-button"), |_, _| {}).icon("bookmark").disabled(true),
            MenuItem::new(fl!("button-open-in-modrinth"), move |_, _| {
                let _ = open::that_detached(&url);
            })
            .icon("external"),
            MenuItem::Divider,
            MenuItem::new(fl!("button-report"), move |_, _| {
                let _ = open::that_detached(&report);
            })
            .icon("report")
            .tone(|t| t.red),
        ]
    }

    fn header(&self, data: &Rc<Data>, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let project = &data.project;
        let installed = self.installed(cx);
        let installing = self.installing(cx);
        let (label, icon) = if installed {
            (fl!("instances-content-install-installed-badge"), "check")
        } else if installing {
            (fl!("app-instance-card-installing"), "")
        } else {
            (fl!("app-modal-install-to-play-install-button"), "download")
        };
        let weak = cx.weak_entity();
        let mut install = Button::new("project-install")
            .label(label)
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Xl)
            .disabled(installed || installing)
            .on_click(move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| this.install(None, window, cx));
            });
        if installed {
            install = install.tooltip(fl!("app-project-install-button-already-installed"));
        }
        install = if installing {
            install.custom(spinner("install-spin", px(24.), t.accent_contrast))
        } else {
            install.icon(icon)
        };
        // `showSwitchVersion`: an installed project offers "Switch version" instead, except on the
        // versions pages, which have their own buttons.
        let show_switch = self.instance.is_some() && installed;
        let on_versions = matches!(self.tab, ProjectTab::Versions | ProjectTab::Version(_));
        let weak = cx.weak_entity();
        let action: Option<AnyElement> = if show_switch {
            (!on_versions).then(|| {
                Button::new("project-switch-version")
                    .label(fl!("app-project-install-button-switch-version"))
                    .icon("arrow-left-right")
                    .size(ButtonSize::Xl)
                    .on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| this.open_switch_version(cx));
                    })
                    .into_any_element()
            })
        } else {
            Some(install.into_any_element())
        };
        let menu_data = data.clone();
        let more = Button::icon_button("project-more", "more-vertical", &fl!("app-project-more-options"))
            .kind(ButtonKind::Quiet(None))
            .size(ButtonSize::Xl)
            .circular(true)
            .on_click(move |event, _, cx| open_menu(event.position(), Anchor::TopRight, Self::more_menu(&menu_data), cx));

        let bullet = || div().size(px(4.)).rounded_full().bg(t.secondary.opacity(0.3));
        let stat = |id: &str, icon: &str, text: String, tooltip: String| {
            div()
                .id(SharedString::from(id.to_string()))
                .flex()
                .items_center()
                .gap(px(8.))
                .whitespace_nowrap()
                .tooltip_text(tooltip)
                .child(icon_sized(icon, px(20.), t.secondary))
                .child(text)
        };
        let browse_type =
            if project.project_type == "minecraft_java_server" { "server".to_string() } else { project.project_type.clone() };
        let categories: Vec<String> =
            project.categories.iter().filter(|c| !crate::ui::is_loader(c)).cloned().collect();
        let meta = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(12.))
            .gap_y(px(8.))
            .text_color(t.secondary)
            .font_weight(FontWeight::MEDIUM)
            .child(stat(
                "header-downloads",
                "download",
                format!(
                    "{} {}",
                    compact_number_short(project.downloads as u64),
                    fl!("project-stats-downloads-label", count = project.downloads)
                ),
                crate::i18n::format_number(project.downloads as f64),
            ))
            .child(bullet())
            .child(stat(
                "header-followers",
                "heart",
                format!(
                    "{} {}",
                    compact_number_short(project.followers as u64),
                    fl!("project-stats-followers-label", count = project.followers)
                ),
                crate::i18n::format_number(project.followers as f64),
            ))
            .when(!categories.is_empty(), |el| {
                el.child(bullet()).child(
                    div()
                        .flex()
                        .gap(px(4.))
                        .children(categories.iter().map(|c| {
                            let category = c.clone();
                            let project_type = browse_type.clone();
                            let instance = self.instance.clone();
                            TagItem::new(crate::ui::format_category(c)).on_click(format!("category-{c}"), move |_, _, cx| {
                                // `@category`: Browse filtered by this category.
                                cx.set_global(super::browse::PendingCategory(Some(category.clone())));
                                crate::shell::navigate(
                                    Route::Browse { project_type: project_type.clone().into(), instance: instance.clone() },
                                    cx,
                                );
                            })
                        })),
                )
            });

        let context_data = data.clone();
        let weak = cx.weak_entity();
        div()
            .id("project-header")
            .flex()
            .items_start()
            .gap(px(16.))
            .pb(px(16.))
            .border_b_1()
            .border_color(t.divider)
            .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                let url = context_data.modrinth_url();
                let copy = url.clone();
                let weak = weak.clone();
                open_menu(
                    event.position,
                    Anchor::TopLeft,
                    vec![
                        MenuItem::new(fl!("app-modal-install-to-play-install-button"), move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.install(None, window, cx));
                        })
                        .icon("download"),
                        MenuItem::new(fl!("button-open-in-modrinth"), move |_, _| {
                            let _ = open::that_detached(&url);
                        })
                        .icon("globe"),
                        MenuItem::new(fl!("button-copy-link"), move |_, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone()));
                        })
                        .icon("link"),
                    ],
                    cx,
                );
            })
            .child(
                Avatar::new(AvatarSource::from_icon(project.icon_url.as_deref()), px(96.))
                    .radius(px(16.))
                    .tint_by(project.id.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_2xl_tw()
                            .line_height(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .child(project.title.clone()),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .max_w(px(704.))
                            .line_height(px(18.))
                            .text_color(t.base)
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(project.description.clone()),
                    )
                    .child(meta.mt(px(8.))),
            )
            .child(div().flex().flex_none().items_center().gap(px(8.)).children(action).child(more))
            .into_any_element()
    }

    fn tabs(&self, data: &Data, cx: &mut Context<Self>) -> AnyElement {
        let mut tabs = vec![(ProjectTab::Description, fl!("app-project-tab-description"))];
        if data.project_type() != "minecraft_java_server" {
            tabs.push((ProjectTab::Versions, fl!("app-project-tab-versions")));
        }
        if !data.project.gallery.is_empty() {
            tabs.push((ProjectTab::Gallery, fl!("app-project-tab-gallery")));
        }
        let on_version = matches!(self.tab, ProjectTab::Version(_));
        let current = if on_version { ProjectTab::Versions } else { self.tab.clone() };
        let selected = tabs.iter().position(|(t, _)| *t == current).unwrap_or(0);
        let mut bar = crate::ui::Tabs::new("project-tabs", selected).style(TabsStyle::Nav).subpage(on_version);
        for (_, label) in &tabs {
            bar = bar.tab(label.clone(), None);
        }
        let weak = cx.weak_entity();
        let ids: Vec<ProjectTab> = tabs.iter().map(|(t, _)| t.clone()).collect();
        div()
            .flex()
            .child(bar.on_select(move |i, _, _, cx| {
                let tab = ids[i].clone();
                let _ = weak.update(cx, |this, cx| this.set_tab(tab, cx));
            }))
            .into_any_element()
    }

    fn description(&self, data: &Data, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        // The main column is the window minus the nav rail, the sidebar, page and card padding.
        let width = window.viewport_size().width - px(65.) - crate::shell::sidebar_width() - crate::ui::PAGE_GUTTER - px(48.) - px(34.);
        div()
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(t.surface_4)
            .bg(t.surface_3)
            .shadow(super::home::card_shadow())
            .child(MarkdownView::new("project-body", &data.body, width.max(px(200.))))
            .into_any_element()
    }
}

impl Render for ProjectPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let root = div().id("project-page").size_full().overflow_y_scroll();
        let Some(data) = self.data.clone() else {
            let body: AnyElement = if self.error {
                div().text_color(t.base).child(fl!("app-project-load-error")).into_any_element()
            } else {
                div().py(px(48.)).flex().justify_center().child(spinner("project-loading", px(32.), t.secondary)).into_any_element()
            };
            return crate::ui::with_scrollbar(root.child(div().p(px(24.)).child(body)), "project-scrollbar", None, crate::ui::ScrollbarStyle::Page, window, cx);
        };
        let indicator = self.instance_indicator(cx);
        let header = self.header(&data, cx);
        let tabs = self.tabs(&data, cx);
        let content = match self.tab.clone() {
            ProjectTab::Version(id) => version::render(self, &data, &id, window, cx),
            ProjectTab::Description => self.description(&data, window, cx),
            ProjectTab::Versions => versions::render(self, &data, window, cx),
            ProjectTab::Gallery => gallery::render(&data, window, cx),
        };
        let root = root.child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .p(px(24.))
                .children(indicator)
                .child(header)
                .child(tabs)
                .child(content),
        );
        crate::ui::with_scrollbar(root, "project-scrollbar", None, crate::ui::ScrollbarStyle::Page, window, cx)
    }
}
