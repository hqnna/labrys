//! The instance creation flow (`CreationFlowModal`, type `instance`): setup type, custom setup,
//! import from other launchers, and installing an `.mrpack` file.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, Transformation, Window, div, prelude::FluentBuilder as _, px,
};
use theseus::metadata::Manifest;
use theseus::pack::import::ImportLauncherType;
use theseus::pack::install_from::CreatePackLocation;
use theseus::prelude::{IconConfig, InstanceLink, ModLoader};

use super::icon_editor::{self, IconEditorModal};
use crate::router::{InstanceTab, Route};
use crate::shell::navigate;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Admonition, AdmonitionKind, Avatar, AvatarSource, BigOptionButton, Button, ButtonColor, ButtonKind,
    ButtonSize, Checkbox, ComboOption, Combobox, ComboboxEvent, InputEvent, InputFrame, ModalFrame,
    SegmentedControl, TextInput, close_modal, icon_sized, open_modal, snapshot_toggle, spinner,
};

pub fn open(window: &mut Window, cx: &mut App) {
    let modal = cx.new(|cx| CreateInstanceModal::new(Stage::SetupType, window, cx));
    open_modal(modal, cx);
}

pub fn open_import(window: &mut Window, cx: &mut App) {
    let modal = cx.new(|cx| CreateInstanceModal::new(Stage::Import, window, cx));
    open_modal(modal, cx);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    SetupType,
    Custom,
    Import,
}

/// Loader chips in display order, with their manifest key and theseus loader.
const LOADERS: [(&str, Option<&str>, ModLoader); 5] = [
    ("Vanilla", None, ModLoader::Vanilla),
    ("Fabric", Some("fabric"), ModLoader::Fabric),
    ("NeoForge", Some("neo"), ModLoader::NeoForge),
    ("Forge", Some("forge"), ModLoader::Forge),
    ("Quilt", Some("quilt"), ModLoader::Quilt),
];

const PLACEHOLDER_VERSION: &str = "${modrinth.gameVersion}";

/// `getDetectedLaunchers` order.
const LAUNCHERS: [ImportLauncherType; 5] = [
    ImportLauncherType::MultiMC,
    ImportLauncherType::GDLauncher,
    ImportLauncherType::ATLauncher,
    ImportLauncherType::Curseforge,
    ImportLauncherType::PrismLauncher,
];

#[derive(Clone)]
struct LoaderVersion {
    id: String,
    stable: bool,
}

#[derive(Clone)]
struct Hit {
    project_id: String,
    project_type: String,
    title: String,
    icon_url: String,
}

struct Launcher {
    name: String,
    launcher_type: ImportLauncherType,
    path: PathBuf,
    instances: Vec<String>,
}

pub struct CreateInstanceModal {
    stage: Stage,
    busy: bool,

    project_search: Entity<Combobox>,
    search_hits: HashMap<SharedString, Hit>,
    search_generation: usize,

    icon_path: Option<String>,
    icon_config: Option<IconConfig>,
    randomizing: bool,
    name: Entity<TextInput>,
    loader: usize,
    /// Minecraft versions newest first, with whether each is a release.
    game_versions: Option<Vec<(String, bool)>>,
    manifests: HashMap<&'static str, Manifest>,
    show_snapshots: bool,
    game_version_combo: Entity<Combobox>,
    game_version: Option<String>,
    loader_version_type: usize,
    loader_versions: Vec<LoaderVersion>,
    loader_version_combo: Entity<Combobox>,
    loader_version: Option<String>,

    launchers: Vec<Launcher>,
    detecting: bool,
    expanded: HashSet<String>,
    selected: HashMap<String, BTreeSet<String>>,
    import_search: Entity<TextInput>,
    show_add_path: bool,
    launcher_path: Entity<TextInput>,
    import_error: Option<SharedString>,

    _subscriptions: Vec<Subscription>,
}

impl CreateInstanceModal {
    fn new(stage: Stage, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let project_search =
            cx.new(|cx| Combobox::new("", "Search mods, modpacks, and more...", cx).search_field());
        let name = cx.new(|cx| TextInput::new("Enter instance name", cx));
        let game_version_combo = cx.new(|cx| Combobox::new("Select game version", "Search game version...", cx));
        let loader_version_combo =
            cx.new(|cx| Combobox::new("Select loader version", "Search loader version...", cx));
        let import_search = cx.new(|cx| TextInput::new("Search instance name", cx));
        let launcher_path = cx.new(|cx| TextInput::new("Path to launcher...", cx));

        let weak = cx.entity().downgrade();
        game_version_combo.update(cx, |combo, cx| {
            combo.set_no_options("Loading...", cx);
            combo.set_footer(move |_, cx| {
                let show = weak.upgrade().is_some_and(|m| m.read(cx).show_snapshots);
                let weak = weak.clone();
                snapshot_toggle(
                    show,
                    move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.show_snapshots = !this.show_snapshots;
                            this.refresh_game_versions(cx);
                        });
                    },
                    cx,
                )
            });
        });

        let subscriptions = vec![
            cx.subscribe(&project_search, |this, _, event: &ComboboxEvent, cx| match event {
                ComboboxEvent::Query(query) => this.search_projects(query.clone(), cx),
                ComboboxEvent::Selected(id) => this.pick_project(id.clone(), cx),
            }),
            cx.subscribe(&game_version_combo, |this, _, event: &ComboboxEvent, cx| {
                if let ComboboxEvent::Selected(version) = event {
                    this.game_version = Some(version.to_string());
                    this.resolve_loader_versions(cx);
                }
            }),
            cx.subscribe(&loader_version_combo, |this, _, event: &ComboboxEvent, cx| {
                if let ComboboxEvent::Selected(version) = event {
                    this.loader_version = Some(version.to_string());
                    cx.notify();
                }
            }),
            cx.subscribe(&import_search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Changed) {
                    cx.notify();
                }
            }),
        ];

        let mut this = Self {
            stage,
            busy: false,
            project_search,
            search_hits: HashMap::new(),
            search_generation: 0,
            icon_path: None,
            icon_config: None,
            randomizing: false,
            name,
            loader: 1,
            game_versions: None,
            manifests: HashMap::new(),
            show_snapshots: false,
            game_version_combo,
            game_version: None,
            loader_version_type: 0,
            loader_versions: Vec::new(),
            loader_version_combo,
            loader_version: None,
            launchers: Vec::new(),
            detecting: false,
            expanded: HashSet::new(),
            selected: HashMap::new(),
            import_search,
            show_add_path: false,
            launcher_path,
            import_error: None,
            _subscriptions: subscriptions,
        };
        this.load_game_versions(cx);
        this.load_manifest(cx);
        this.search_projects(String::new(), cx);
        if stage == Stage::Import {
            this.detect_launchers(cx);
        }
        let _ = window;
        this
    }

    fn set_stage(&mut self, stage: Stage, cx: &mut Context<Self>) {
        self.stage = stage;
        if stage == Stage::Custom && self.icon_path.is_none() && !self.randomizing {
            self.randomize_icon(cx);
        }
        if stage == Stage::Import && self.launchers.is_empty() && !self.detecting {
            self.detect_launchers(cx);
        }
        cx.notify();
    }

    // ---- Setup type -------------------------------------------------------------------------

    fn search_projects(&mut self, query: String, cx: &mut Context<Self>) {
        self.search_generation += 1;
        let generation = self.search_generation;
        let facets = "[[\"project_type:mod\",\"project_type:modpack\",\"project_type:resourcepack\",\"project_type:shader\",\"project_type:datapack\"]]";
        let mut params = format!("?facets={}&limit=10", url::form_urlencoded::byte_serialize(facets.as_bytes()).collect::<String>());
        if !query.trim().is_empty() {
            params.push_str("&query=");
            params.extend(url::form_urlencoded::byte_serialize(query.as_bytes()));
        }
        self.project_search.update(cx, |c, cx| c.set_no_options("Loading...", cx));
        let task = crate::backend::run(async move { theseus::cache::get_search_results(&params, None).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.search_generation {
                    return;
                }
                let hits = match result {
                    Ok(Some(results)) => results.result.hits,
                    Ok(None) => Vec::new(),
                    Err(error) => {
                        tracing::error!("Project search failed: {error:#}");
                        Vec::new()
                    }
                };
                let options = hits
                    .iter()
                    .map(|hit| {
                        let modpack = hit.project_type == "modpack";
                        let mut option = ComboOption::new(hit.project_id.clone(), hit.title.clone());
                        option.image = (!hit.icon_url.is_empty()).then(|| hit.icon_url.clone().into());
                        option.hover_suffix = Some(if modpack {
                            ("Install modpack".into(), "download".into())
                        } else {
                            ("Create instance".into(), "right-arrow".into())
                        });
                        option
                    })
                    .collect();
                this.search_hits = hits
                    .into_iter()
                    .map(|hit| {
                        let entry = Hit {
                            project_id: hit.project_id.clone(),
                            project_type: hit.project_type,
                            title: hit.title,
                            icon_url: hit.icon_url,
                        };
                        (hit.project_id.into(), entry)
                    })
                    .collect();
                this.project_search.update(cx, |c, cx| {
                    c.set_options(options, cx);
                    c.set_no_options("No results found", cx);
                });
            });
        })
        .detach();
    }

    /// Modpacks install their latest version directly; other projects open on their page.
    fn pick_project(&mut self, id: SharedString, cx: &mut Context<Self>) {
        let Some(hit) = self.search_hits.get(&id).cloned() else { return };
        if hit.project_type == "modpack" {
            self.busy = true;
            cx.notify();
            let task = crate::backend::run(async move {
                let versions = theseus::cache::get_project_versions(&hit.project_id, None).await?;
                let version = versions
                    .and_then(|v| v.into_iter().next())
                    .ok_or_else(|| anyhow::anyhow!("this modpack has no versions"))?;
                theseus::install::create_modpack_instance(
                    CreatePackLocation::FromVersionId {
                        project_id: hit.project_id.clone(),
                        version_id: version.id,
                        title: hit.title.clone(),
                        icon_url: (!hit.icon_url.is_empty()).then(|| hit.icon_url.clone()),
                    },
                    None,
                )
                .await
            });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.busy = false;
                    cx.notify();
                    finish_job(result, cx);
                });
            })
            .detach();
        } else {
            close_modal(cx);
            navigate(
                Route::Project { id: id.clone(), tab: Default::default(), instance: None },
                cx,
            );
        }
    }

    fn upload_modpack(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select modpack".into()),
        });
        let warn = crate::shell::store(cx).read(cx).settings.as_ref().is_none_or(|s| s.warn_on_unknown_modpacks);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                this.busy = true;
                cx.notify();
            });
            let opened = cx.update(|_, cx| open_pack_file(path, warn, cx));
            if let Ok(opened) = opened {
                opened.await;
            }
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                cx.notify();
            });
        })
        .detach();
    }

    // ---- Custom setup -----------------------------------------------------------------------

    fn randomize_icon(&mut self, cx: &mut Context<Self>) {
        self.randomizing = true;
        cx.notify();
        let config = icon_editor::random_config(self.icon_config.as_ref());
        cx.spawn(async move |this, cx| {
            let result = icon_editor::generate(config.clone(), false).await;
            let _ = this.update(cx, |this, cx| {
                this.randomizing = false;
                match result {
                    Ok(path) => {
                        this.icon_path = Some(path);
                        this.icon_config = Some(config);
                    }
                    Err(error) => tracing::error!("Could not generate an icon: {error:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn upload_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select icon".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                this.icon_path = Some(path.to_string_lossy().to_string());
                this.icon_config = None;
                cx.notify();
            });
        })
        .detach();
    }

    fn customize_icon(&mut self, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let config = self.icon_config.clone();
        let editor = cx.new(|cx| {
            IconEditorModal::new(
                config.as_ref(),
                move |path, config, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.icon_path = Some(path);
                        this.icon_config = Some(config);
                        cx.notify();
                    });
                },
                cx,
            )
        });
        open_modal(editor, cx);
    }

    fn load_game_versions(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(theseus::metadata::get_minecraft_versions());
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(catalog) => {
                        this.game_versions = Some(
                            catalog
                                .versions
                                .into_iter()
                                .map(|v| {
                                    let release = format!("{:?}", v.ty) == "Release";
                                    (v.id.0, release)
                                })
                                .collect(),
                        );
                    }
                    Err(error) => {
                        tracing::error!("Could not load game versions: {error:#}");
                        this.game_versions = Some(Vec::new());
                    }
                }
                this.refresh_game_versions(cx);
            });
        })
        .detach();
    }

    fn load_manifest(&mut self, cx: &mut Context<Self>) {
        let Some(key) = LOADERS[self.loader].1 else {
            self.refresh_game_versions(cx);
            return;
        };
        if self.manifests.contains_key(key) {
            self.refresh_game_versions(cx);
            return;
        }
        let task = crate::backend::run(theseus::metadata::get_loader_versions(key));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(manifest) => {
                        this.manifests.insert(key, manifest);
                    }
                    Err(error) => tracing::error!("Could not load {key} versions: {error:#}"),
                }
                this.refresh_game_versions(cx);
            });
        })
        .detach();
    }

    /// `gameVersionOptions` plus the "auto-select latest" watcher.
    fn refresh_game_versions(&mut self, cx: &mut Context<Self>) {
        let options: Option<Vec<String>> = self.game_versions.as_ref().and_then(|versions| {
            let versions = versions.iter().filter(|(_, release)| self.show_snapshots || *release).map(|(id, _)| id);
            match LOADERS[self.loader].1 {
                None => Some(versions.cloned().collect()),
                Some(key) => {
                    let manifest = self.manifests.get(key)?;
                    let has_placeholder = manifest.game_versions.iter().any(|v| v.id == PLACEHOLDER_VERSION);
                    let supported: HashSet<&str> = manifest
                        .game_versions
                        .iter()
                        .filter(|v| {
                            v.id != PLACEHOLDER_VERSION
                                && (has_placeholder || !v.loaders.is_empty() || v.version_group.is_some())
                        })
                        .map(|v| v.id.as_str())
                        .collect();
                    Some(versions.filter(|id| supported.contains(id.as_str())).cloned().collect())
                }
            }
        });
        let loading = options.is_none();
        let options = options.unwrap_or_default();
        if options.is_empty() {
            self.game_version = None;
        } else if !self.game_version.as_ref().is_some_and(|v| options.contains(v)) {
            self.game_version = options.first().cloned();
        }
        let selected = self.game_version.clone().map(SharedString::from);
        self.game_version_combo.update(cx, |combo, cx| {
            combo.set_options(options.iter().map(|v| ComboOption::new(v.clone(), v.clone())).collect(), cx);
            combo.set_selected(selected, cx);
            combo.set_no_options(if loading { "Loading..." } else { "No versions available" }, cx);
        });
        self.resolve_loader_versions(cx);
    }

    /// `getLoaderVersionsForGameVersion` and `autoSelectLoaderVersion`.
    fn resolve_loader_versions(&mut self, cx: &mut Context<Self>) {
        self.loader_versions = match (LOADERS[self.loader].1, &self.game_version) {
            (Some(key), Some(gv)) => self
                .manifests
                .get(key)
                .map(|manifest| {
                    macro_rules! to_entries {
                        ($loaders:expr) => {
                            $loaders.iter().map(|l| LoaderVersion { id: l.id.clone(), stable: l.stable }).collect()
                        };
                    }
                    if let Some(placeholder) = manifest.game_versions.iter().find(|v| v.id == PLACEHOLDER_VERSION) {
                        if manifest.game_versions.iter().any(|v| &v.id == gv) {
                            to_entries!(placeholder.loaders)
                        } else {
                            Vec::new()
                        }
                    } else {
                        match manifest.game_versions.iter().find(|v| &v.id == gv) {
                            Some(entry) => match &entry.version_group {
                                Some(group) => manifest
                                    .version_groups
                                    .iter()
                                    .find(|g| &g.id == group)
                                    .map(|g| to_entries!(g.loaders))
                                    .unwrap_or_default(),
                                None => to_entries!(entry.loaders),
                            },
                            None => Vec::new(),
                        }
                    }
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        self.loader_version = None;
        self.auto_select_loader_version(cx);
    }

    fn auto_select_loader_version(&mut self, cx: &mut Context<Self>) {
        let has_stable = self.loader_versions.iter().any(|v| v.stable);
        if self.loader_version_type == 0 && !has_stable && !self.loader_versions.is_empty() {
            self.loader_version_type = 1;
        }
        let first = self.loader_versions.first().map(|v| v.id.clone());
        match self.loader_version_type {
            0 => {
                self.loader_version =
                    self.loader_versions.iter().find(|v| v.stable).map(|v| v.id.clone()).or(first);
            }
            1 => self.loader_version = first,
            _ => {
                if self.loader_version.is_none() {
                    self.loader_version = first;
                }
            }
        }
        let options = self
            .loader_versions
            .iter()
            .map(|v| {
                let label = if v.stable { format!("{} (stable)", v.id) } else { v.id.clone() };
                ComboOption::new(v.id.clone(), label)
            })
            .collect();
        let selected = self.loader_version.clone().map(SharedString::from);
        self.loader_version_combo.update(cx, |combo, cx| {
            combo.set_options(options, cx);
            combo.set_selected(selected, cx);
            combo.set_no_options("No versions available", cx);
        });
        cx.notify();
    }

    fn auto_name(&self, cx: &App) -> String {
        let Some(version) = &self.game_version else { return String::new() };
        let base = format!("{} {}", LOADERS[self.loader].0, version);
        let store = crate::shell::store(cx);
        let names: HashSet<&str> = store.read(cx).instances.iter().map(|i| i.instance.name.as_str()).collect();
        if !names.contains(base.as_str()) {
            return base;
        }
        let mut n = 1;
        while names.contains(format!("{base} ({n})").as_str()) {
            n += 1;
        }
        format!("{base} ({n})")
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let Some(game_version) = self.game_version.clone() else { return };
        let loader = LOADERS[self.loader].2;
        let loader_version = if loader == ModLoader::Vanilla { None } else { self.loader_version.clone() };
        if loader != ModLoader::Vanilla && loader_version.is_none() {
            return;
        }
        let typed = self.name.read(cx).text().trim().to_string();
        let name = if typed.is_empty() { self.auto_name(cx) } else { typed };
        let icon_path = self.icon_path.clone();
        let icon_config = self.icon_config.clone();
        self.busy = true;
        cx.notify();
        let task = crate::backend::run(async move {
            theseus::install::create_instance(
                name,
                game_version,
                loader,
                loader_version,
                icon_path,
                icon_config,
                InstanceLink::Unmanaged,
            )
            .await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                cx.notify();
                finish_job(result, cx);
            });
        })
        .detach();
    }

    // ---- Import -----------------------------------------------------------------------------

    fn detect_launchers(&mut self, cx: &mut Context<Self>) {
        self.detecting = true;
        let task = crate::backend::run(async move {
            let mut found = Vec::new();
            for launcher_type in LAUNCHERS {
                let Some(path) = theseus::pack::import::get_default_launcher_path(launcher_type) else { continue };
                if let Ok(instances) = theseus::pack::import::get_importable_instances(launcher_type, path.clone()).await
                    && !instances.is_empty()
                {
                    found.push(Launcher { name: launcher_type.to_string(), launcher_type, path, instances });
                }
            }
            Ok(found)
        });
        cx.spawn(async move |this, cx| {
            let found = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.detecting = false;
                for launcher in &found {
                    this.expanded.insert(launcher.name.clone());
                }
                this.launchers = found;
                cx.notify();
            });
        })
        .detach();
    }

    fn add_launcher_path(&mut self, cx: &mut Context<Self>) {
        let path = self.launcher_path.read(cx).text().trim().to_string();
        if path.is_empty() {
            return;
        }
        let base = PathBuf::from(&path);
        let task = crate::backend::run({
            let base = base.clone();
            async move { theseus::pack::import::get_importable_instances(ImportLauncherType::Unknown, base).await }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(instances) if !instances.is_empty() => {
                        let leaf = path.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(&path).to_string();
                        let name = format!("Custom ({leaf})");
                        this.expanded.insert(name.clone());
                        this.launchers.push(Launcher {
                            name,
                            launcher_type: ImportLauncherType::Unknown,
                            path: base,
                            instances,
                        });
                        this.import_error = None;
                    }
                    _ => {
                        this.import_error =
                            Some("No instances found: No importable instances were found at the specified path.".into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn browse_launcher_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                this.launcher_path.update(cx, |input, cx| input.set_text(path.to_string_lossy().to_string(), cx));
            });
        })
        .detach();
    }

    fn selected_count(&self) -> usize {
        self.selected.values().map(BTreeSet::len).sum()
    }

    fn import_selected(&mut self, cx: &mut Context<Self>) {
        let jobs: Vec<(ImportLauncherType, PathBuf, String)> = self
            .launchers
            .iter()
            .flat_map(|launcher| {
                self.selected
                    .get(&launcher.name)
                    .into_iter()
                    .flatten()
                    .map(|instance| (launcher.launcher_type, launcher.path.clone(), instance.clone()))
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        let task = crate::backend::run(async move {
            for (launcher_type, base, folder) in jobs {
                if let Err(error) = theseus::install::import_instance(launcher_type, base, folder.clone()).await {
                    tracing::error!("Could not import {folder}: {error:#}");
                }
            }
            Ok(())
        });
        task_detach(task, cx);
        close_modal(cx);
    }

    // ---- Rendering --------------------------------------------------------------------------

    fn render_setup_type(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let busy = self.busy;
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_size(px(16.)).line_height(px(19.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child("Already know what you want to play?"))
            .child(self.project_search.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().flex_1().h(px(1.)).bg(t.surface_5))
                    .child(div().text_size(px(14.)).line_height(px(17.)).text_color(t.secondary).child("or"))
                    .child(div().flex_1().h(px(1.)).bg(t.surface_5)),
            )
            .child(div().text_size(px(16.)).line_height(px(19.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child("Choose instance type"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        BigOptionButton::new(
                            "setup-custom",
                            "boxes",
                            "Custom setup",
                            "Start from scratch by picking a loader and game version.",
                        )
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.set_stage(Stage::Custom, cx))),
                    )
                    .child(
                        BigOptionButton::new(
                            "setup-modpack",
                            "compass",
                            "Start from a mod or modpack",
                            "Choose a project and we\u{2019}ll use its latest version.",
                        )
                        .disabled(busy)
                        .on_click(|_, _, cx| {
                            close_modal(cx);
                            navigate(Route::browse("modpack"), cx);
                        }),
                    )
                    .child(
                        BigOptionButton::new(
                            "setup-upload",
                            "upload",
                            "Upload a modpack",
                            "Install a modpack from an .mrpack file on your device.",
                        )
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.upload_modpack(window, cx))),
                    )
                    .child(
                        BigOptionButton::new(
                            "setup-import",
                            "box-import",
                            "Import instance",
                            "Import an instance from Prism, CurseForge, or similar.",
                        )
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.set_stage(Stage::Import, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_custom(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let label = |text: &'static str| div().text_size(px(16.)).line_height(px(19.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(text);
        let auto_name = self.auto_name(cx);
        self.name.update(cx, |input, _| {
            input.set_placeholder(if auto_name.is_empty() { "Enter instance name".to_string() } else { auto_name });
        });

        let icon = Avatar::new(AvatarSource::from_icon(self.icon_path.as_deref()), px(124.));
        let has_icon = self.icon_path.is_some();
        let icon_picker = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id("icon-preview")
                    .group("icon-preview")
                    .relative()
                    .flex_none()
                    .size(px(124.))
                    .child(icon)
                    .when(has_icon, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .invisible()
                                .group_hover("icon-preview", |s| s.visible())
                                .child(
                                    Button::new("icon-remove").icon("x").size(ButtonSize::Sm).on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.icon_path = None;
                                            this.icon_config = None;
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        Button::new("icon-upload")
                            .label("Upload")
                            .icon("upload")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(cx.listener(|this, _, window, cx| this.upload_icon(window, cx))),
                    )
                    .child(
                        Button::new("icon-randomize")
                            .label("Randomize")
                            .icon(if self.randomizing { "spinner" } else { "refresh-cw" })
                            .kind(ButtonKind::Outlined(None))
                            .disabled(self.randomizing)
                            .on_click(cx.listener(|this, _, _, cx| this.randomize_icon(cx))),
                    )
                    .child(
                        Button::new("icon-customize")
                            .label("Customize")
                            .icon("palette")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(cx.listener(|this, _, _, cx| this.customize_icon(cx))),
                    ),
            );

        let loaders: Vec<SharedString> = LOADERS.iter().map(|(name, ..)| SharedString::from(*name)).collect();
        let show_loader_version = self.loader != 0 && self.game_version.is_some();
        let no_stable = !self.loader_versions.iter().any(|v| v.stable);
        let weak = cx.entity().downgrade();
        let weak2 = weak.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(icon_picker)
            .child(div().flex().flex_col().gap(px(8.)).child(label("Name")).child(InputFrame::new(&self.name).clearable(false)))
            .child(
                div().flex().flex_col().items_start().gap(px(8.)).child(label("Loader")).child(
                    SegmentedControl::new("loader", loaders, Some(self.loader)).on_select(move |index, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.loader = index;
                            this.loader_version_type = 0;
                            this.load_manifest(cx);
                            cx.notify();
                        });
                    }),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("Game version"))
                    .child(div().max_w(px(288.)).child(self.game_version_combo.clone())),
            )
            .when(show_loader_version, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .items_start()
                        .child(label("Loader version"))
                        .child(
                            SegmentedControl::new(
                                "loader-version-type",
                                vec!["Stable".into(), "Latest".into(), "Other".into()],
                                Some(self.loader_version_type),
                            )
                            .disabled_items(if no_stable { vec![0] } else { Vec::new() }, "No such versions available")
                            .on_select(move |index, _, cx| {
                                let _ = weak2.update(cx, |this, cx| {
                                    this.loader_version_type = index;
                                    this.auto_select_loader_version(cx);
                                });
                            }),
                        )
                        .when(self.loader_version_type == 2, |el| {
                            el.child(div().w_full().max_w(px(288.)).child(self.loader_version_combo.clone()))
                        }),
                )
            })
            .into_any_element()
    }

    fn render_import(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let query = self.import_search.read(cx).text().trim().to_lowercase();
        let total = self.selected_count();

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(24.))
            .child(div().text_size(px(16.)).line_height(px(19.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child("Launcher instances"))
            .child(
                div().when(total == 0, |el| el.invisible()).child(
                    Button::new("import-clear")
                        .label("Clear all")
                        .kind(ButtonKind::Quiet(None))
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.selected.clear();
                            cx.notify();
                        })),
                ),
            );

        let mut body = div().flex().flex_col().gap(px(8.)).child(header);
        if self.detecting {
            return body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .py(px(32.))
                        .text_size(px(14.))
                        .text_color(t.secondary)
                        .child("Detecting launcher instances..."),
                )
                .into_any_element();
        }

        if !self.launchers.is_empty() {
            body = body.child(InputFrame::new(&self.import_search).icon("search"));
            let cards: Vec<AnyElement> = self
                .launchers
                .iter()
                .enumerate()
                .filter_map(|(li, launcher)| {
                    let instances: Vec<&String> = launcher
                        .instances
                        .iter()
                        .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
                        .collect();
                    if !query.is_empty() && instances.is_empty() {
                        return None;
                    }
                    let expanded = !query.is_empty() || self.expanded.contains(&launcher.name);
                    let chosen = self.selected.get(&launcher.name).map(BTreeSet::len).unwrap_or(0);
                    let all = chosen == launcher.instances.len() && chosen > 0;
                    let some = chosen > 0 && !all;
                    let name = launcher.name.clone();
                    let name2 = launcher.name.clone();
                    let all_instances = launcher.instances.clone();
                    let last = instances.len().saturating_sub(1);
                    let no_rows = instances.is_empty();
                    let rows = instances.into_iter().enumerate().map(|(i, instance)| {
                        let checked = self.selected.get(&launcher.name).is_some_and(|s| s.contains(instance));
                        let key = launcher.name.clone();
                        let label = instance.clone();
                        let instance = instance.clone();
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .py(px(12.))
                            .pr(px(12.))
                            .pl(px(44.))
                            .border_t_1()
                            .border_color(t.surface_4)
                            .bg(if i % 2 == 0 { t.surface_2 } else { t.surface_1_5 })
                            .when(i == last, |el| el.rounded_b(px(19.)))
                            .child(
                                Checkbox::new(("import-instance", li * 10_000 + i), checked).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        let set = this.selected.entry(key.clone()).or_default();
                                        if !set.remove(&instance) {
                                            set.insert(instance.clone());
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(div().text_size(px(14.)).line_height(px(20.)).text_color(t.base).child(label))
                    });
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .rounded(px(20.))
                            .border_1()
                            .border_color(t.surface_5)
                            .overflow_hidden()
                            .child(
                                div()
                                    .id(("launcher-header", li))
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .p(px(12.))
                                    .rounded_t(px(19.))
                                    .when(!expanded || no_rows, |el| el.rounded_b(px(19.)))
                                    .bg(t.surface_3)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.expanded.remove(&name) {
                                            this.expanded.insert(name.clone());
                                        }
                                        cx.notify();
                                    }))
                                    .child(icon_sized("chevron-right", px(20.), t.secondary).with_transformation(
                                        Transformation::rotate(gpui::radians(if expanded {
                                            std::f32::consts::FRAC_PI_2
                                        } else {
                                            0.
                                        })),
                                    ))
                                    .child(
                                        Checkbox::new(("launcher-check", li), all).indeterminate(some).on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                let set = this.selected.entry(name2.clone()).or_default();
                                                if set.len() == all_instances.len() {
                                                    set.clear();
                                                } else {
                                                    set.extend(all_instances.iter().cloned());
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        div().text_size(px(16.)).line_height(px(19.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(launcher.name.clone()),
                                    ),
                            )
                            .when(expanded, |el| el.children(rows))
                            .into_any_element(),
                    )
                })
                .collect();
            body = body.child(div().flex().flex_col().gap(px(8.)).children(cards));
        }

        if self.show_add_path {
            let empty = self.launcher_path.read(cx).text().trim().is_empty();
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::icon_button("browse-launcher", "folder-search", "Browse for launcher path")
                            .on_click(cx.listener(|this, _, window, cx| this.browse_launcher_path(window, cx))),
                    )
                    .child(div().flex_1().child(InputFrame::new(&self.launcher_path)))
                    .child(
                        Button::new("add-launcher")
                            .label("Add")
                            .disabled(empty)
                            .on_click(cx.listener(|this, _, _, cx| this.add_launcher_path(cx))),
                    ),
            );
        } else {
            body = body.child(Button::new("show-add-path").label("Add launcher path").full_width().on_click(
                cx.listener(|this, _, _, cx| {
                    this.show_add_path = true;
                    cx.notify();
                }),
            ));
        }
        if let Some(error) = self.import_error.clone() {
            body = body.child(div().text_size(px(14.)).text_color(t.red).child(error));
        }
        body.into_any_element()
    }

    fn render_actions(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let busy = self.busy;
        let back = |stage: Stage| {
            Button::new("stage-back")
                .label("Back")
                .icon("left-arrow")
                .kind(ButtonKind::Outlined(None))
                .on_click(cx.listener(move |this, _, _, cx| this.set_stage(stage, cx)))
        };
        let row = div().flex().items_center().justify_end().gap(px(8.));
        match self.stage {
            Stage::SetupType => None,
            Stage::Custom => {
                let ready = self.game_version.is_some() && (self.loader == 0 || self.loader_version.is_some());
                Some(
                    row.child(back(Stage::SetupType))
                        .child(
                            Button::new("create-instance")
                                .label("Create instance")
                                .icon(if busy { "spinner" } else { "plus" })
                                .kind(ButtonKind::Colored(ButtonColor::Brand))
                                .disabled(busy || !ready)
                                .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                        )
                        .into_any_element(),
                )
            }
            Stage::Import => {
                let count = self.selected_count();
                let label = match count {
                    0 => "Import".to_string(),
                    1 => "Import 1 instance".to_string(),
                    n => format!("Import {n} instances"),
                };
                Some(
                    row.child(back(Stage::SetupType))
                        .child(
                            Button::new("import-instances")
                                .label(label)
                                .icon("download")
                                .kind(ButtonKind::Colored(ButtonColor::Brand))
                                .disabled(count == 0)
                                .on_click(cx.listener(|this, _, _, cx| this.import_selected(cx))),
                        )
                        .into_any_element(),
                )
            }
        }
    }
}

impl Render for CreateInstanceModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, body) = match self.stage {
            Stage::SetupType => ("Create instance", self.render_setup_type(cx)),
            Stage::Custom => ("Create instance", self.render_custom(cx)),
            Stage::Import => ("Import instance", self.render_import(cx)),
        };
        let actions = self.render_actions(cx);
        let busy = self.busy && self.stage == Stage::SetupType;
        let t = cx.theme().clone();
        let mut frame = ModalFrame::new(title).multi_stage().width(px(560.)).child(body).when(busy, |el| {
            el.child(div().flex().justify_center().pt(px(16.)).child(spinner("create-busy", px(24.), t.secondary)))
        });
        if let Some(actions) = actions {
            frame = frame.actions(actions);
        }
        frame
    }
}

fn task_detach(task: impl std::future::Future<Output = anyhow::Result<()>> + 'static, cx: &mut App) {
    cx.spawn(async move |_| {
        let _ = task.await;
    })
    .detach();
}

/// Closes the flow after an install job starts and opens the new instance.
fn finish_job(result: anyhow::Result<theseus::install::InstallJobSnapshot>, cx: &mut App) {
    match result {
        Ok(job) => {
            close_modal(cx);
            crate::shell::store(cx).update(cx, |store, cx| store.refresh_instances(cx));
            if let Some(id) = job.instance_id {
                navigate(Route::Instance { id, tab: InstanceTab::default() }, cx);
            }
        }
        Err(error) => tracing::error!("Could not create the instance: {error:#}"),
    }
}

/// Installs the `.mrpack` at `path` as a new instance, first warning about files that
/// aren't from Modrinth when `warn` is set.
pub fn open_pack_file(path: PathBuf, warn: bool, cx: &mut App) -> Task<()> {
    let preview_path = path.clone();
    let preview = crate::backend::run(async move {
        theseus::pack::install_from::get_instance_from_pack(CreatePackLocation::FromFile { path: preview_path }).await
    });
    cx.spawn(async move |cx| {
        let preview = preview.await;
        cx.update(|cx| match preview {
            Ok(pack) if warn && (pack.unknown_file || !pack.external_files_in_modpack.is_empty()) => {
                let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let files = pack.external_files_in_modpack.clone();
                let modal = cx.new(|_| UnknownPackWarning { path, file_name, files });
                open_modal(modal, cx);
            }
            Ok(_) => install_pack_file(path, cx),
            Err(error) => tracing::error!("Could not read the modpack: {error:#}"),
        });
    })
}

fn install_pack_file(path: PathBuf, cx: &mut App) {
    let task = crate::backend::run(async move {
        theseus::install::create_modpack_instance(CreatePackLocation::FromFile { path }, None).await
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| finish_job(result, cx));
    })
    .detach();
}

/// `UnknownPackWarningModal` in its modpack mode, without the sandbox offer.
struct UnknownPackWarning {
    path: PathBuf,
    file_name: String,
    files: Vec<String>,
}

impl Render for UnknownPackWarning {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let modpack = !self.files.is_empty();
        let rows = self.files.iter().map(|file| {
            div()
                .flex()
                .items_center()
                .h(px(48.))
                .px(px(16.))
                .border_t_1()
                .border_color(t.surface_4)
                .child(div().truncate().child(file.clone()))
        });
        let path = self.path.clone();
        let name_len = self.file_name.len();
        let text = format!(
            "{}{}",
            self.file_name,
            if modpack {
                " contains files that aren\u{2019}t published on Modrinth. We strongly recommend only installing files from sources you trust."
            } else {
                " isn\u{2019}t published on Modrinth. We strongly recommend only installing files from sources you trust."
            }
        );
        ModalFrame::new("Confirm installation").width(px(544.)).child(
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(24.))
                .child(
                    div().w_full().child(
                        Admonition::new(AdmonitionKind::Warning)
                            .header(if modpack { "Unknown files warning" } else { "Unknown file warning" })
                            .child(gpui::StyledText::new(text).with_highlights([(
                                0..name_len,
                                gpui::HighlightStyle {
                                    font_weight: Some(FontWeight::MEDIUM),
                                    color: Some(t.contrast),
                                    ..Default::default()
                                },
                            )])),
                    ),
                )
                .child(div().w_full().line_height(px(24.)).text_color(t.base).child("Files that aren't published to Modrinth aren't reviewed."))
                .when(modpack, |el| {
                    el.child(
                        div()
                            .id("unknown-files")
                            .w_full()
                            .max_h(px(242.))
                            .overflow_y_scroll()
                            .rounded(px(16.))
                            .bg(t.surface_2)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .h(px(48.))
                                    .px(px(16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.contrast)
                                    .child("Unrecognized files"),
                            )
                            .children(rows),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(24.))
                        .text_color(t.orange)
                        .child("Malware is often distributed through mod files by sharing them on platforms like Discord."),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            Button::new("install-anyway")
                                .label("Install anyway")
                                .kind(ButtonKind::Quiet(Some(ButtonColor::Orange)))
                                .on_click(move |_, _, cx| {
                                    close_modal(cx);
                                    install_pack_file(path.clone(), cx);
                                }),
                        )
                        .child(
                            Button::new("dont-install")
                                .label("Don\u{2019}t install")
                                .icon("ban")
                                .kind(ButtonKind::Colored(ButtonColor::Brand))
                                .on_click(|_, _, cx| close_modal(cx)),
                        ),
                ),
        )
    }
}
