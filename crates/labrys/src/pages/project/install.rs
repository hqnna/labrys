//! Installing projects (`providers/content-install.ts`) and the "Install project" modal
//! (`ContentInstallModal.vue`).

use std::collections::HashSet;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, Global, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    div, prelude::FluentBuilder as _, px,
};
use theseus::data::{ContentType, InstanceInstallCandidate, InstanceInstallTarget, ProjectType, Version};
use theseus::prelude::*;

use crate::router::{InstanceTab, Route};
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::TooltipExt as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, Dropdown, InputEvent, InputFrame,
    ModalFrame, TextInput, TextSize as _, close_modal, icon_sized, loader_label, open_modal,
};

/// What we know about a project when starting an install.
#[derive(Clone)]
pub struct InstallTarget {
    pub project_id: String,
    pub project_type: String,
    pub title: String,
    pub icon_url: Option<String>,
}

/// Installs in progress and finished during this session, keyed by `project|instance`.
#[derive(Default)]
pub struct Installs {
    installing: HashSet<String>,
    installed: HashSet<String>,
}

impl Global for Installs {}

fn key(project: &str, instance: Option<&str>) -> String {
    format!("{project}|{}", instance.unwrap_or(""))
}

pub fn is_installing(project: &str, instance: Option<&str>, cx: &App) -> bool {
    cx.try_global::<Installs>().is_some_and(|i| i.installing.contains(&key(project, instance)))
}

pub fn is_installed(project: &str, instance: Option<&str>, cx: &App) -> bool {
    cx.try_global::<Installs>().is_some_and(|i| i.installed.contains(&key(project, instance)))
}

fn set_state(project: &str, instance: Option<&str>, installing: bool, installed: bool, cx: &mut App) {
    let k = key(project, instance);
    let installs = cx.default_global::<Installs>();
    if installing {
        installs.installing.insert(k.clone());
    } else {
        installs.installing.remove(&k);
    }
    if installed {
        installs.installed.insert(k);
    }
    cx.refresh_windows();
}

/// Marks a project as installing (or done) for the spinners, e.g. while switching its version.
pub fn set_installing(project: &str, instance: Option<&str>, installing: bool, cx: &mut App) {
    set_state(project, instance, installing, false, cx);
}

fn content_type(project_type: &str) -> ContentType {
    project_type.parse().unwrap_or(ContentType::Mod)
}

/// `findPreferredVersion`: the newest version matching the instance's game version (and loader for mods).
fn preferred_version<'a>(versions: &'a [Version], project_type: &str, game_version: &str, loader: &str) -> Option<&'a Version> {
    let mut matching: Vec<&Version> = versions
        .iter()
        .filter(|v| {
            v.game_versions.iter().any(|g| g == game_version)
                && (project_type != "mod" || v.loaders.iter().any(|l| l == loader))
        })
        .collect();
    matching.sort_by_key(|v| std::cmp::Reverse(v.date_published));
    matching.into_iter().next()
}

async fn sorted_versions(project_id: &str) -> anyhow::Result<Vec<Version>> {
    let mut versions = theseus::cache::get_project_versions(project_id, Some(CacheBehaviour::MustRevalidate))
        .await?
        .unwrap_or_default();
    versions.sort_by_key(|v| std::cmp::Reverse(v.date_published));
    Ok(versions)
}

async fn install_into(instance_id: String, project_id: String, project_type: String, version_id: Option<String>) -> anyhow::Result<()> {
    let version_id = match version_id {
        Some(id) => Some(id),
        None => {
            let meta = theseus::instance::get(&instance_id).await?;
            let versions = sorted_versions(&project_id).await?;
            meta.and_then(|m| {
                preferred_version(
                    &versions,
                    &project_type,
                    &m.applied_content_set.game_version,
                    m.applied_content_set.loader.as_str(),
                )
                .map(|v| v.id.clone())
            })
        }
    };
    theseus::instance::install_project_with_dependencies(
        &instance_id,
        theseus::instance::InstallProjectWithDependenciesRequest {
            project_id,
            version_id,
            content_type: content_type(&project_type),
            selected: Default::default(),
        },
    )
    .await?;
    Ok(())
}

/// The version `install_into` would use, and whether it fits the instance.
struct Resolution {
    version: Option<Version>,
    compatible: bool,
    game_version: String,
    loader: String,
}

/// `findPreferredVersion` / `isVersionCompatible` for an instance: the requested version, or the
/// preferred one, falling back to the newest.
async fn resolve_version(instance_id: &str, project_id: &str, project_type: &str, version_id: Option<&str>) -> anyhow::Result<Resolution> {
    let meta = theseus::instance::get(instance_id).await?.ok_or_else(|| anyhow::anyhow!("instance not found"))?;
    let game_version = meta.applied_content_set.game_version.clone();
    let loader = meta.applied_content_set.loader.as_str().to_string();
    let versions = sorted_versions(project_id).await?;
    let version = match version_id {
        Some(id) => versions.iter().find(|v| v.id == id).cloned(),
        None => preferred_version(&versions, project_type, &game_version, &loader).cloned(),
    }
    .or_else(|| versions.first().cloned());
    let compatible = version.as_ref().is_some_and(|v| {
        v.game_versions.iter().any(|g| *g == game_version)
            && (project_type != "mod" || v.loaders.iter().any(|l| *l == loader || l == "datapack"))
    });
    Ok(Resolution { version, compatible, game_version, loader })
}

/// `showIncompatibilityWarning`: pick any version, installed without its dependencies.
fn show_incompatibility_warning(target: InstallTarget, instance_id: String, resolution: Resolution, cx: &mut App) {
    let label = if matches!(target.project_type.as_str(), "resourcepack" | "datapack") {
        resolution.game_version.clone()
    } else {
        format!("{} {}", resolution.loader, resolution.game_version).trim().to_string()
    };
    let opts = super::updater::UpdaterOptions {
        project_id: target.project_id.clone(),
        project_type: target.project_type.clone(),
        project_name: target.title.clone(),
        icon_url: target.icon_url.clone(),
        game_version: resolution.game_version,
        loader: resolution.loader,
        current_version: None,
        initial_version: resolution.version.map(|v| v.id),
        mode: super::updater::UpdaterMode::IncompatibilityWarning,
        warning: Some(fl!("app-content-install-no-compatible-versions", compatibilityLabel = label.to_string())),
    };
    let project = target.project_id.clone();
    super::updater::open(
        opts,
        move |version, _, cx| {
            let (project, instance_id) = (project.clone(), instance_id.clone());
            set_state(&project, Some(&instance_id), true, false, cx);
            let id = instance_id.clone();
            let task = crate::backend::run(async move {
                theseus::instance::add_project_from_version(&id, &version.id, theseus::DownloadReason::Standalone, None)
                    .await?;
                Ok(())
            });
            cx.spawn(async move |cx| {
                let result = task.await;
                cx.update(|cx| {
                    if let Err(error) = &result {
                        crate::pages::instance::show_error(&fl!("labrys-project-install-couldnt-install-the-project"), error, cx);
                    }
                    set_state(&project, Some(&instance_id), false, result.is_ok(), cx);
                })
            })
            .detach();
        },
        cx,
    );
}

/// Installs into an existing instance, or shows the incompatibility warning when the version
/// doesn't match it. `done` gets whether the install succeeded.
pub fn install_to_instance(
    target: InstallTarget,
    instance_id: String,
    version_id: Option<String>,
    done: impl FnOnce(bool, &mut App) + 'static,
    cx: &mut App,
) {
    set_state(&target.project_id, Some(&instance_id), true, false, cx);
    let (project, kind, id) = (target.project_id.clone(), target.project_type.clone(), instance_id.clone());
    let task = crate::backend::run(async move {
        let resolution = resolve_version(&id, &project, &kind, version_id.as_deref()).await?;
        if !resolution.compatible {
            return Ok(Some(resolution));
        }
        let version = resolution.version.map(|v| v.id);
        install_into(id, project, kind, version).await?;
        Ok(None)
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(Some(resolution)) => {
                set_state(&target.project_id, Some(&instance_id), false, false, cx);
                if resolution.version.is_some() {
                    show_incompatibility_warning(target, instance_id, resolution, cx);
                } else {
                    crate::pages::instance::show_error(&fl!("labrys-project-install-couldnt-install-the-project"), &anyhow::anyhow!("No version found"), cx);
                }
                done(false, cx);
            }
            Ok(None) => {
                set_state(&target.project_id, Some(&instance_id), false, true, cx);
                done(true, cx);
            }
            Err(error) => {
                tracing::error!("install failed: {error:#}");
                set_state(&target.project_id, Some(&instance_id), false, false, cx);
                crate::pages::instance::show_error(&fl!("labrys-project-install-couldnt-install-the-project"), &error, cx);
                done(false, cx);
            }
        })
    })
    .detach();
}

fn create_modpack_instance(target: InstallTarget, version_id: Option<String>, navigate: bool, cx: &mut App) {
    set_state(&target.project_id, None, true, false, cx);
    let t = target.clone();
    let task = crate::backend::run(async move {
        let version_id = match version_id {
            Some(id) => id,
            None => sorted_versions(&t.project_id)
                .await?
                .first()
                .map(|v| v.id.clone())
                .ok_or_else(|| anyhow::anyhow!("this modpack has no versions"))?,
        };
        let job = theseus::install::create_modpack_instance(
            theseus::pack::install_from::CreatePackLocation::FromVersionId {
                project_id: t.project_id.clone(),
                version_id,
                title: t.title.clone(),
                icon_url: t.icon_url.clone(),
            },
            None,
        )
        .await?;
        Ok(job.instance_id)
    });
    let project = target.project_id.clone();
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            set_state(&project, None, false, result.is_ok(), cx);
            match result {
                Ok(Some(id)) if navigate => crate::shell::navigate(Route::Instance { id, tab: InstanceTab::Content }, cx),
                Ok(_) => {}
                Err(error) => tracing::error!("modpack install failed: {error:#}"),
            }
        })
    })
    .detach();
}

/// Installs a modpack from Browse (`chooseModpackVersion` + `installToInstance`): the newest version
/// matching the selected game version and loader filters, then the instance opens.
pub fn install_modpack_matching(target: InstallTarget, game_versions: Vec<String>, loaders: Vec<String>, window: &mut Window, cx: &mut App) {
    set_state(&target.project_id, None, true, false, cx);
    let project_id = target.project_id.clone();
    let task = crate::backend::run(async move {
        let versions = sorted_versions(&project_id).await?;
        let matches = |v: &&Version| {
            (game_versions.is_empty() || v.game_versions.iter().any(|g| game_versions.contains(g)))
                && (loaders.is_empty() || v.loaders.iter().any(|l| loaders.iter().any(|w| w.eq_ignore_ascii_case(l))))
        };
        match versions.iter().find(matches) {
            Some(version) => Ok(version.id.clone()),
            None => {
                let versions_label = if game_versions.is_empty() { fl!("labrys-project-install-any-game-version").into() } else { game_versions.join(", ") };
                let loaders_label = if loaders.is_empty() { fl!("labrys-project-install-any-loader").into() } else { loaders.join(", ") };
                anyhow::bail!("No compatible version found for {versions_label} / {loaders_label}.")
            }
        }
    });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| {
                set_state(&target.project_id, None, false, false, cx);
                match result {
                    Ok(version_id) => install(target, None, Some(version_id), true, window, cx),
                    Err(error) => crate::ui::notify_error(cx, &error),
                }
            });
        })
        .detach();
}

/// `contentInstall.install`: modpacks become a new instance, other projects go into `instance`
/// or open the "Install project" modal.
pub fn install(target: InstallTarget, instance: Option<String>, version_id: Option<String>, navigate: bool, window: &mut Window, cx: &mut App) {
    if target.project_type == "modpack" {
        let store = crate::shell::store(cx).read(cx);
        let skip = store.settings.as_ref().is_some_and(|s| s.skip_non_essential_warnings);
        let existing = store.instances.iter().find(|meta| {
            matches!(&meta.link, InstanceLink::ModrinthModpack { project_id, .. } if *project_id == target.project_id)
        });
        if let Some(existing) = existing.filter(|_| !skip) {
            let modal = ModpackAlreadyInstalledModal {
                target,
                version_id,
                navigate,
                instance_id: existing.instance.id.clone(),
                instance_name: existing.instance.name.clone(),
            };
            open_modal(cx.new(|_| modal), cx);
            return;
        }
        create_modpack_instance(target, version_id, navigate, cx);
        return;
    }
    match instance {
        Some(instance_id) => install_to_instance(target, instance_id, version_id, |_, _| {}, cx),
        None => {
            let modal = cx.new(|cx| ContentInstallModal::new(target, window, cx));
            open_modal(modal, cx);
        }
    }
}

/// `ModpackAlreadyInstalledModal.vue`.
struct ModpackAlreadyInstalledModal {
    target: InstallTarget,
    version_id: Option<String>,
    navigate: bool,
    instance_id: String,
    instance_name: String,
}

impl Render for ModpackAlreadyInstalledModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let instance_id = self.instance_id.clone();
        let (target, version_id, navigate) = (self.target.clone(), self.version_id.clone(), self.navigate);
        let highlight = gpui::HighlightStyle { font_weight: Some(FontWeight::MEDIUM), color: Some(t.contrast), ..Default::default() };
        ModalFrame::new(fl!("app-instance-modpack-already-installed-header"))
            .width(px(500.))
            .child(
                div().text_color(t.secondary).child(
                    crate::i18n::rich_text(
                        "modpack-already-installed",
                        crate::i18n::rich(&fl!("app-instance-modpack-already-installed-body", instanceName = self.instance_name.to_string())),
                        move |_| highlight,
                        |_, _, _| {},
                    ),
                ),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("modpack-dup-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(Button::new("modpack-dup-instance").label(fl!("app-instance-modpack-already-installed-instance")).trailing_icon("right-arrow").on_click(
                        move |_, _, cx| {
                            close_modal(cx);
                            crate::shell::navigate(Route::Instance { id: instance_id.clone(), tab: InstanceTab::Content }, cx);
                        },
                    ))
                    .child(
                        Button::new("modpack-dup-create")
                            .label(fl!("app-instance-modpack-already-installed-create"))
                            .icon("plus")
                            .kind(ButtonKind::Colored(ButtonColor::Orange))
                            .on_click(move |_, _, cx| {
                                close_modal(cx);
                                create_modpack_instance(target.clone(), version_id.clone(), navigate, cx);
                            }),
                    ),
            )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Existing,
    New,
}

const LOADERS: [&str; 5] = ["vanilla", "fabric", "quilt", "neoforge", "forge"];

pub struct ContentInstallModal {
    target: InstallTarget,
    tab: Tab,
    versions: Option<Vec<Version>>,
    candidates: Option<Vec<InstanceInstallCandidate>>,
    search: Entity<TextInput>,
    show_unavailable: bool,
    name: Entity<TextInput>,
    loader: Option<&'static str>,
    game_version: Option<String>,
    busy: bool,
    error: Option<String>,
    /// Release game versions, newest first, from the tags.
    release_order: Vec<String>,
    /// The project card shown above the instance type when a link opened the modal (`showProjectInfo`).
    project_info: Option<ProjectInfo>,
}

/// `ContentInstallProjectInfo`: the project, and its organization or owning member once loaded.
struct ProjectInfo {
    slug: String,
    owner: Option<ProjectOwner>,
}

struct ProjectOwner {
    name: String,
    icon_url: Option<String>,
    /// Organizations open on modrinth.com; users open the in-app User page.
    organization_slug: Option<String>,
}

/// Opens the "Install project" modal with the project card on top, as the original does for
/// `modrinth://` links. Modpacks install directly, like `install`.
pub fn install_from_link(project: theseus::data::Project, version_id: Option<String>, window: &mut Window, cx: &mut App) {
    let target = InstallTarget {
        project_id: project.id.clone(),
        project_type: project.project_type.clone(),
        title: project.title.clone(),
        icon_url: project.icon_url.clone(),
    };
    if target.project_type == "modpack" {
        install(target, None, version_id, true, window, cx);
        return;
    }
    let modal = cx.new(|cx| {
        let mut modal = ContentInstallModal::new(target, window, cx);
        modal.project_info =
            Some(ProjectInfo { slug: project.slug.clone().unwrap_or_else(|| project.id.clone()), owner: None });
        let owner = crate::backend::run(async move {
            let behaviour = Some(CacheBehaviour::MustRevalidate);
            if let Some(org) = &project.organization {
                let org = theseus::cache::get_organization(org, behaviour).await?;
                return Ok(org.map(|o| ProjectOwner { name: o.name, icon_url: o.icon_url, organization_slug: Some(o.slug) }));
            }
            let members = theseus::cache::get_team(&project.team, behaviour).await?.unwrap_or_default();
            Ok(members.into_iter().find(|m| m.is_owner).map(|m| ProjectOwner {
                name: m.user.username,
                icon_url: m.user.avatar_url,
                organization_slug: None,
            }))
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(owner)) = owner.await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(info) = &mut this.project_info {
                        info.owner = Some(owner);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        modal
    });
    open_modal(modal, cx);
}

impl ContentInstallModal {
    fn new(target: InstallTarget, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("instances-content-install-search-placeholder"), cx));
        let name = cx.new(|cx| TextInput::new(fl!("labrys-project-install-new-instance-1"), cx));
        for input in [&search, &name] {
            cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Changed) {
                    cx.notify();
                }
            })
            .detach();
        }
        let project_id = target.project_id.clone();
        let project_type = target.project_type.clone();
        let task = crate::backend::run(async move {
            let versions = sorted_versions(&project_id).await?;
            let mut targets: Vec<InstanceInstallTarget> = Vec::new();
            for version in &versions {
                for game_version in &version.game_versions {
                    for loader in &version.loaders {
                        if !targets.iter().any(|t| &t.game_version == game_version && &t.loader == loader) {
                            targets.push(InstanceInstallTarget { game_version: game_version.clone(), loader: loader.clone() });
                        }
                    }
                }
            }
            let kind = ProjectType::from_name(&project_type).unwrap_or(ProjectType::Mod);
            let candidates = theseus::instance::get_install_candidates(&project_id, kind, targets).await?;
            Ok((versions, candidates))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok((versions, candidates)) => {
                        this.loader = LOADERS.into_iter().find(|l| this.supports_loader(&versions, l));
                        this.versions = Some(versions);
                        this.game_version = this.game_versions().first().cloned();
                        this.candidates = Some(candidates);
                    }
                    Err(error) => this.error = Some(format!("{error:#}")),
                }
                cx.notify();
            })
        })
        .detach();
        Self {
            target,
            tab: Tab::Existing,
            versions: None,
            candidates: None,
            search,
            show_unavailable: false,
            name,
            loader: None,
            game_version: None,
            busy: false,
            error: None,
            release_order: crate::pages::browse::data::tags(cx)
                .map(|t| t.game_versions.iter().filter(|v| v.version_type == "release").map(|v| v.version.clone()).collect())
                .unwrap_or_default(),
            project_info: None,
        }
    }

    fn project_card(&self, info: &ProjectInfo, t: &Theme) -> AnyElement {
        let slug = info.slug.clone();
        let open_project = move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
            close_modal(cx);
            crate::shell::navigate(Route::Project { id: slug.clone().into(), tab: Default::default(), instance: None }, cx);
        };
        let owner = info.owner.as_ref().map(|owner| {
            let org = owner.organization_slug.clone();
            let name = owner.name.clone();
            let avatar = Avatar::new(AvatarSource::from_icon(owner.icon_url.as_deref()), px(20.));
            div()
                .id("install-project-owner")
                .flex()
                .items_center()
                .gap(px(6.))
                .text_sm_tw()
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.secondary)
                .cursor_pointer()
                .hover(|s| s.underline())
                .child(if org.is_some() { avatar.radius(px(6.)) } else { avatar.circle() })
                .child(owner.name.clone())
                .on_click(move |_, _, cx| match &org {
                    Some(org) => crate::ui::open_link(&format!("https://modrinth.com/organization/{org}"), cx),
                    None => {
                        close_modal(cx);
                        crate::shell::navigate(Route::user(&name), cx);
                    }
                })
        });
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .mx(px(24.))
            .mt(px(24.))
            .p(px(12.))
            .rounded(px(20.))
            .bg(t.surface_2)
            .child(
                div()
                    .id("install-project-icon")
                    .flex_shrink_0()
                    .cursor_pointer()
                    .child(Avatar::new(AvatarSource::from_icon(self.target.icon_url.as_deref()), px(56.)).radius(px(16.)))
                    .on_click(open_project.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .id("install-project-title")
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .child(self.target.title.clone())
                            .on_click(open_project),
                    )
                    .children(owner),
            )
            .into_any_element()
    }

    fn version_loaders(&self, loader: &str) -> Vec<&'static str> {
        match loader {
            "vanilla" => vec!["vanilla", "datapack", "minecraft", "iris", "optifine", "canvas"],
            "fabric" => vec!["fabric", "iris", "optifine", "datapack", "minecraft", "vanilla"],
            "quilt" => vec!["quilt", "fabric", "iris", "optifine", "datapack", "minecraft", "vanilla"],
            "neoforge" => vec!["neoforge", "iris", "optifine", "datapack", "minecraft", "vanilla"],
            _ => vec!["forge", "optifine", "datapack", "minecraft", "vanilla"],
        }
    }

    fn supports_loader(&self, versions: &[Version], loader: &str) -> bool {
        let accepted = self.version_loaders(loader);
        let strict = self.target.project_type == "mod";
        versions.iter().any(|v| {
            v.loaders.iter().any(|l| if strict { l == loader } else { accepted.contains(&l.as_str()) })
        })
    }

    fn game_versions(&self) -> Vec<String> {
        let Some(versions) = &self.versions else { return Vec::new() };
        let Some(loader) = self.loader else { return Vec::new() };
        let accepted = self.version_loaders(loader);
        let strict = self.target.project_type == "mod";
        let mut out: Vec<String> = Vec::new();
        let release_order = &self.release_order;
        for v in versions {
            if v.loaders.iter().any(|l| if strict { l == loader } else { accepted.contains(&l.as_str()) }) {
                for g in &v.game_versions {
                    if !out.contains(g) && (release_order.is_empty() || release_order.contains(g)) {
                        out.push(g.clone());
                    }
                }
            }
        }
        if !release_order.is_empty() {
            out.sort_by_key(|g| release_order.iter().position(|r| r == g).unwrap_or(usize::MAX));
        }
        out
    }

    fn install_existing(&mut self, candidate: &InstanceInstallCandidate, cx: &mut Context<Self>) {
        let instance_id = candidate.id.clone();
        let version_id = self.versions.as_ref().and_then(|versions| {
            preferred_version(versions, &self.target.project_type, &candidate.game_version, candidate.loader.as_str())
                .map(|v| v.id.clone())
        });
        let weak = cx.weak_entity();
        let id = instance_id.clone();
        install_to_instance(
            self.target.clone(),
            instance_id,
            version_id,
            move |ok, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if ok && let Some(c) = this.candidates.as_mut().and_then(|c| c.iter_mut().find(|c| c.id == id)) {
                        c.installed = true;
                    }
                    cx.notify();
                });
            },
            cx,
        );
        cx.notify();
    }

    fn create_and_install(&mut self, cx: &mut Context<Self>) {
        let (Some(loader), Some(game_version)) = (self.loader, self.game_version.clone()) else { return };
        let name = match self.name.read(cx).text().trim() {
            "" => fl!("labrys-project-install-new-instance-1").to_string(),
            n => n.to_string(),
        };
        let accepted = self.version_loaders(loader);
        let version_id = self.versions.as_ref().and_then(|versions| {
            versions
                .iter()
                .find(|v| v.game_versions.contains(&game_version) && v.loaders.iter().any(|l| accepted.contains(&l.as_str())))
                .map(|v| v.id.clone())
        });
        let target = self.target.clone();
        self.busy = true;
        let task = crate::backend::run(async move {
            let job = theseus::install::create_instance(
                name,
                game_version,
                ModLoader::from_string(loader),
                Some("latest".into()),
                None,
                None,
                InstanceLink::Unmanaged,
            )
            .await?;
            let instance_id = job.instance_id.clone().ok_or_else(|| anyhow::anyhow!("no instance was created"))?;
            let job_id: uuid::Uuid = job.job_id.parse()?;
            loop {
                let job = theseus::install::get_job(job_id).await?;
                if job.finished.is_some() {
                    if let Some(error) = job.error {
                        anyhow::bail!("{}", error.message);
                    }
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
            install_into(instance_id.clone(), target.project_id, target.project_type, version_id).await?;
            Ok(instance_id)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(id) => {
                        close_modal(cx);
                        crate::shell::navigate(Route::Instance { id, tab: InstanceTab::Content }, cx);
                    }
                    Err(error) => this.error = Some(format!("{error:#}")),
                }
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }

    fn existing(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let query = self.search.read(cx).text().to_lowercase();
        let installing = |id: &str, cx: &App| is_installing(&self.target.project_id, Some(id), cx);
        let rows: Vec<AnyElement> = match &self.candidates {
            None => vec![div().py(px(40.)).flex().justify_center().child(crate::ui::spinner("candidates", px(24.), t.secondary)).into_any_element()],
            Some(candidates) => candidates
                .iter()
                .filter(|c| (self.show_unavailable || c.compatible) && (query.is_empty() || c.name.to_lowercase().contains(&query)))
                .map(|c| {
                    let candidate = c.clone();
                    let busy = installing(&c.id, cx);
                    let installed = c.installed || is_installed(&self.target.project_id, Some(&c.id), cx);
                    div()
                        .id(SharedString::from(format!("candidate-{}", c.id)))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(24.))
                        .py(px(6.))
                        .hover(|s| s.bg(t.surface_3))
                        .when(!c.compatible, |el| el.opacity(0.6))
                        .child(Avatar::new(AvatarSource::from_icon(c.icon_path.as_deref()), px(40.)).radius(px(10.)).tint_by(c.id.clone()))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).truncate().child(c.name.clone()))
                                .child(
                                    div()
                                        .text_sm_tw()
                                        .text_color(t.secondary)
                                        .child(format!("{} {}", loader_label(c.loader.as_str()), c.game_version)),
                                ),
                        )
                        .child(if installed {
                            Button::new(SharedString::from(format!("installed-{}", c.id)))
                                .label(fl!("instances-content-install-installed-badge"))
                                .icon("check")
                                .disabled(true)
                                .into_any_element()
                        } else {
                            Button::new(SharedString::from(format!("install-{}", c.id)))
                                .label(if busy { fl!("app-instance-card-installing") } else { fl!("instances-content-install-install-button") })
                                .icon("download")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, _, cx| this.install_existing(&candidate, cx)))
                                .into_any_element()
                        })
                        .into_any_element()
                })
                .collect(),
        };
        let empty = rows.is_empty();
        // `height: 400px; overflow-y: auto` on the whole tab, search row included.
        let scroller = div()
            .id("candidate-list")
            .h(px(400.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(12.))
            .py(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(24.))
                    .child(div().flex_1().child(InputFrame::new(&self.search).icon("search")))
                    .child(
                        Button::icon_button(
                            "toggle-unavailable",
                            if self.show_unavailable { "eye-off" } else { "eye" },
                            &if self.show_unavailable { fl!("instances-content-install-hide-unavailable") } else { fl!("instances-content-install-show-unavailable") },
                        )
                        .kind(ButtonKind::Outlined(None))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_unavailable = !this.show_unavailable;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .when(empty, |el| {
                        el.child(
                            div()
                                .pt(px(40.))
                                .flex()
                                .justify_center()
                                .text_color(t.base)
                                .child(fl!("instances-content-install-no-instances")),
                        )
                    })
                    .children(rows),
            );
        crate::ui::with_scrollbar(scroller, "candidate-list-scrollbar", None, crate::ui::ScrollbarStyle::Native, window, cx)
            .into_any_element()
    }

    fn new_instance(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let label = |text: &str| {
            div().mb(px(8.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(text.to_string())
        };
        let versions = self.versions.clone().unwrap_or_default();
        let loaders: Vec<AnyElement> = LOADERS
            .into_iter()
            .map(|l| {
                let supported = self.versions.is_none() || self.supports_loader(&versions, l);
                let active = self.loader == Some(l);
                segment(SharedString::from(format!("loader-{l}")), &loader_label(l), active, supported, t)
                    .when(supported, |el| {
                        el.on_click(cx.listener(move |this, _, _, cx| {
                            this.loader = Some(l);
                            this.game_version = this.game_versions().first().cloned();
                            cx.notify();
                        }))
                    })
                    .when(!supported, |el| el.tooltip_text(fl!("instances-content-install-unsupported-loader-tooltip")))
                    .into_any_element()
            })
            .collect();
        let game_versions = self.game_versions();
        let selected = self.game_version.as_ref().and_then(|g| game_versions.iter().position(|v| v == g));
        let options: Vec<SharedString> = game_versions.iter().map(|g| SharedString::from(g.clone())).collect();
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .p(px(24.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(Avatar::new(AvatarSource::None, px(124.)).radius(px(20.)))
                    .child(
                        div().flex().flex_col().gap(px(8.)).child(
                            Button::new("icon-upload").label(fl!("creation-flow-modal-custom-setup-icon-select")).icon("upload").kind(ButtonKind::Outlined(None)),
                        ),
                    ),
            )
            .child(div().child(label(&fl!("instances-content-install-name-label"))).child(InputFrame::new(&self.name)))
            .child(div().child(label(&fl!("instances-content-install-loader-label"))).child(segmented(loaders, t)))
            .child(
                div().child(label(&fl!("app-library-sort-game-version"))).child(
                    Dropdown::new("game-version", options.clone(), selected)
                        .placeholder(fl!("instances-content-install-game-version-placeholder"))
                        .width(px(288.))
                        .on_select({
                            let weak = cx.weak_entity();
                            move |i, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.game_version = options.get(i).map(|s| s.to_string());
                                    cx.notify();
                                });
                            }
                        }),
                ),
            )
            .into_any_element()
    }
}

fn segment(id: SharedString, text: &str, active: bool, enabled: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    let indicator: gpui::Hsla = {
        let b: gpui::Rgba = t.brand.into();
        let s: gpui::Rgba = t.surface_3.into();
        gpui::Rgba { r: b.r * 0.3 + s.r * 0.7, g: b.g * 0.3 + s.g * 0.7, b: b.b * 0.3 + s.b * 0.7, a: 1. }.into()
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(32.))
        .px(px(12.))
        .rounded(px(10.))
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if active { t.brand } else if enabled { t.contrast } else { t.secondary })
        .when(active, |el| el.bg(indicator))
        .when(!active && enabled, |el| el.cursor_pointer().hover(|s| s.bg(crate::theme::with_alpha(t.surface_4, 0.5))))
        .child(text.to_string())
}

fn segmented(children: Vec<AnyElement>, t: &Theme) -> impl IntoElement {
    div().flex().child(
    div()
        .flex()
        .flex_none()
        .w_auto()
        .items_center()
        .gap(px(2.))
        .p(px(1.))
        .h(px(36.))
        .rounded(px(12.))
        .border_1()
        .border_color(t.surface_5)
        .children(children),
    )
}

impl Render for ContentInstallModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let tab = self.tab;
        let tabs = vec![
            segment("tab-existing".into(), &fl!("instances-content-install-existing-tab"), tab == Tab::Existing, true, &t)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tab = Tab::Existing;
                    cx.notify();
                }))
                .into_any_element(),
            segment("tab-new".into(), &fl!("instances-content-install-new-tab"), tab == Tab::New, true, &t)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tab = Tab::New;
                    cx.notify();
                }))
                .into_any_element(),
        ];
        let body = match tab {
            Tab::Existing => self.existing(&t, window, cx),
            Tab::New => self.new_instance(&t, cx),
        };
        let compatible = self.candidates.as_ref().map_or(0, |c| c.iter().filter(|c| c.compatible).count());
        let footer = match tab {
            Tab::Existing => div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(24.))
                .py(px(16.))
                .border_t_1()
                .border_color(t.surface_5)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .text_color(t.base)
                        .child(icon_sized("box", px(20.), t.base))
                        .child(fl!("instances-content-install-compatible-count", count = compatible)),
                )
                .child(Button::new("cancel").label(fl!("app-instance-add-server-cancel")).icon("x").kind(ButtonKind::Outlined(None)).on_click(|_, _, cx| close_modal(cx)))
                .into_any_element(),
            Tab::New => div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .px(px(16.))
                .pb(px(16.))
                .child(Button::new("cancel").label(fl!("app-instance-add-server-cancel")).icon("x").kind(ButtonKind::Outlined(None)).on_click(|_, _, cx| close_modal(cx)))
                .child(
                    Button::new("install-new")
                        .label(if self.busy { fl!("app-instance-card-installing") } else { fl!("instances-content-install-install-button") })
                        .icon("download")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .disabled(self.busy || self.game_version.is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.create_and_install(cx))),
                )
                .into_any_element(),
        };
        div()
            .w(px(560.))
            .child(
                ModalFrame::new(fl!("instances-content-install-header"))
                    .width(px(560.))
                    .flush_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .when_some(self.project_info.as_ref().map(|info| self.project_card(info, &t)), |el, card| el.child(card))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .px(px(24.))
                                    .pt(px(21.))
                                    .pb(px(24.))
                                    .border_b_1()
                                    .border_color(t.surface_5)
                                    .child(
                                        div()
                                            .line_height(px(24.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.contrast)
                                            .child(fl!("instances-content-install-instance-type")),
                                    )
                                    .child(segmented(tabs, &t)),
                            )
                            .child(body)
                            .when_some(self.error.clone(), |el, error| {
                                el.child(div().px(px(24.)).pb(px(8.)).text_sm_tw().text_color(t.red).child(error))
                            }),
                    )
                    .child(footer),
            )
    }
}
