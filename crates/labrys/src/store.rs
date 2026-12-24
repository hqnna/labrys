//! App-wide state mirrored from theseus and kept current by its events.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use anyhow::Result;
use futures::StreamExt as _;
use gpui::{App, AppContext as _, Context, Entity, EventEmitter};
use theseus::cache;
use theseus::event::{AppEvent, LoadingPayload, ProcessPayloadType};
use theseus::install::InstallJobSnapshot;
use theseus::prelude::*;

use crate::backend;

pub enum StoreEvent {
    MinimizeWindow,
    FocusWindow,
    Warning(String),
    Command(CommandPayload),
}

#[derive(Default)]
pub struct Store {
    pub ready: bool,
    pub init_error: Option<String>,
    /// `theseus::error_code` of the startup failure, e.g. `directory_move_failed`.
    pub init_error_code: Option<&'static str>,
    pub instances: Vec<InstanceMetadata>,
    pub processes: Vec<ProcessMetadata>,
    pub settings: Option<Settings>,
    pub mc_accounts: Vec<Credentials>,
    pub modrinth: Option<ModrinthCredentials>,
    pub mr_accounts: Vec<ModrinthCredentials>,
    /// Profiles of the stored Modrinth accounts, by user ID.
    pub mr_users: HashMap<String, User>,
    /// The active Minecraft account's equipped skin: its texture key and rendered head, if any.
    pub equipped_head: Option<(uuid::Uuid, Arc<str>, Option<std::path::PathBuf>)>,
    pub onboarding: Option<OnboardingChecklist>,
    pub loading: HashMap<String, LoadingPayload>,
    pub jobs: HashMap<String, Arc<InstallJobSnapshot>>,
    pub offline: bool,
    /// Bumped by `Friend` events: friend requests (the list changed) and status updates.
    pub friend_requests_seen: u64,
    /// Bumped on `GameOptionLocalesUpdated`, so the game settings editor reloads mod labels.
    pub game_option_locales_seen: u64,
    pub friend_statuses_seen: u64,
}

impl EventEmitter<StoreEvent> for Store {}

impl Store {
    pub fn init(
        init: impl Future<Output = Result<()>> + 'static,
        mut events: tokio::sync::broadcast::Receiver<AppEvent>,
        cx: &mut App,
    ) -> Entity<Self> {
        let store = cx.new(|_| Self::default());

        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        backend::runtime().spawn(async move {
            loop {
                match events.recv().await {
                    Ok(event) => {
                        if tx.unbounded_send(event).is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        tracing::warn!("UI dropped {n} backend events");
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        let weak = store.downgrade();
        cx.spawn(async move |cx| {
            while let Some(event) = rx.next().await {
                if weak.update(cx, |store, cx| store.handle_event(event, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        store.update(cx, |_, cx| {
            cx.spawn(async move |this, cx| {
                let result = init.await;
                this.update(cx, |store, cx| {
                    match result {
                        Ok(()) => {
                            store.ready = true;
                            store.refresh_all(cx);
                        }
                        Err(error) => {
                            store.init_error_code = Some(theseus::error_code(&error));
                            store.init_error = Some(format!("{error:#}"));
                        }
                    }
                    cx.notify();
                })
            })
            .detach();
        });
        store
    }

    pub fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.refresh_instances(cx);
        self.refresh_processes(cx);
        self.refresh_settings(cx);
        self.refresh_accounts(cx);
        self.load(
            onboarding_checklist::get(),
            |store, checklist| store.onboarding = Some(checklist),
            cx,
        );
        self.load(
            install::list_jobs(true),
            |store, jobs| {
                store.jobs = jobs.into_iter().map(|job| (job.job_id.clone(), Arc::new(job))).collect();
            },
            cx,
        );
    }

    /// Runs `fut` on the backend and applies its result with `apply`. Failures show an
    /// error toast (`handleError`).
    pub fn load<T: Send + 'static>(
        &mut self,
        fut: impl Future<Output = Result<T>> + Send + 'static,
        apply: impl FnOnce(&mut Self, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.load_with(fut, apply, false, cx);
    }

    /// Like [`Store::load`], but failures open the error modal (`handleSevereError`).
    fn load_with<T: Send + 'static>(
        &mut self,
        fut: impl Future<Output = Result<T>> + Send + 'static,
        apply: impl FnOnce(&mut Self, T) + 'static,
        severe: bool,
        cx: &mut Context<Self>,
    ) {
        let task = backend::run(fut);
        cx.spawn(async move |this, cx| match task.await {
            Ok(value) => {
                let _ = this.update(cx, |store, cx| {
                    apply(store, value);
                    cx.notify();
                });
            }
            Err(error) => {
                let _ = this.update(cx, |_, cx| {
                    if severe {
                        crate::ui::handle_severe_error(&error, cx);
                    } else {
                        crate::ui::notify_error(cx, &error);
                    }
                });
            }
        })
        .detach();
    }

    pub fn refresh_instances(&mut self, cx: &mut Context<Self>) {
        self.load(instance::list(), |store, list| store.instances = list, cx);
    }

    pub fn refresh_processes(&mut self, cx: &mut Context<Self>) {
        self.load(process::get_all(), |store, list| store.processes = list, cx);
    }

    pub fn refresh_settings(&mut self, cx: &mut Context<Self>) {
        // Settings are read during the original's `setupApp`, whose failures are severe.
        self.load_with(settings::get(), |store, s| store.settings = Some(s), true, cx);
    }

    pub fn refresh_accounts(&mut self, cx: &mut Context<Self>) {
        self.load(
            async {
                let mut users = minecraft_auth::users().await?;
                users.sort_by_key(|user| user.offline_profile.name.to_lowercase());
                let modrinth = mr_auth::get_credentials().await?;
                let mr_accounts = mr_auth::get_all().await?;
                let ids: Vec<&str> = mr_accounts.iter().map(|creds| creds.user_id.as_str()).collect();
                let mr_users = cache::get_user_many(&ids, None).await.unwrap_or_else(|error| {
                    tracing::warn!("Failed to load Modrinth account profiles: {error:#}");
                    Vec::new()
                });
                Ok((users, modrinth, mr_accounts, mr_users))
            },
            |store, (users, modrinth, mr_accounts, mr_users)| {
                store.mc_accounts = users;
                store.modrinth = modrinth;
                store.mr_accounts = mr_accounts;
                store.mr_users = mr_users.into_iter().map(|user| (user.id.clone(), user)).collect();
            },
            cx,
        );
        self.load(
            async {
                let Some(account) = minecraft_auth::get_default_user().await? else { return Ok(None) };
                let skins = theseus::minecraft_skins::get_available_skins().await?;
                let Some(skin) = skins.into_iter().find(|skin| skin.is_equipped) else { return Ok(None) };
                let head = theseus::minecraft_skins::render_skin_head(&skin).await.ok();
                Ok(Some((account, skin.texture_key.clone(), head)))
            },
            |store, head| store.equipped_head = head,
            cx,
        );
    }

    pub fn active_account(&self) -> Option<&Credentials> {
        self.mc_accounts.iter().find(|c| c.active).or(self.mc_accounts.first())
    }

    /// The signed-in Modrinth user's profile, once loaded.
    pub fn modrinth_user(&self) -> Option<&User> {
        self.modrinth.as_ref().and_then(|creds| self.mr_users.get(&creds.user_id))
    }

    pub fn instance(&self, id: &str) -> Option<&InstanceMetadata> {
        self.instances.iter().find(|i| i.instance.id == id)
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.processes.iter().any(|p| p.instance_id == id)
    }

    /// The install job currently working on an instance, if any.
    pub fn active_job(&self, instance_id: &str) -> Option<&Arc<InstallJobSnapshot>> {
        self.jobs.values().find(|job| {
            job.instance_id.as_deref() == Some(instance_id) && job.finished.is_none()
        })
    }

    fn handle_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::Loading(payload) => {
                if payload.fraction.is_none() {
                    self.loading.remove(&payload.loader_uuid);
                } else {
                    self.loading.insert(payload.loader_uuid.clone(), payload);
                }
            }
            AppEvent::Process(payload) => {
                if matches!(payload.event, ProcessPayloadType::Finished) {
                    self.refresh_instances(cx);
                }
                self.refresh_processes(cx);
            }
            AppEvent::Instance(_) | AppEvent::InstanceGroupsChanged(_) => self.refresh_instances(cx),
            AppEvent::OnboardingChecklist(checklist) => self.onboarding = Some(checklist),
            AppEvent::InstallJob(job) => {
                let finished = job.finished.is_some();
                self.jobs.insert(job.job_id.clone(), job);
                if finished {
                    self.refresh_instances(cx);
                }
            }
            AppEvent::Command(command) => cx.emit(StoreEvent::Command(command)),
            AppEvent::Warning(warning) => cx.emit(StoreEvent::Warning(warning.message)),
            AppEvent::MinimizeWindow => cx.emit(StoreEvent::MinimizeWindow),
            AppEvent::FocusWindow => cx.emit(StoreEvent::FocusWindow),
            AppEvent::Friend(theseus::event::FriendPayload::FriendRequest { .. }) => self.friend_requests_seen += 1,
            AppEvent::Friend(_) => self.friend_statuses_seen += 1,
            AppEvent::Notification(payload) => cx.defer(move |cx| crate::pages::shared::notifications::handle(&payload, cx)),
            AppEvent::Log(_) => {}
            AppEvent::GameOptionLocalesUpdated => self.game_option_locales_seen += 1,
        }
        cx.notify();
    }
}
