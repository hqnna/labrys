//! Settings > Syncing (`features/settings/syncing/syncing-settings.vue`): a toggle per synced
//! option, Edit buttons that open the synced data editors, and the sync-source picker shown when
//! more than one instance could seed an option.

mod command_history;
pub mod game_settings;
mod packs;
mod servers;
mod source;

use std::collections::HashSet;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, Styled, Subscription, WeakEntity, Window, div, px,
};
use theseus::instance::{GameOptionsSourceCandidate, GlobalSyncedOptions, SyncedServer};
use theseus::prelude::{ContentItem, InstanceLink, InstanceSyncedOption as Opt, ProjectType};

use crate::store::Store;
use crate::theme::ActiveTheme as _;
use crate::ui::{Button, ButtonKind, Toggle, TooltipExt as _, open_modal};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Editable {
    GameSettings,
    Servers,
    Commands,
    ResourcePack,
    DataPack,
}

struct Row {
    option: Opt,
    title: String,
    description: String,
    editable: Option<Editable>,
}

/// `globalRows` (data packs are filtered out by `isSyncedOptionAvailable`).
fn rows() -> [Row; 6] {
    [
    Row {
        option: Opt::GameOptions,
        title: fl!("app-settings-synced-options-game-settings"),
        description: fl!("app-settings-synced-options-game-settings-description"),
        editable: Some(Editable::GameSettings),
    },
    Row {
        option: Opt::MultiplayerServers,
        title: fl!("app-settings-synced-options-multiplayer-servers"),
        description: fl!("app-settings-synced-options-multiplayer-servers-description"),
        editable: Some(Editable::Servers),
    },
    Row {
        option: Opt::ResourcePacks,
        title: fl!("app-settings-synced-options-resource-packs"),
        description: fl!("app-settings-synced-options-resource-packs-description"),
        editable: Some(Editable::ResourcePack),
    },
    Row {
        option: Opt::DataPacks,
        title: fl!("app-settings-synced-options-data-packs"),
        description: fl!("app-settings-synced-options-data-packs-description"),
        editable: Some(Editable::DataPack),
    },
    Row {
        option: Opt::CommandHistory,
        title: fl!("app-settings-synced-options-command-history"),
        description: fl!("app-settings-synced-options-command-history-description"),
        editable: Some(Editable::Commands),
    },
    Row {
        option: Opt::CreativeHotbars,
        title: fl!("app-settings-synced-options-creative-hotbars"),
        description: fl!("app-settings-synced-options-creative-hotbars-description"),
        editable: None,
    },
    ]
}

pub(crate) fn option_enabled(options: &GlobalSyncedOptions, option: Opt) -> bool {
    match option {
        Opt::GameOptions => options.game_options,
        Opt::CommandHistory => options.command_history,
        Opt::MultiplayerServers => options.multiplayer_servers,
        Opt::CreativeHotbars => options.creative_hotbars,
        Opt::Screenshots => options.screenshots,
        Opt::ResourcePacks => options.resource_packs,
        Opt::DataPacks => options.data_packs,
    }
}

fn set_option(options: &mut GlobalSyncedOptions, option: Opt, value: bool) {
    let field = match option {
        Opt::GameOptions => &mut options.game_options,
        Opt::CommandHistory => &mut options.command_history,
        Opt::MultiplayerServers => &mut options.multiplayer_servers,
        Opt::CreativeHotbars => &mut options.creative_hotbars,
        Opt::Screenshots => &mut options.screenshots,
        Opt::ResourcePacks => &mut options.resource_packs,
        Opt::DataPacks => &mut options.data_packs,
    };
    *field = value;
}

/// `canSourceMultiplayerServers`: server projects and Hosting instances can't seed the list.
fn can_source_servers(link: &InstanceLink) -> bool {
    !matches!(
        link,
        InstanceLink::ServerProject { .. } | InstanceLink::ServerProjectModpack { .. } | InstanceLink::ModrinthHosting { .. }
    )
}

/// An instance offered by the sync-source picker.
#[derive(Clone)]
pub(crate) struct Source {
    pub id: String,
    pub name: String,
    pub icon_path: Option<String>,
    pub eligible: bool,
}

/// The sync-source flow for one option (`baseOption`, `baseInstanceId` and the sources query).
pub(crate) struct BaseSource {
    pub option: Opt,
    pub selected: String,
    pub sources: Vec<Source>,
    pub loading: bool,
    pub error: bool,
    generation: u64,
    modal: Option<WeakEntity<source::SyncSourceModal>>,
}

impl BaseSource {
    /// `baseInstanceTitle` and `baseInstanceDescription`.
    pub fn copy(&self) -> (String, String) {
        match self.option {
            Opt::GameOptions => (
                fl!("app-settings-synced-options-choose-sync-source-game-settings-title"),
                fl!("app-settings-synced-options-choose-sync-source-game-settings-description"),
            ),
            Opt::MultiplayerServers => (
                fl!("app-settings-synced-options-choose-sync-source-multiplayer-servers-title"),
                fl!("app-settings-synced-options-choose-sync-source-multiplayer-servers-description"),
            ),
            Opt::CommandHistory => (
                fl!("app-settings-synced-options-choose-sync-source-command-history-title"),
                fl!("app-settings-synced-options-choose-sync-source-command-history-description"),
            ),
            Opt::CreativeHotbars => (
                fl!("app-settings-synced-options-choose-sync-source-creative-hotbars-title"),
                fl!("app-settings-synced-options-choose-sync-source-creative-hotbars-description"),
            ),
            Opt::ResourcePacks => (
                fl!("app-settings-synced-options-choose-sync-source-resource-packs-title"),
                fl!("app-sync-instances-update-choose-source-resource-packs"),
            ),
            Opt::DataPacks => (
                fl!("app-settings-synced-options-choose-sync-source-data-packs-title"),
                fl!("app-sync-instances-update-choose-source-data-packs"),
            ),
            Opt::Screenshots => (String::new(), String::new()),
        }
    }
}

/// The Syncing tab's state: the global options and everything the Edit buttons depend on.
pub struct SyncingSettings {
    store: Entity<Store>,
    global: Option<GlobalSyncedOptions>,
    initialized: Option<GlobalSyncedOptions>,
    game_sources: Vec<GameOptionsSourceCandidate>,
    servers: Vec<SyncedServer>,
    resource_packs: Vec<ContentItem>,
    data_packs: Vec<ContentItem>,
    /// `set_global_synced_option` calls in flight.
    pending: usize,
    pub(crate) base: Option<BaseSource>,
    generation: u64,
    /// The instances' ids and synced options when last loaded, to reload when they change.
    instances_key: String,
    _subscriptions: Vec<Subscription>,
}

fn instances_key(store: &Store) -> String {
    store
        .instances
        .iter()
        .map(|i| format!("{}:{:?}:{}", i.instance.id, i.synced_options, i.content_locked))
        .collect::<Vec<_>>()
        .join("|")
}

impl SyncingSettings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let store = crate::shell::store(cx);
        let subscription = cx.observe(&store, |this: &mut Self, store, cx| {
            let key = instances_key(store.read(cx));
            if key != this.instances_key {
                this.instances_key = key;
                this.load(cx);
            }
            cx.notify();
        });
        let instances_key = instances_key(store.read(cx));
        let mut this = Self {
            store,
            global: None,
            initialized: None,
            game_sources: Vec::new(),
            servers: Vec::new(),
            resource_packs: Vec::new(),
            data_packs: Vec::new(),
            pending: 0,
            base: None,
            generation: 0,
            instances_key,
            _subscriptions: vec![subscription],
        };
        this.load(cx);
        this
    }

    /// `invalidateSyncedOptions`: reloads every query the rows read.
    pub(crate) fn load(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(async {
            use theseus::instance as i;
            let global = i::get_global_synced_options().await;
            let initialized = i::get_initialized_synced_options().await.ok();
            let sources = i::list_game_options_sync_sources().await.unwrap_or_default();
            let servers = i::list_synced_servers().await.unwrap_or_default();
            let resource_packs = i::list_synced_packs(ProjectType::ResourcePack).await.unwrap_or_default();
            Ok((global, initialized, sources, servers, resource_packs))
        });
        cx.spawn(async move |this, cx| {
            let Ok((global, initialized, sources, servers, resource_packs)) = task.await else { return };
            this.update(cx, |this, cx| {
                match global {
                    Ok(global) if this.pending == 0 => this.global = Some(global),
                    Ok(_) => {}
                    Err(error) => tracing::error!("Could not load synced options: {error:#}"),
                }
                this.initialized = initialized.or(this.initialized);
                this.game_sources = sources;
                this.servers = servers;
                this.resource_packs = resource_packs;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn instances<'a>(&self, cx: &'a gpui::App) -> &'a [theseus::prelude::InstanceMetadata] {
        &self.store.read(cx).instances
    }

    /// `hasGameOptionsToEdit`.
    fn has_game_options_to_edit(&self, cx: &gpui::App) -> bool {
        if self.initialized.is_some_and(|o| o.game_options) {
            return true;
        }
        let eligible: HashSet<&str> =
            self.game_sources.iter().filter(|s| s.eligible).map(|s| s.source_id.as_str()).collect();
        self.instances(cx).iter().any(|i| i.synced_options.game_options && eligible.contains(i.instance.id.as_str()))
    }

    fn base_loading(&self) -> bool {
        self.base.as_ref().is_some_and(|b| b.loading)
    }

    /// `canToggleGlobalOptions`.
    fn can_toggle(&self) -> bool {
        self.global.is_some() && self.pending == 0 && !self.base_loading()
    }

    /// `emptySyncedContentMessage`.
    fn empty_message(&self, editable: Editable, cx: &gpui::App) -> Option<String> {
        match editable {
            Editable::Servers if self.instances(cx).is_empty() || self.servers.is_empty() => {
                Some(fl!("app-settings-synced-options-multiplayer-servers-none-synced-yet"))
            }
            Editable::ResourcePack if self.resource_packs.is_empty() => Some(fl!("app-settings-synced-options-resource-packs-none-synced-yet")),
            Editable::DataPack if self.data_packs.is_empty() => Some(fl!("app-settings-synced-options-data-packs-none-synced-yet")),
            _ => None,
        }
    }

    /// `canEditGlobalOption`.
    fn can_edit(&self, row: &Row, cx: &gpui::App) -> bool {
        let Some(editable) = row.editable else { return false };
        if !self.global.is_some_and(|g| option_enabled(&g, row.option)) || self.empty_message(editable, cx).is_some() {
            return false;
        }
        match editable {
            Editable::ResourcePack | Editable::DataPack => true,
            Editable::GameSettings => self.has_game_options_to_edit(cx),
            _ => !self.instances(cx).is_empty() && self.initialized.is_some_and(|o| option_enabled(&o, row.option)),
        }
    }

    /// `editGlobalOptionTooltip`.
    fn edit_tooltip(&self, row: &Row, cx: &gpui::App) -> String {
        let Some(editable) = row.editable else { return String::new() };
        if let Some(message) = self.empty_message(editable, cx) {
            return message;
        }
        let enabled = self.global.is_some_and(|g| option_enabled(&g, row.option));
        match editable {
            Editable::ResourcePack | Editable::DataPack => {
                if enabled { fl!("app-instance-action-edit") } else { fl!("app-settings-synced-options-packs-disabled") }
            }
            Editable::GameSettings => {
                if !self.has_game_options_to_edit(cx) {
                    fl!("app-settings-synced-options-game-settings-no-options-to-edit")
                } else if !enabled {
                    fl!("app-settings-synced-options-game-settings-disabled-tooltip")
                } else {
                    fl!("app-settings-synced-options-game-settings-button")
                }
            }
            _ if self.instances(cx).is_empty() => fl!("app-settings-synced-options-edit-no-instances"),
            _ if !self.initialized.is_some_and(|o| option_enabled(&o, row.option)) => {
                fl!("app-settings-synced-options-edit-no-synced-data")
            }
            _ => fl!("app-instance-action-edit"),
        }
    }

    /// `toggleGlobalOption`.
    fn toggle(&mut self, option: Opt, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !option.is_available() || !self.can_toggle() {
            return;
        }
        if enabled && option != Opt::Screenshots {
            self.choose_base(option, window, cx);
            return;
        }
        self.mutate(option, enabled, None, |_, _, _| {}, cx);
    }

    /// `chooseBaseInstance`: loads the candidate sources, then syncs right away when at most one
    /// is eligible or asks which one to copy from.
    pub(crate) fn choose_base(&mut self, option: Opt, window: &mut Window, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let modal = self.base.as_ref().filter(|b| b.option == option).and_then(|b| b.modal.clone());
        self.base = Some(BaseSource {
            option,
            selected: String::new(),
            sources: Vec::new(),
            loading: true,
            error: false,
            generation,
            modal,
        });
        cx.notify();
        let task = crate::backend::run(async move {
            if option == Opt::GameOptions {
                let sources = theseus::instance::list_game_options_sync_sources().await?;
                Ok(sources
                    .into_iter()
                    .map(|s| Source { id: s.source_id, name: s.name, icon_path: s.icon_path, eligible: s.eligible })
                    .collect::<Vec<_>>())
            } else {
                let instances = theseus::instance::list().await?;
                Ok(instances
                    .into_iter()
                    .map(|i| Source {
                        eligible: !i.content_locked && (option != Opt::MultiplayerServers || can_source_servers(&i.link)),
                        id: i.instance.id,
                        name: i.instance.name,
                        icon_path: i.instance.icon_path,
                    })
                    .collect())
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                let Some(base) = this.base.as_mut().filter(|b| b.generation == generation) else { return };
                base.loading = false;
                match result {
                    Err(error) => {
                        base.error = true;
                        crate::ui::notify_error(cx, &error);
                        this.show_source_modal(window, cx);
                    }
                    Ok(sources) => {
                        base.error = false;
                        let eligible: Vec<String> = sources.iter().filter(|s| s.eligible).map(|s| s.id.clone()).collect();
                        base.selected = eligible.first().cloned().unwrap_or_default();
                        base.sources = sources;
                        if eligible.len() > 1 {
                            this.show_source_modal(window, cx);
                        } else {
                            let first = eligible.into_iter().next();
                            this.mutate(
                                option,
                                true,
                                first,
                                |this, ok, cx| {
                                    if ok {
                                        this.close_source_modal(cx);
                                    }
                                },
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show_source_modal(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(base) = self.base.as_mut() else { return };
        if base.modal.as_ref().is_some_and(|m| m.upgrade().is_some()) {
            return;
        }
        let parent = cx.weak_entity();
        let modal = cx.new(|cx| source::SyncSourceModal::new(parent, cx));
        base.modal = Some(modal.downgrade());
        let generation = base.generation;
        // `on-after-hide` → `clearBaseSource`, however the modal was closed.
        cx.observe_release(&modal, move |this, _, cx| {
            if this.base.as_ref().is_some_and(|b| b.generation == generation) {
                this.base = None;
                cx.notify();
            }
        })
        .detach();
        open_modal(modal, cx);
    }

    fn close_source_modal(&mut self, cx: &mut Context<Self>) {
        let modal = self.base.take().and_then(|b| b.modal).and_then(|m| m.upgrade());
        if let Some(modal) = modal {
            crate::ui::overlay(cx).update(cx, |layer, cx| {
                layer.modals.retain(|view| view.entity_id() != modal.entity_id());
                cx.notify();
            });
        }
        cx.notify();
    }

    /// `confirmBaseInstance`.
    pub(crate) fn confirm_base(&mut self, cx: &mut Context<Self>) {
        let Some(base) = self.base.as_ref() else { return };
        if base.selected.is_empty() || self.pending > 0 {
            return;
        }
        let (option, selected) = (base.option, base.selected.clone());
        self.mutate(
            option,
            true,
            Some(selected),
            |this, ok, cx| {
                if ok {
                    this.close_source_modal(cx);
                }
            },
            cx,
        );
    }

    pub(crate) fn pending(&self) -> bool {
        self.pending > 0
    }

    /// `globalOptionMutation`: optimistic for everything but turning game settings on.
    fn mutate(
        &mut self,
        option: Opt,
        enabled: bool,
        base_instance_id: Option<String>,
        done: impl FnOnce(&mut Self, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.pending += 1;
        let previous = self.global.map(|g| option_enabled(&g, option)).unwrap_or(false);
        if (option != Opt::GameOptions || !enabled)
            && let Some(global) = self.global.as_mut()
        {
            set_option(global, option, enabled);
        }
        cx.notify();
        let task = crate::backend::run(async move {
            theseus::instance::set_global_synced_option(option, enabled, base_instance_id.as_deref()).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.pending -= 1;
                let ok = match result {
                    Ok(options) => {
                        this.global = Some(options);
                        true
                    }
                    Err(error) => {
                        if let Some(global) = this.global.as_mut() {
                            set_option(global, option, previous);
                        }
                        crate::ui::notify_error(cx, &error);
                        false
                    }
                };
                if this.pending == 0 {
                    this.load(cx);
                }
                done(this, ok, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// `editGlobalOption`.
    fn edit(&mut self, editable: Editable, cx: &mut Context<Self>) {
        let parent = cx.weak_entity();
        match editable {
            Editable::ResourcePack => packs::open(ProjectType::ResourcePack, parent, cx),
            Editable::DataPack => packs::open(ProjectType::DataPack, parent, cx),
            Editable::GameSettings => {
                if self.has_game_options_to_edit(cx) {
                    game_settings::open(
                        None,
                        Some(Box::new(move |cx: &mut gpui::App| {
                            let _ = parent.update(cx, |this, cx| this.load(cx));
                        })),
                        cx,
                    );
                }
            }
            Editable::Commands => command_history::open(cx),
            Editable::Servers => servers::open(parent, cx),
        }
    }
}

impl Render for SyncingSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        let t = cx.theme().clone();
        let can_toggle = self.can_toggle();
        let busy = self.initialized.is_none() || self.pending > 0;
        let rows: Vec<AnyElement> = rows()
            .iter()
            .enumerate()
            .filter(|(_, row)| row.option.is_available())
            .map(|(i, row)| {
                let option = row.option;
                let on = self.global.is_some_and(|g| option_enabled(&g, option));
                let edit = row.editable.map(|editable| {
                    let disabled = !self.can_edit(row, cx) || busy;
                    let tooltip: SharedString = self.edit_tooltip(row, cx).into();
                    div()
                        .id(("sync-edit-wrap", i))
                        .flex()
                        .tooltip_text(tooltip)
                        .child(
                            Button::new(("sync-edit", i))
                                .icon("edit")
                                .circular(true)
                                .kind(ButtonKind::Outlined(None))
                                .disabled(disabled)
                                .on_click(cx.listener(move |this, _, _, cx| this.edit(editable, cx))),
                        )
                });
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(24.))
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .line_height(px(28.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.contrast)
                                    .child(row.title.clone()),
                            )
                            .child(div().line_height(px(18.)).text_color(t.secondary).child(row.description.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(8.))
                            .children(edit)
                            .child(
                                Toggle::new(("global-sync", i), on)
                                    .disabled(!can_toggle)
                                    .on_click(cx.listener(move |this, _, window, cx| this.toggle(option, !on, window, cx))),
                            ),
                    )
                    .into_any_element()
            })
            .collect();
        div().flex().flex_col().gap(px(16.)).children(rows)
    }
}
