//! One version's page (`pages/project/Version.vue` → `components/version/VersionPage.vue`).

use std::rc::Rc;

use gpui::{
    AnyElement, AppContext as _, Anchor, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use theseus::data::{DependencyType, FileType, Project, Version};

use super::{Data, ProjectPage};
use crate::pages::browse::data;
use crate::router::{ProjectTab, Route};
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, InputEvent, InputFrame, MarkdownDoc, MarkdownView,
    MenuItem, TagItem, TextInput, TooltipExt as _, compact_number, format_versions_for_display, icon_sized, open_menu,
    thousands, time_ago,
};

pub struct VersionView {
    pub id: String,
    /// The full version (with its changelog), once fetched.
    full: Option<Version>,
    changelog: Option<MarkdownDoc>,
    projects: Vec<Project>,
    versions: Vec<Version>,
    enrichment_loading: bool,
    content_search: Entity<TextInput>,
}

impl VersionView {
    pub fn new(id: String, listed: Option<&Version>, cx: &mut Context<ProjectPage>) -> Self {
        let content_search = cx.new(|cx| TextInput::new(fl!("version-section-content-search-placeholder"), cx));
        cx.subscribe(&content_search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let fetch = id.clone();
        let task = crate::backend::run(async move {
            let version = theseus::cache::get_version(&fetch, None).await?;
            // `refreshEnrichment`: dependency versions, then every project they point at.
            let mut projects = Vec::new();
            let mut versions = Vec::new();
            if let Some(version) = &version {
                let version_ids: Vec<&str> = version.dependencies.iter().filter_map(|d| d.version_id.as_deref()).collect();
                if !version_ids.is_empty() {
                    versions = theseus::cache::get_version_many(&version_ids, None).await.unwrap_or_default();
                }
                let mut project_ids: Vec<String> =
                    version.dependencies.iter().filter_map(|d| d.project_id.clone()).collect();
                project_ids.extend(versions.iter().map(|v| v.project_id.clone()));
                project_ids.sort();
                project_ids.dedup();
                if !project_ids.is_empty() {
                    let ids: Vec<&str> = project_ids.iter().map(String::as_str).collect();
                    projects = theseus::cache::get_project_many(&ids, None).await.unwrap_or_default();
                }
            }
            Ok((version, projects, versions))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |page, cx| {
                if let Some(view) = page.version_view.as_mut() {
                    view.enrichment_loading = false;
                    if let Ok((version, projects, versions)) = result {
                        view.changelog = version
                            .as_ref()
                            .and_then(|v| v.changelog.as_deref())
                            .filter(|c| !c.trim().is_empty())
                            .map(MarkdownDoc::parse);
                        if version.is_some() {
                            view.full = version;
                        }
                        view.projects = projects;
                        view.versions = versions;
                    }
                }
                cx.notify();
            })
        })
        .detach();
        let changelog = listed.and_then(|v| v.changelog.as_deref()).filter(|c| !c.trim().is_empty()).map(MarkdownDoc::parse);
        Self {
            id,
            full: None,
            changelog,
            projects: Vec::new(),
            versions: Vec::new(),
            enrichment_loading: true,
            content_search,
        }
    }
}

fn section_title(text: &str, t: &Theme) -> impl IntoElement {
    div().mb(px(8.)).text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(text.to_string())
}

fn card(t: &Theme) -> gpui::Div {
    div()
        .rounded(px(16.))
        .border_1()
        .border_color(t.surface_4)
        .bg(t.surface_3)
        .shadow(crate::pages::home::card_shadow())
}

/// `VersionChannelTag`.
fn channel_tag(channel: &str, t: &Theme) -> impl IntoElement {
    let (label, fg, bg) = match channel {
        "beta" => (fl!("hosting-settings-update-channel-beta"), t.orange, t.orange_bg),
        "alpha" => (fl!("hosting-settings-update-channel-alpha"), t.red, t.red_bg),
        _ => (fl!("hosting-settings-update-channel-release"), t.green, t.green_bg),
    };
    div()
        .flex_none()
        .px(px(8.))
        .py(px(6.))
        .rounded_full()
        .bg(bg)
        .text_size(px(14.))
        .line_height(px(14.))
        .text_color(fg)
        .child(label)
}

fn file_type_label(file_type: Option<FileType>) -> String {
    match file_type {
        Some(FileType::RequiredResourcePack) => fl!("version-file-type-required-resource-pack"),
        Some(FileType::OptionalResourcePack) => fl!("version-file-type-optional-resource-pack"),
        Some(FileType::SourcesJar) => fl!("version-file-type-sources-jar"),
        Some(FileType::DevJar) => fl!("version-file-type-dev-jar"),
        Some(FileType::JavadocJar) => fl!("version-file-type-javadoc-jar"),
        Some(FileType::Signature) => fl!("labrys-project-version-signature").to_string(),
        Some(FileType::Unknown) | None => fl!("content-diff-modal-unknown-project"),
    }
}

/// `VersionDependencyItem`: 48px icon, title, and the version it needs.
fn dependency_item(
    id: SharedString,
    view: &VersionView,
    dependency: &theseus::data::Dependency,
    instance: Option<String>,
    t: &Theme,
) -> AnyElement {
    let version = dependency.version_id.as_ref().and_then(|vid| view.versions.iter().find(|v| &v.id == vid));
    let project_id = dependency.project_id.clone().or_else(|| version.map(|v| v.project_id.clone()));
    let project = project_id.as_ref().and_then(|pid| view.projects.iter().find(|p| &p.id == pid));
    let title = project.map(|p| p.title.clone()).or_else(|| dependency.file_name.clone()).unwrap_or_default();
    let incompatible = matches!(dependency.dependency_type, DependencyType::Incompatible);
    let subtitle: AnyElement = if dependency.version_id.is_none() {
        div().child(if incompatible { fl!("version-section-dependencies-any-version") } else { fl!("version-section-dependencies-any-compatible-version") }).into_any_element()
    } else if let Some(version) = version {
        div().child(version.version_number.clone()).into_any_element()
    } else {
        let tip = if matches!(dependency.dependency_type, DependencyType::Required) {
            fl!("version-section-dependencies-unavailable-version-description-required")
        } else {
            fl!("version-section-dependencies-unavailable-version-description")
        };
        div()
            .id(SharedString::from(format!("{id}-unavailable")))
            .flex()
            .items_center()
            .gap(px(4.))
            .tooltip_text(tip)
            .child(fl!("version-section-dependencies-unavailable-version"))
            .child(icon_sized("info", px(16.), t.secondary))
            .into_any_element()
    };
    // `createDependencyLink`: the version page when a version is known, else the project.
    let route = project.map(|p| Route::Project {
        id: p.id.clone().into(),
        tab: match version {
            Some(v) => ProjectTab::Version(v.id.clone().into()),
            None => ProjectTab::Description,
        },
        instance: instance.clone(),
    });
    let linked = route.is_some();
    card(t)
        .p(px(16.))
        .child(
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(12.))
                .when(linked, |el| el.cursor_pointer())
                .when_some(route, |el, route| {
                    el.on_click(move |_, _, cx| crate::shell::navigate(route.clone(), cx))
                })
                .child(
                    Avatar::new(AvatarSource::from_icon(project.and_then(|p| p.icon_url.as_deref())), px(48.))
                        .tint_by(project_id.unwrap_or_default()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.contrast)
                                .when(linked, |el| el.hover(|s| s.underline()))
                                .child(title),
                        )
                        .child(div().text_color(t.secondary).child(subtitle)),
                ),
        )
        .into_any_element()
}

fn dependency_section(
    title: &str,
    key: &str,
    view: &VersionView,
    version: &Version,
    kind: DependencyType,
    instance: &Option<String>,
    t: &Theme,
) -> Option<AnyElement> {
    let items: Vec<AnyElement> = version
        .dependencies
        .iter()
        .enumerate()
        .filter(|(_, d)| std::mem::discriminant(&d.dependency_type) == std::mem::discriminant(&kind))
        .map(|(i, d)| dependency_item(SharedString::from(format!("{key}-{i}")), view, d, instance.clone(), t))
        .collect();
    if items.is_empty() {
        return None;
    }
    // Two columns: pair the items into rows.
    let mut rows = div().flex().flex_col().gap(px(16.));
    let mut items = items.into_iter();
    while let Some(first) = items.next() {
        let second = items.next();
        rows = rows.child(
            div()
                .flex()
                .gap(px(16.))
                .child(div().flex_1().min_w_0().child(first))
                .child(div().flex_1().min_w_0().children(second)),
        );
    }
    Some(div().child(section_title(title, t)).child(rows).into_any_element())
}

/// A `Table.vue`-style table: a header row and bordered rows on a rounded surface.
fn table(header: Vec<(String, Option<f32>)>, header_actions: Option<AnyElement>, rows: Vec<Vec<AnyElement>>, widths: &[Option<f32>], t: &Theme) -> AnyElement {
    let cell = |w: Option<f32>| match w {
        Some(w) => div().flex_none().w(px(w)).px(px(16.)).min_w_0(),
        None => div().flex_1().px(px(16.)).min_w_0(),
    };
    let mut head = div()
        .flex()
        .items_center()
        .min_h(px(48.))
        .rounded_t(px(15.))
        .bg(t.surface_3)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.secondary);
    for (label, w) in header {
        head = head.child(cell(w).child(label));
    }
    head = head.children(header_actions.map(|a| div().pr(px(12.)).py(px(6.)).child(a)));
    let mut out = div()
        .flex()
        .flex_col()
        .rounded(px(16.))
        .border_1()
        .border_color(t.surface_4)
        .overflow_hidden()
        .child(head);
    let last = rows.len().saturating_sub(1);
    for (ri, row) in rows.into_iter().enumerate() {
        let mut r = div().flex().items_center().min_h(px(56.)).bg(t.surface_2).border_t_1().border_color(t.surface_4).text_color(t.base);
        if ri == last {
            r = r.rounded_b(px(15.));
        }
        for (i, c) in row.into_iter().enumerate() {
            r = r.child(cell(widths.get(i).copied().flatten()).child(c));
        }
        out = out.child(r);
    }
    out.into_any_element()
}

impl ProjectPage {
    /// Makes sure the version page state is for `id`.
    pub(super) fn ensure_version_view(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.version_view.as_ref().is_some_and(|v| v.id == id) {
            return;
        }
        let listed = self.data.as_ref().and_then(|d| d.versions.iter().find(|v| v.id == id).cloned());
        self.version_view = Some(VersionView::new(id.to_string(), listed.as_ref(), cx));
    }
}

pub fn render(page: &mut ProjectPage, data: &Rc<Data>, id: &str, window: &mut Window, cx: &mut Context<ProjectPage>) -> AnyElement {
    page.ensure_version_view(id, cx);
    let t = cx.theme().clone();
    let back_page = cx.weak_entity();
    let back = div()
        .id("version-back")
        .mb(px(16.))
        .flex()
        .items_center()
        .gap(px(8.))
        .py(px(2.))
        .text_color(t.link)
        .cursor_pointer()
        .hover(|s| s.underline())
        .on_click(move |_, _, cx| {
            let _ = back_page.update(cx, |this, cx| this.set_tab(ProjectTab::Versions, cx));
        })
        .child(icon_sized("chevron-left", px(20.), t.link))
        .child(fl!("app-project-version-all-versions"));

    let Some(view) = page.version_view.as_ref() else { return div().into_any_element() };
    let version = view.full.clone().or_else(|| data.versions.iter().find(|v| v.id == id).cloned());
    let Some(version) = version else {
        let body = if view.enrichment_loading {
            crate::ui::spinner("version-loading", px(32.), t.secondary).into_any_element()
        } else {
            div().text_color(t.base).child(fl!("labrys-project-version-version-not-found")).into_any_element()
        };
        return div().flex().flex_col().child(back).child(div().py(px(48.)).flex().justify_center().child(body)).into_any_element();
    };

    // Header actions (`#headerActions`).
    let installed = page.installed(cx);
    let installing = page.installing(cx);
    let installed_version = page.installed_version_id();
    let current = installed && installed_version.as_deref() == Some(version.id.as_str());
    let (label, icon) = if installing {
        (fl!("app-project-version-installing"), "download")
    } else if current {
        (fl!("instances-content-install-installed-badge"), "check")
    } else if installed {
        (fl!("button-switch-to-version"), "arrow-left-right")
    } else {
        (fl!("files-zip-url-modal-install-button"), "download")
    };
    let primary = version.files.iter().find(|f| f.primary).or_else(|| version.files.first()).cloned();
    let weak = cx.weak_entity();
    let vid = version.id.clone();
    let mut install = Button::new("version-install")
        .label(label)
        .icon(icon)
        .kind(ButtonKind::Colored(ButtonColor::Brand))
        .disabled(installing || current)
        .on_click(move |_, window, cx| {
            let vid = vid.clone();
            let _ = weak.update(cx, |this, cx| this.install_or_switch(vid, window, cx));
        });
    if let Some(file) = &primary {
        install = install.tooltip(format!("{} ({})", file.filename, crate::pages::instance::format_bytes(file.size as u64)));
    }
    let browser_url = format!("{}/version/{}", data.modrinth_url(), version.id);
    let report_url = format!("https://modrinth.com/report?item=version&itemID={}", version.id);
    let more = Button::icon_button("version-more", "more-vertical", &fl!("app-behavior-settings-hidden-instances-more-options"))
        .kind(ButtonKind::Outlined(None))
        .circular(true)
        .tooltip(fl!("app-behavior-settings-hidden-instances-more-options"))
        .on_click(move |event, _, cx| {
            let (browser, report) = (browser_url.clone(), report_url.clone());
            open_menu(
                event.position(),
                Anchor::TopRight,
                vec![
                    MenuItem::new(fl!("button-open-in-browser"), move |_, _| {
                        let _ = open::that_detached(&browser);
                    })
                    .icon("external"),
                    MenuItem::new(fl!("button-report"), move |_, _| {
                        let _ = open::that_detached(&report);
                    })
                    .icon("report")
                    .tone(|t| t.red),
                ],
                cx,
            )
        });

    let dot = || div().size(px(6.)).rounded_full().bg(t.surface_5);
    let compact = compact_number(version.downloads as u64);
    let full_count = thousands(version.downloads as u64);
    let header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(24.))
                                .line_height(px(30.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.contrast)
                                .child(version.version_number.clone()),
                        )
                        .child(channel_tag(&version.version_type, &t)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_color(t.base)
                        .child(version.name.clone())
                        .child(dot())
                        .child(
                            div()
                                .id("version-date")
                                .tooltip_text(
                                    crate::i18n::format_date(version.date_published, crate::i18n::DateStyle::LongWithTime),
                                )
                                .child(time_ago(version.date_published)),
                        )
                        .child(dot())
                        .child(
                            div()
                                .id("version-downloads")
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .when(compact != full_count, |el| el.tooltip_text(fl!("labrys-project-version-downloads-tooltip", count = full_count.clone())))
                                .child(icon_sized("download", px(20.), t.base))
                                .child(compact),
                        ),
                ),
        )
        .child(div().flex().flex_wrap().items_center().gap(px(8.)).child(install).child(more));

    // Compatibility.
    let tags = data::tags(cx);
    let game_versions = match &tags {
        Some(tags) => format_versions_for_display(&version.game_versions, &tags.version_tags()),
        None => version.game_versions.clone(),
    };
    let is_modpack = version.loaders.iter().any(|l| l == "mrpack");
    let platforms: Vec<String> = if is_modpack {
        data.v3_str_list("mrpack_loaders")
    } else {
        version.loaders.clone()
    };
    let no_loader = is_modpack && (platforms.is_empty() || platforms == ["minecraft"]);
    let compat_card = |title: String, tags: Vec<AnyElement>| {
        card(&t)
            .flex_1()
            .min_w_0()
            .p(px(16.))
            .text_color(t.base)
            .child(title)
            .child(div().mt(px(8.)).flex().flex_wrap().gap(px(4.)).children(tags))
    };
    let platform_tags: Vec<AnyElement> = if no_loader {
        vec![TagItem::new(fl!("version-section-no-modpack-mod-loader")).into_any_element()]
    } else {
        platforms.iter().map(|p| TagItem::tag(p, false, cx).into_any_element()).collect()
    };
    let compatibility = div()
        .child(section_title(&fl!("version-section-compatibility"), &t))
        .child(
            div()
                .flex()
                .gap(px(16.))
                .child(compat_card(
                    fl!("project-about-compatibility-game-minecraftJava").into(),
                    game_versions.into_iter().map(|g| TagItem::new(g).into_any_element()).collect(),
                ))
                .child(compat_card(
                    if platforms.len() == 1 { fl!("changelog-product-web").into() } else { fl!("project-about-compatibility-platforms").into() },
                    platform_tags,
                )),
        );

    let instance = page.instance.clone();
    let required = dependency_section(&fl!("version-section-required-content"), "dep-required", view, &version, DependencyType::Required, &instance, &t);
    let optional = dependency_section(&fl!("version-section-optional-dependencies"), "dep-optional", view, &version, DependencyType::Optional, &instance, &t);
    let incompatible =
        dependency_section(&fl!("version-section-known-incompatibilities"), "dep-incompatible", view, &version, DependencyType::Incompatible, &instance, &t);

    // The main column is the window minus the nav rail, the sidebar, page and card padding.
    let width = window.viewport_size().width - px(65.) - crate::shell::sidebar_width() - crate::ui::PAGE_GUTTER - px(48.) - px(34.);
    let changes = div().child(section_title(&fl!("version-section-changes"), &t)).child(card(&t).p(px(16.)).child(match &view.changelog {
        Some(doc) => MarkdownView::new(format!("version-changelog-{}", version.id), doc, width.max(px(200.))).into_any_element(),
        None => div().text_color(t.secondary).child(fl!("version-section-no-changes")).into_any_element(),
    }));

    // Included content (embedded dependencies).
    let embedded: Vec<&theseus::data::Dependency> =
        version.dependencies.iter().filter(|d| matches!(d.dependency_type, DependencyType::Embedded)).collect();
    let content = (!embedded.is_empty()).then(|| {
        let query = view.content_search.read(cx).text().to_lowercase();
        let mut rows: Vec<(u8, String, Option<String>, Option<String>, Option<Route>, bool)> = embedded
            .iter()
            .map(|d| {
                let v = d.version_id.as_ref().and_then(|vid| view.versions.iter().find(|x| &x.id == vid));
                let pid = d.project_id.clone().or_else(|| v.map(|v| v.project_id.clone()));
                let p = pid.as_ref().and_then(|pid| view.projects.iter().find(|x| &x.id == pid));
                let name = p.map(|p| p.title.clone()).or_else(|| d.file_name.clone()).unwrap_or_default();
                let route = p.map(|p| Route::Project {
                    id: p.id.clone().into(),
                    tab: v.map(|v| ProjectTab::Version(v.id.clone().into())).unwrap_or_default(),
                    instance: instance.clone(),
                });
                (if p.is_some() { 0 } else { 2 }, name, p.and_then(|p| p.icon_url.clone()), v.map(|v| v.version_number.clone()), route, p.is_some())
            })
            .filter(|row| query.is_empty() || row.1.to_lowercase().contains(&query))
            .collect();
        let sort_name = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
        rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| sort_name(&a.1).cmp(&sort_name(&b.1))));
        let has_version = rows.iter().any(|r| r.3.is_some());
        let mut header = vec![(String::new(), Some(60.)), (fl!("version-content-name").to_string(), None)];
        let mut widths = vec![Some(60.), None];
        if has_version {
            header.push((fl!("version-content-version").into(), None));
            widths.push(None);
        }
        let table_rows: Vec<Vec<AnyElement>> = rows
            .into_iter()
            .enumerate()
            .map(|(i, (_, name, icon, number, route, has_project))| {
                let icon: AnyElement = if has_project || icon.is_some() {
                    Avatar::new(AvatarSource::from_icon(icon.as_deref()), px(32.)).into_any_element()
                } else {
                    div().size(px(32.)).flex().items_center().justify_center().child(icon_sized("file", px(20.), t.secondary)).into_any_element()
                };
                let link = route.clone();
                let mut cells = vec![
                    icon,
                    div()
                        .id(("version-content", i))
                        .when_some(link, |el, route| {
                            el.cursor_pointer().hover(|s| s.underline()).on_click(move |_, _, cx| crate::shell::navigate(route.clone(), cx))
                        })
                        .child(name)
                        .into_any_element(),
                ];
                if has_version {
                    cells.push(div().child(number.unwrap_or_else(|| "—".into())).into_any_element());
                }
                cells
            })
            .collect();
        let search = div().w(px(256.)).child(InputFrame::new(&view.content_search).icon("search")).into_any_element();
        div()
            .child(section_title(&if is_modpack { fl!("version-section-content") } else { fl!("version-section-included-content") }, &t))
            .child(table(header, Some(search), table_rows, &widths, &t))
            .into_any_element()
    });

    // Supplementary resources: every non-primary file.
    let primary_name = primary.as_ref().map(|f| f.filename.clone());
    let extra: Vec<theseus::data::VersionFile> = version
        .files
        .iter()
        .filter(|f| !f.primary && Some(&f.filename) != primary_name.as_ref())
        .cloned()
        .collect();
    let resources = (!extra.is_empty()).then(|| {
        let widths = [Some(320.), Some(224.), Some(80.), None];
        let rows = extra
            .into_iter()
            .enumerate()
            .map(|(i, file)| {
                let url = file.url.clone();
                vec![
                    div().truncate().child(file.filename.clone()).into_any_element(),
                    div().child(file_type_label(file.file_type)).into_any_element(),
                    div().child(crate::pages::instance::format_bytes(file.size as u64)).into_any_element(),
                    div()
                        .flex()
                        .justify_end()
                        .child(Button::new(("version-file-download", i)).label(fl!("app-project-version-download-in-browser")).icon("download").on_click(
                            move |_, _, _| {
                                let _ = open::that_detached(&url);
                            },
                        ))
                        .into_any_element(),
                ]
            })
            .collect();
        div()
            .child(section_title(&fl!("version-section-supplementary-resources"), &t))
            .child(table(
                vec![(fl!("version-supplementary-resources-file").into(), Some(320.)), (fl!("version-supplementary-resources-type").into(), Some(224.)), (fl!("version-supplementary-resources-size").into(), Some(80.)), (String::new(), None)],
                None,
                rows,
                &widths,
                &t,
            ))
            .into_any_element()
    });

    div()
        .flex()
        .flex_col()
        .child(back)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(header)
                .child(div().h(px(1.)).w_full().bg(t.surface_4))
                .child(compatibility)
                .children(required)
                .child(changes)
                .children(optional)
                .children(incompatible)
                .children(content)
                .children(resources),
        )
        .into_any_element()
}

/// The breadcrumb label for a version page ("Version 1.2.3").
pub fn crumb_label(data: &Data, id: &str, view: Option<&VersionView>) -> String {
    let number = view
        .and_then(|v| v.full.as_ref())
        .filter(|v| v.id == id)
        .map(|v| v.version_number.clone())
        .or_else(|| data.versions.iter().find(|v| v.id == id).map(|v| v.version_number.clone()));
    match number {
        Some(n) => fl!("labrys-project-version-breadcrumb", version = n),
        None => fl!("version-content-version").into(),
    }
}

