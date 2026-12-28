//! Port of `components/ui/download-manager/*`: the title bar's task pill and its "Tasks" panel,
//! fed by the install jobs in [`Store::jobs`].

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Anchor, Animation, AnimationExt as _, App, AppContext as _, Bounds, ClipboardItem, Context, Entity, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Transformation, Window, anchored, canvas, deferred, div, percentage, point,
    prelude::FluentBuilder as _, px, relative,
};
use theseus::install::{
    InstallJavaStep, InstallJobKind, InstallJobSnapshot, InstallJobStatus, InstallPhaseDetails, InstallPhaseId,
    InstallProgress,
};

use crate::router::{InstanceTab, Route};
use crate::store::Store;
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    self, Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, ProgressBar, TooltipExt as _, icon_sized,
    notify_error,
};

thread_local! {
    static BAR_BOUNDS: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
}

struct Sample {
    phase: InstallPhaseId,
    current: u64,
    total: u64,
    at: Instant,
    rate: Option<f64>,
}

/// `SharedInstancePublishTask` (`shared-instance-publishes.ts`): a "Push update" upload.
struct PublishTask {
    id: String,
    instance_id: String,
    name: String,
    icon: Option<String>,
    status: InstallJobStatus,
    uploaded: u64,
    total: u64,
    rate: f64,
    samples: Vec<(Instant, u64)>,
    created: String,
    finished: Option<String>,
    error: Option<String>,
    details: Option<String>,
}

/// An install job or a publish task, as one row of the download manager.
#[derive(Clone, Copy)]
enum Entry<'a> {
    Job(&'a Arc<InstallJobSnapshot>),
    Publish(&'a PublishTask),
}

impl<'a> Entry<'a> {
    fn id(self) -> &'a str {
        match self {
            Entry::Job(job) => &job.job_id,
            Entry::Publish(task) => &task.id,
        }
    }

    fn status(self) -> InstallJobStatus {
        match self {
            Entry::Job(job) => job.status,
            Entry::Publish(task) => task.status,
        }
    }

    fn created(self) -> &'a str {
        match self {
            Entry::Job(job) => &job.created,
            Entry::Publish(task) => &task.created,
        }
    }

    fn finished_at(self) -> &'a str {
        match self {
            Entry::Job(job) => finished_at(job),
            Entry::Publish(task) => task.finished.as_deref().unwrap_or(&task.created),
        }
    }

    fn paused(self) -> bool {
        matches!(self, Entry::Job(job) if job.paused)
    }
}

/// Reports a "Push update" upload to the download manager (`trackSharedInstancePublish`).
pub struct PublishHandle {
    tracker: gpui::WeakEntity<DownloadTracker>,
    id: String,
}

/// Starts a publish task for `instance_id`, shown as "Preparing update…" until bytes are reported.
pub fn track_publish(instance_id: &str, cx: &mut App) -> PublishHandle {
    let id = format!("shared-instance-publish-{}", uuid::Uuid::new_v4());
    let tracker = cx.try_global::<super::ShellHandle>().and_then(|h| h.0.upgrade()).map(|s| s.read(cx).downloads.clone());
    let Some(tracker) = tracker else { return PublishHandle { tracker: gpui::WeakEntity::new_invalid(), id } };
    let (name, icon) = super::store(cx)
        .read(cx)
        .instance(instance_id)
        .map(|m| (m.instance.name.clone(), m.instance.icon_path.clone()))
        .unwrap_or_default();
    let task = PublishTask {
        id: id.clone(),
        instance_id: instance_id.to_string(),
        name,
        icon,
        status: InstallJobStatus::Running,
        uploaded: 0,
        total: 0,
        rate: 0.,
        samples: Vec::new(),
        created: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        finished: None,
        error: None,
        details: None,
    };
    tracker.update(cx, |this, cx| {
        this.publishes.push(task);
        this.reconcile(None, cx);
        cx.notify();
    });
    PublishHandle { tracker: tracker.downgrade(), id }
}

/// The download manager, for observing publish progress.
pub fn tracker(cx: &App) -> Option<Entity<DownloadTracker>> {
    cx.try_global::<super::ShellHandle>().and_then(|h| h.0.upgrade()).map(|s| s.read(cx).downloads.clone())
}

/// `findRunningSharedInstancePublish`: the running "Push update" for `instance_id`, as
/// (uploaded, total) bytes.
pub fn running_publish(instance_id: &str, cx: &App) -> Option<(u64, u64)> {
    let tracker = tracker(cx)?;
    tracker
        .read(cx)
        .publishes
        .iter()
        .find(|t| t.instance_id == instance_id && t.status == InstallJobStatus::Running)
        .map(|t| (t.uploaded, t.total))
}

impl PublishHandle {
    fn with(&self, cx: &mut App, f: impl FnOnce(&mut PublishTask)) {
        let _ = self.tracker.update(cx, |this, cx| {
            let Some(task) = this.publishes.iter_mut().find(|t| t.id == self.id) else { return };
            let was_running = task.status == InstallJobStatus::Running;
            f(task);
            let finished = was_running && task.status != InstallJobStatus::Running;
            this.reconcile(finished.then(|| self.id.clone()), cx);
            cx.notify();
        });
    }

    /// `update`: rate over a 5s window of samples.
    pub fn update(&self, uploaded: u64, total: u64, cx: &mut App) {
        self.with(cx, |task| {
            if task.status != InstallJobStatus::Running {
                return;
            }
            let now = Instant::now();
            task.samples.push((now, uploaded));
            while task.samples.len() > 2 && now.duration_since(task.samples[1].0) >= Duration::from_secs(5) {
                task.samples.remove(0);
            }
            let (oldest_at, oldest_bytes) = task.samples[0];
            let elapsed = now.duration_since(oldest_at).as_secs_f64();
            task.rate =
                if elapsed >= 1. { uploaded.saturating_sub(oldest_bytes) as f64 / elapsed } else { 0. };
            task.uploaded = uploaded;
            task.total = total;
        });
    }

    pub fn set_details(&self, details: String, cx: &mut App) {
        self.with(cx, |task| task.details = Some(details));
    }

    pub fn succeed(&self, cx: &mut App) {
        self.with(cx, |task| finish_publish(task, InstallJobStatus::Succeeded));
    }

    pub fn fail(&self, error: String, cx: &mut App) {
        self.with(cx, |task| {
            task.error = Some(error);
            finish_publish(task, InstallJobStatus::Failed);
        });
    }
}

fn finish_publish(task: &mut PublishTask, status: InstallJobStatus) {
    task.status = status;
    task.finished = Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    task.rate = 0.;
}

/// Rates, whole-job progress, and the bar's completion flash, derived from job snapshots.
pub struct DownloadTracker {
    store: Entity<Store>,
    publishes: Vec<PublishTask>,
    /// The last snapshot state handled per job, so repeated notifications are skipped.
    seen: HashMap<String, (String, InstallJobStatus, Option<(u64, Option<u64>)>)>,
    samples: HashMap<String, Sample>,
    progress: HashMap<String, (InstallJobStatus, f32)>,
    selected: Option<String>,
    completing: Option<String>,
    completion_gen: u64,
    collapsed: HashSet<&'static str>,
    copied: HashSet<String>,
    busy: HashSet<String>,
}

impl DownloadTracker {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this, _, cx| this.sync(cx)).detach();
        // Rates go stale after 5s without progress; re-check once a second while jobs run.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |this, cx| {
                    if !this.active(cx).is_empty() {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            store,
            publishes: Vec::new(),
            seen: HashMap::new(),
            samples: HashMap::new(),
            progress: HashMap::new(),
            selected: None,
            completing: None,
            completion_gen: 0,
            collapsed: HashSet::new(),
            copied: HashSet::new(),
            busy: HashSet::new(),
        }
    }

    fn jobs<'a>(&'a self, cx: &'a App) -> Vec<Entry<'a>> {
        self.store.read(cx).jobs.values().map(Entry::Job).chain(self.publishes.iter().map(Entry::Publish)).collect()
    }

    fn entry<'a>(&'a self, id: &str, cx: &'a App) -> Option<Entry<'a>> {
        self.jobs(cx).into_iter().find(|e| e.id() == id)
    }

    fn active<'a>(&'a self, cx: &'a App) -> Vec<Entry<'a>> {
        let mut jobs: Vec<_> = self
            .jobs(cx)
            .into_iter()
            .filter(|j| matches!(j.status(), InstallJobStatus::Queued | InstallJobStatus::Running))
            .collect();
        jobs.sort_by(|a, b| {
            (a.status() == InstallJobStatus::Queued)
                .cmp(&(b.status() == InstallJobStatus::Queued))
                .then_with(|| a.created().cmp(b.created()))
        });
        jobs
    }

    fn finished<'a>(&'a self, attention: bool, cx: &'a App) -> Vec<Entry<'a>> {
        let mut jobs: Vec<_> = self
            .jobs(cx)
            .into_iter()
            .filter(|j| {
                let failed = matches!(j.status(), InstallJobStatus::Failed | InstallJobStatus::Interrupted);
                let done = matches!(j.status(), InstallJobStatus::Succeeded | InstallJobStatus::Canceled);
                if attention { failed } else { done }
            })
            .collect();
        jobs.sort_by(|a, b| b.finished_at().cmp(a.finished_at()));
        jobs
    }

    /// `useDownloadBarState().reconcile` after a publish task changed; `finished` is the task that
    /// just left the running state.
    fn reconcile(&mut self, finished: Option<String>, cx: &mut Context<Self>) {
        if let Some(id) = finished
            && self.selected.as_deref() == Some(id.as_str())
            && self.entry(&id, cx).is_some_and(|e| e.status() == InstallJobStatus::Succeeded)
        {
            self.show_completion(id, cx);
            return;
        }
        if self.completing.is_none() {
            self.sync_selection(cx);
        }
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        let jobs: Vec<Arc<InstallJobSnapshot>> = self.store.read(cx).jobs.values().cloned().collect();
        let now = Instant::now();
        let mut changed = false;
        for job in &jobs {
            let key = (job.modified.clone(), job.status, job.progress.as_ref().map(|p| (p.current, p.secondary.as_ref().map(|s| s.current))));
            if self.seen.get(&job.job_id) == Some(&key) {
                continue;
            }
            changed = true;
            self.seen.insert(job.job_id.clone(), key);
            let previous = self.progress.get(&job.job_id).map(|(status, _)| *status);
            self.update_transfer(job, now);
            self.update_progress(job);
            let was_running = matches!(previous, Some(InstallJobStatus::Running | InstallJobStatus::Queued));
            if was_running
                && job.status == InstallJobStatus::Succeeded
                && self.selected.as_deref() == Some(job.job_id.as_str())
            {
                self.show_completion(job.job_id.clone(), cx);
            }
        }
        let ids: HashSet<&String> = jobs.iter().map(|j| &j.job_id).collect();
        self.seen.retain(|id, _| ids.contains(id));
        self.samples.retain(|id, _| ids.contains(id));
        self.progress.retain(|id, _| ids.contains(id));
        if self.completing.as_ref().is_some_and(|id| !ids.contains(id) && !self.publishes.iter().any(|t| &t.id == id)) {
            self.completing = None;
        }
        if self.completing.is_none() {
            self.sync_selection(cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn show_completion(&mut self, id: String, cx: &mut Context<Self>) {
        self.completing = Some(id);
        self.completion_gen += 1;
        let generation = self.completion_gen;
        let delay = if self.active(cx).is_empty() { 1000 } else { 500 };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(delay)).await;
            let _ = this.update(cx, |this, cx| {
                if this.completion_gen == generation {
                    this.completing = None;
                    this.sync_selection(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn sync_selection(&mut self, cx: &mut Context<Self>) {
        let selected =
            self.active(cx).first().or(self.finished(true, cx).first()).map(|j| j.id().to_string());
        self.selected = selected;
    }

    /// `createDownloadTransferTracker().update`.
    fn update_transfer(&mut self, job: &InstallJobSnapshot, now: Instant) {
        let Some((current, total)) = download_progress(job) else {
            self.samples.remove(&job.job_id);
            return;
        };
        if total == 0 || current >= total {
            self.samples.remove(&job.job_id);
            return;
        }
        let fresh = Sample { phase: job.phase, current, total, at: now, rate: None };
        let Some(previous) = self.samples.get(&job.job_id) else {
            self.samples.insert(job.job_id.clone(), fresh);
            return;
        };
        if previous.phase != job.phase || previous.total != total || current < previous.current {
            self.samples.insert(job.job_id.clone(), fresh);
            return;
        }
        let elapsed = now.duration_since(previous.at).as_secs_f64();
        if current == previous.current || elapsed < 0.25 {
            return;
        }
        let rate = (current - previous.current) as f64 / elapsed;
        let rate = match previous.rate {
            Some(old) if elapsed < 5. => old * 0.6 + rate * 0.4,
            _ => rate,
        };
        self.samples.insert(job.job_id.clone(), Sample { rate: Some(rate), ..fresh });
    }

    /// `(rate, eta)` for a job, ignoring samples older than 5s.
    fn transfer(&self, id: &str) -> (Option<f64>, Option<f64>) {
        match self.samples.get(id) {
            Some(s) if s.at.elapsed() < Duration::from_secs(5) => {
                let eta = s.rate.map(|rate| (s.total - s.current) as f64 / rate);
                (s.rate, eta)
            }
            _ => (None, None),
        }
    }

    /// `createInstallJobProgressTracker().update`: weighted whole-job progress.
    fn update_progress(&mut self, job: &InstallJobSnapshot) {
        let previous = self.progress.get(&job.job_id).copied();
        let continuing = matches!(previous, Some((InstallJobStatus::Running | InstallJobStatus::Queued, _)));
        let mut progress = if continuing { previous.map_or(0., |p| p.1) } else { 0. };
        match job.status {
            InstallJobStatus::Queued => progress = 0.,
            InstallJobStatus::Succeeded => progress = 1.,
            InstallJobStatus::Running if job.phase != InstallPhaseId::RollingBack => {
                if job.phase != InstallPhaseId::DownloadingMinecraft || job.progress.is_some() {
                    let fraction = job
                        .progress
                        .as_ref()
                        .map(|p| match (&p.secondary, job.phase) {
                            (Some(s), InstallPhaseId::DownloadingContent) => fraction(s.current, s.total),
                            _ => fraction(p.current, p.total),
                        })
                        .unwrap_or(0.);
                    let mut completed = 0.;
                    for (phase, weight) in stages(job.kind) {
                        if *phase == job.phase {
                            progress = progress.max(((completed + weight * fraction) / 100.).min(0.99));
                            break;
                        }
                        completed += weight;
                    }
                }
            }
            _ => progress = previous.map_or(0., |p| p.1),
        }
        self.progress.insert(job.job_id.clone(), (job.status, progress));
    }

    fn overall(&self, entry: Entry) -> f32 {
        match entry {
            Entry::Job(job) => self.progress.get(&job.job_id).map_or(0., |p| p.1),
            Entry::Publish(task) if task.status == InstallJobStatus::Succeeded => 1.,
            Entry::Publish(task) => publish_progress(task),
        }
    }

    fn total_rate(&self, cx: &App) -> Option<f64> {
        let total: f64 = self
            .active(cx)
            .iter()
            .filter_map(|e| match e {
                Entry::Job(job) => self.transfer(&job.job_id).0,
                Entry::Publish(task) => Some(task.rate),
            })
            .sum();
        (total > 0.).then_some(total)
    }

    fn run_action(
        &mut self,
        id: String,
        action: impl Future<Output = anyhow::Result<Option<InstallJobSnapshot>>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.busy.insert(id.clone()) {
            return;
        }
        cx.notify();
        let task = crate::backend::run(action);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy.remove(&id);
                match result {
                    Ok(Some(job)) => this.store.update(cx, |store, cx| {
                        store.jobs.insert(job.job_id.clone(), Arc::new(job));
                        cx.notify();
                    }),
                    Ok(None) => this.store.update(cx, |store, cx| {
                        store.jobs.remove(&id);
                        cx.notify();
                    }),
                    Err(error) => notify_error(cx, &error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn job_action(&mut self, id: &str, action: JobAction, cx: &mut Context<Self>) {
        if let Some(index) = self.publishes.iter().position(|t| t.id == id) {
            if matches!(action, JobAction::Dismiss) && self.publishes[index].status != InstallJobStatus::Running {
                self.publishes.remove(index);
                self.reconcile(None, cx);
                cx.notify();
            }
            return;
        }
        let Ok(uuid) = uuid::Uuid::parse_str(id) else { return };
        let fut = async move {
            use theseus::install;
            Ok(match action {
                JobAction::Pause => Some(install::pause_job(uuid).await?),
                JobAction::Resume => Some(install::resume_job(uuid).await?),
                JobAction::Cancel => Some(install::cancel_job(uuid).await?),
                JobAction::Retry => Some(install::retry_job(uuid).await?),
                JobAction::Dismiss => {
                    install::dismiss_job(uuid).await?;
                    None
                }
            })
        };
        self.run_action(id.to_string(), fut, cx);
    }

    /// "Inspect details": copies the job's support details. The original uploads them to a
    /// paste site and opens it; Labrys only copies them.
    fn copy_details(&mut self, id: String, cx: &mut Context<Self>) {
        let publish = self
            .publishes
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.details.clone().or(t.error.clone()).unwrap_or_default());
        let task = match publish {
            Some(details) => gpui::Task::ready(Ok(details)),
            None => {
                let Ok(uuid) = uuid::Uuid::parse_str(&id) else { return };
                let fut = crate::backend::run(async move { theseus::install::job_support_details(uuid).await });
                cx.background_spawn(async move { fut.await.map(|d| d.details) })
            }
        };
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(details) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(details));
                    this.copied.insert(id.clone());
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_millis(1500)).await;
                        let _ = this.update(cx, |this, cx| {
                            this.copied.remove(&id);
                            cx.notify();
                        });
                    })
                    .detach();
                }
                Err(error) => notify_error(cx, &error),
            });
        })
        .detach();
    }
}

#[derive(Clone, Copy)]
enum JobAction {
    Pause,
    Resume,
    Cancel,
    Retry,
    Dismiss,
}

fn fraction(current: u64, total: u64) -> f32 {
    if total == 0 { 0. } else { (current as f32 / total as f32).clamp(0., 1.) }
}

fn publish_progress(task: &PublishTask) -> f32 {
    if task.total > 0 { (task.uploaded as f32 / task.total as f32).min(0.99) } else { 0. }
}

/// `useFormatBytes`: bytes, then KiB/MiB/… with up to two decimals.
fn format_bytes(bytes: u64) -> String {
    crate::i18n::format_bytes(bytes, 2)
}

fn finished_at(job: &InstallJobSnapshot) -> &str {
    job.finished.as_deref().unwrap_or(&job.modified)
}

fn stages(kind: InstallJobKind) -> &'static [(InstallPhaseId, f32)] {
    use InstallPhaseId::*;
    const INSTANCE: &[(InstallPhaseId, f32)] = &[
        (PreparingInstance, 2.),
        (ResolvingMinecraft, 3.),
        (ResolvingLoader, 3.),
        (PreparingJava, 12.),
        (DownloadingMinecraft, 70.),
        (RunningLoaderProcessors, 8.),
        (Finalizing, 2.),
    ];
    const PACK: &[(InstallPhaseId, f32)] = &[
        (PreparingInstance, 1.),
        (ResolvingPack, 1.),
        (DownloadingPackFile, 5.),
        (ReadingPackManifest, 1.),
        (DownloadingContent, 60.),
        (ExtractingOverrides, 7.),
        (ResolvingMinecraft, 1.),
        (ResolvingLoader, 1.),
        (PreparingJava, 5.),
        (DownloadingMinecraft, 14.),
        (RunningLoaderProcessors, 3.),
        (Finalizing, 1.),
    ];
    const COPY: &[(InstallPhaseId, f32)] = &[
        (PreparingInstance, 35.),
        (ResolvingMinecraft, 2.),
        (ResolvingLoader, 2.),
        (PreparingJava, 8.),
        (DownloadingMinecraft, 45.),
        (RunningLoaderProcessors, 7.),
        (Finalizing, 1.),
    ];
    const BULK: &[(InstallPhaseId, f32)] =
        &[(PreparingInstance, 2.), (ResolvingPack, 3.), (DownloadingContent, 90.), (Finalizing, 5.)];
    match kind {
        InstallJobKind::CreateInstance | InstallJobKind::InstallExistingInstance => INSTANCE,
        InstallJobKind::CreateModpackInstance
        | InstallJobKind::CreateSharedInstance
        | InstallJobKind::InstallPackToExistingInstance
        | InstallJobKind::UpdateSharedInstance => PACK,
        InstallJobKind::ImportInstance | InstallJobKind::DuplicateInstance => COPY,
        InstallJobKind::BulkUpdateContent => BULK,
    }
}

/// The byte counter a job is downloading with, if any (`getDownloadProgress`).
fn download_progress(job: &InstallJobSnapshot) -> Option<(u64, u64)> {
    if job.status != InstallJobStatus::Running || job.paused || job.canceling {
        return None;
    }
    let progress = job.progress.as_ref()?;
    match job.phase {
        InstallPhaseId::DownloadingContent => progress.secondary.as_ref().map(|s| (s.current, s.total)),
        InstallPhaseId::DownloadingPackFile | InstallPhaseId::DownloadingMinecraft => {
            Some((progress.current, progress.total))
        }
        InstallPhaseId::PreparingJava
            if matches!(job.details, InstallPhaseDetails::Java { step: InstallJavaStep::Downloading, .. }) =>
        {
            Some((progress.current, progress.total))
        }
        _ => None,
    }
}

fn effective_progress(job: &InstallJobSnapshot) -> Option<(u64, u64)> {
    let progress: &InstallProgress = job.progress.as_ref()?;
    match (&progress.secondary, job.phase) {
        (Some(s), InstallPhaseId::DownloadingContent) => Some((s.current, s.total)),
        _ => Some((progress.current, progress.total)),
    }
}

fn job_title(job: &InstallJobSnapshot, store: &Store) -> String {
    if let Some(display) = &job.display {
        return display.title.clone();
    }
    match &job.details {
        InstallPhaseDetails::Instance { name } => return name.clone(),
        InstallPhaseDetails::Modpack { title: Some(title), .. } => return title.clone(),
        _ => {}
    }
    job.instance_id
        .as_deref()
        .and_then(|id| store.instance(id))
        .map(|i| i.instance.name.clone())
        .unwrap_or_else(|| fl!("app-action-bar-install-unknown-instance").into())
}

fn job_icon(job: &InstallJobSnapshot, store: &Store) -> Option<AvatarSource> {
    if let Some(icon) = job.display.as_ref().and_then(|d| d.icon.as_deref()) {
        return Some(AvatarSource::from_icon(Some(icon)));
    }
    let meta = store.instance(job.instance_id.as_deref()?)?;
    meta.instance.icon_path.as_deref().map(|p| AvatarSource::from_icon(Some(p)))
}

fn task_type(job: &InstallJobSnapshot) -> String {
    match job.kind {
        InstallJobKind::CreateInstance => fl!("instances-content-install-new-tab").into(),
        InstallJobKind::BulkUpdateContent => {
            fl!("app-download-manager-bulk-update-content", count = job.content_count.unwrap_or(0))
        }
        InstallJobKind::CreateModpackInstance => fl!("app-download-manager-modpack").into(),
        InstallJobKind::CreateSharedInstance => fl!("app-download-manager-shared-instance").into(),
        InstallJobKind::ImportInstance => fl!("app-download-manager-imported-instance").into(),
        InstallJobKind::DuplicateInstance => fl!("app-download-manager-duplicated-instance").into(),
        InstallJobKind::InstallExistingInstance => fl!("app-download-manager-instance-installation").into(),
        InstallJobKind::InstallPackToExistingInstance => fl!("app-download-manager-modpack-installation").into(),
        InstallJobKind::UpdateSharedInstance => fl!("app-download-manager-shared-instance-update").into(),
    }
}

fn phase_text(phase: InstallPhaseId) -> String {
    use InstallPhaseId::*;
    match phase {
        PreparingInstance => fl!("app-install-phase-preparing_instance"),
        ResolvingPack => fl!("app-install-phase-resolving_pack"),
        DownloadingPackFile => fl!("app-install-phase-downloading_pack_file"),
        ReadingPackManifest => fl!("app-install-phase-reading_pack_manifest"),
        DownloadingContent => fl!("app-install-phase-downloading_content"),
        ExtractingOverrides => fl!("app-install-phase-extracting_overrides"),
        ResolvingMinecraft => fl!("app-install-phase-resolving_minecraft"),
        ResolvingLoader => fl!("app-install-phase-resolving_loader"),
        PreparingJava => fl!("app-install-phase-preparing_java"),
        DownloadingMinecraft => fl!("app-install-phase-downloading_minecraft"),
        RunningLoaderProcessors => fl!("app-install-phase-running_loader_processors"),
        Finalizing => fl!("app-install-phase-finalizing"),
        RollingBack => fl!("app-install-phase-rolling_back"),
    }
}

fn job_text(job: &InstallJobSnapshot) -> String {
    match job.status {
        InstallJobStatus::Succeeded => return task_type(job),
        InstallJobStatus::Canceled => return fl!("app-action-bar-install-summary-canceled").into(),
        InstallJobStatus::Failed | InstallJobStatus::Interrupted => return failure_summary(job).into(),
        _ => {}
    }
    if job.canceling {
        return fl!("app-download-manager-canceling").into();
    }
    if job.paused {
        return fl!("app-download-manager-paused").into();
    }
    if let (InstallPhaseId::PreparingJava, InstallPhaseDetails::Java { major_version, step }) =
        (job.phase, &job.details)
    {
        let version = *major_version;
        return match step {
            InstallJavaStep::Resolving => fl!("app-install-phase-preparing_java-resolving", version = version),
            InstallJavaStep::FetchingMetadata => fl!("app-install-phase-preparing_java-fetching-metadata", version = version),
            InstallJavaStep::Downloading => fl!("app-install-phase-preparing_java-downloading", version = version),
            InstallJavaStep::Extracting => fl!("app-install-phase-preparing_java-extracting", version = version),
            InstallJavaStep::Validating => fl!("app-install-phase-preparing_java-validating", version = version),
        };
    }
    if job.kind == InstallJobKind::UpdateSharedInstance && job.phase == InstallPhaseId::DownloadingContent {
        return fl!("app-action-bar-install-updating-shared-content").into();
    }
    phase_text(job.phase).into()
}

fn failure_summary(job: &InstallJobSnapshot) -> String {
    use InstallPhaseId::*;
    let code = job.error.as_ref().map(|e| e.code.as_str());
    let phase = job.error.as_ref().and_then(|e| e.phase).unwrap_or(job.phase);
    if code == Some("app_closed") || (job.status == InstallJobStatus::Interrupted && code == Some("interrupted")) {
        return fl!("app-action-bar-install-summary-app-closing");
    }
    if job.rollback_error.is_some() || code == Some("rollback_error") {
        return fl!("app-action-bar-install-summary-cleanup-incomplete");
    }
    match code {
        Some("canceled") => return fl!("app-action-bar-install-summary-canceled"),
        Some("permission_denied") => return fl!("app-action-bar-install-summary-no-write-permission"),
        Some("network_error") if phase == DownloadingPackFile => return fl!("app-action-bar-install-summary-pack-download-failed"),
        Some("network_error") => return fl!("app-action-bar-install-summary-download-failed"),
        Some("pack_error") if phase == DownloadingPackFile => return fl!("app-action-bar-install-summary-pack-download-failed"),
        Some("pack_error") => return fl!("app-action-bar-install-summary-invalid-modpack"),
        Some("api_error") => return fl!("app-action-bar-install-summary-modrinth-unreachable"),
        Some("archive_error") => return fl!("app-action-bar-install-summary-bad-modpack-file"),
        Some("parse_error") => return fl!("app-action-bar-install-summary-invalid-modpack"),
        Some("content_error") => return fl!("app-action-bar-install-summary-invalid-modpack-files"),
        Some("hash_error") => return fl!("app-action-bar-install-summary-corrupt-download"),
        Some("filesystem_error") => return fl!("app-action-bar-install-summary-could-not-save-files"),
        Some("path_error") => return fl!("app-action-bar-install-summary-invalid-file-path"),
        Some("instance_error") => return fl!("app-action-bar-install-summary-instance-error"),
        Some("java_error") => return fl!("app-action-bar-install-summary-java-setup-failed"),
        Some("loader_error" | "processor_error") => return fl!("app-action-bar-install-summary-loader-setup-failed"),
        Some("database_error") => return fl!("app-action-bar-install-summary-local-data-error"),
        _ => {}
    }
    match phase {
        DownloadingPackFile => fl!("app-action-bar-install-summary-pack-download-failed"),
        ResolvingPack | ReadingPackManifest => fl!("app-action-bar-install-summary-invalid-modpack"),
        DownloadingContent => fl!("app-action-bar-install-summary-content-download-failed"),
        ExtractingOverrides => fl!("app-action-bar-install-summary-could-not-save-files"),
        ResolvingMinecraft | DownloadingMinecraft => fl!("app-action-bar-install-summary-minecraft-setup-failed"),
        ResolvingLoader | RunningLoaderProcessors => fl!("app-action-bar-install-summary-loader-setup-failed"),
        PreparingJava => fl!("app-action-bar-install-summary-java-setup-failed"),
        PreparingInstance => fl!("app-action-bar-install-summary-instance-error"),
        RollingBack => fl!("app-action-bar-install-summary-cleanup-incomplete"),
        Finalizing => fl!("app-action-bar-install-summary-unexpected-error"),
    }
}

/// byte, kilobyte, megabyte, gigabyte, terabyte (`labrys-unit-*`).
const BYTE_UNITS: usize = 5;

fn unit_index(bytes: f64) -> usize {
    ((bytes.max(1.).log10() / 3.).floor() as usize).min(BYTE_UNITS - 1)
}

fn trim(value: f64) -> String {
    crate::i18n::format_number((value * 10.).round() / 10.)
}

fn progress_label(job: &InstallJobSnapshot) -> String {
    let Some((current, total)) = effective_progress(job) else { return String::new() };
    if total == 0 {
        return String::new();
    }
    let current = current.min(total);
    let bytes = match job.phase {
        InstallPhaseId::PreparingJava => {
            matches!(job.details, InstallPhaseDetails::Java { step: InstallJavaStep::Downloading, .. })
        }
        InstallPhaseId::DownloadingContent => job.progress.as_ref().is_some_and(|p| p.secondary.is_some()),
        InstallPhaseId::DownloadingPackFile
        | InstallPhaseId::ExtractingOverrides
        | InstallPhaseId::DownloadingMinecraft => true,
        _ => false,
    };
    let count = matches!(job.phase, InstallPhaseId::DownloadingContent | InstallPhaseId::RunningLoaderProcessors);
    if bytes {
        let unit = unit_index(total as f64);
        let div = 1000f64.powi(unit as i32);
        let total_scaled = (total as f64 / div * 10.).round() / 10.;
        let total = match unit {
            0 => fl!("labrys-unit-byte", value = total_scaled),
            1 => fl!("labrys-unit-kilobyte", value = total_scaled),
            2 => fl!("labrys-unit-megabyte", value = total_scaled),
            3 => fl!("labrys-unit-gigabyte", value = total_scaled),
            _ => fl!("labrys-unit-terabyte", value = total_scaled),
        };
        format!("{} / {total}", trim(current as f64 / div))
    } else if count {
        format!("{} / {}", crate::i18n::format_number(current as f64), crate::i18n::format_number(total as f64))
    } else {
        crate::i18n::format_percent(f64::from(fraction(current, total)))
    }
}

/// Three significant digits, like `Intl.NumberFormat` with `megabyte-per-second`.
fn format_rate(rate: Option<f64>) -> String {
    let Some(rate) = rate.filter(|r| *r > 0.) else { return String::new() };
    let digits = rate.log10().floor() as i32;
    let rounded = {
        let scale = 10f64.powi(2 - digits);
        (rate * scale).round() / scale
    };
    let unit = unit_index(rounded);
    let value = rounded / 1000f64.powi(unit as i32);
    let decimals = (2 - value.log10().floor() as i32).max(0) as usize;
    let value = crate::i18n::format_number_fixed(value, decimals as u8);
    match unit {
        0 => fl!("labrys-unit-byte-per-second", value = value),
        1 => fl!("labrys-unit-kilobyte-per-second", value = value),
        2 => fl!("labrys-unit-megabyte-per-second", value = value),
        3 => fl!("labrys-unit-gigabyte-per-second", value = value),
        _ => fl!("labrys-unit-terabyte-per-second", value = value),
    }
}

fn format_eta(seconds: Option<f64>) -> String {
    let Some(s) = seconds.filter(|s| *s > 0.) else { return String::new() };
    use crate::i18n::{DurationUnit, format_duration_narrow};
    if s < 60. {
        format_duration_narrow(s.ceil() as u64, DurationUnit::Second)
    } else if s < 3600. {
        format_duration_narrow((s / 60.).ceil() as u64, DurationUnit::Minute)
    } else {
        format_duration_narrow((s / 3600.).ceil() as u64, DurationUnit::Hour)
    }
}

/// `useRelativeTime({ style: 'narrow' })`: "1s ago", "5m ago".
fn narrow_ago(rfc3339: &str) -> String {
    let Ok(time) = chrono::DateTime::parse_from_rfc3339(rfc3339) else { return String::new() };
    crate::i18n::relative_time(time.with_timezone(&chrono::Utc), true)
}

fn spinning(id: impl Into<gpui::ElementId>, icon: &str, size: Pixels, color: gpui::Hsla) -> impl IntoElement {
    icon_sized(icon, size, color).with_animation(id, Animation::new(Duration::from_secs(1)).repeat(), |svg, d| {
        svg.with_transformation(Transformation::rotate(percentage(d)))
    })
}

fn count_badge(count: usize, t: &Theme, height: Pixels, text: Pixels) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(height)
        .min_w(height)
        .px(px(4.))
        .rounded_full()
        .border_1()
        .border_color(t.brand)
        .bg(t.green_highlight)
        .text_size(text)
        .line_height(px(16.))
        .font_weight(if text > px(12.) { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
        .text_color(t.brand)
        .child(count.to_string())
}

/// The title-bar pill (`download-manager-bar.vue`). Hidden until there's a job to show.
pub fn bar(tracker: &Entity<DownloadTracker>, cx: &mut App) -> Option<gpui::AnyElement> {
    let t = cx.theme().clone();
    let this = tracker.read(cx);
    let store = this.store.read(cx);
    let active = this.active(cx);
    let attention = !this.finished(true, cx).is_empty();
    let has_completed = !this.finished(false, cx).is_empty();
    let shown = ui::overlay(cx).read(cx).popover_open() && PANEL_OPEN.get();
    let selected = this.completing.as_ref().or(this.selected.as_ref()).and_then(|id| this.entry(id, cx));
    if !shown && selected.is_none() && active.is_empty() && !attention && !has_completed {
        return None;
    }
    let completing = this.completing.is_some();
    let failed = selected
        .is_some_and(|j| matches!(j.status(), InstallJobStatus::Failed | InstallJobStatus::Interrupted));
    let highlighted = completing || failed;
    let border = if completing {
        t.brand
    } else if failed {
        t.orange
    } else {
        t.surface_5
    };
    let fill_color = if completing {
        t.green_highlight
    } else if failed {
        t.orange_highlight
    } else {
        t.surface_4
    };
    let progress = if active.is_empty() {
        0.
    } else {
        active.iter().map(|j| this.overall(*j)).sum::<f32>() / active.len() as f32
    };
    let rate = if completing || active.is_empty() { String::new() } else { format_rate(this.total_rate(cx)) };
    let idle = selected.is_none() && active.is_empty() && !attention;
    let active_count = active.len();
    let title = selected.map(|j| match j {
        Entry::Job(job) => job_title(job, store),
        Entry::Publish(task) => task.name.clone(),
    });
    let paused = selected.is_some_and(|j| j.paused());

    let tracker_for_click = tracker.clone();
    let track = canvas(|bounds, _, _| BAR_BOUNDS.set(Some(bounds)), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full();

    let mut el = div()
        .id("download-manager-bar")
        .group("download-manager-bar")
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .overflow_hidden()
        .border_1()
        .border_color(border)
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.base)
        .cursor_pointer()
        .tooltip_text(fl!("app-download-manager-title"))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, _, cx| toggle_panel(&tracker_for_click, cx))
        .child(track);
    if !highlighted {
        el = el.hover(|s| s.bg(t.surface_4));
    }
    if idle {
        return Some(
            el.size(px(34.))
                .rounded_full()
                .justify_center()
                .child(icon_sized("download", px(16.), t.base))
                .into_any_element(),
        );
    }

    // GPUI clips children to a rectangle, so the fill rounds its own corners to the bar's inner
    // radius, and its right corners only once it reaches the bar's rounded end.
    let fraction = if highlighted { 1. } else { progress.clamp(0., 1.) };
    let inner_radius = px(11.);
    let right_radius = BAR_BOUNDS
        .get()
        .map(|b| {
            let inner = b.size.width - px(2.);
            (inner_radius - (inner - inner * fraction)).max(px(0.))
        })
        .unwrap_or(if fraction >= 1. { inner_radius } else { px(0.) });
    el = el.h(px(32.)).rounded(px(12.)).max_w(px(384.)).child(
        div()
            .absolute()
            .top_0()
            .left_0()
            .bottom_0()
            .w(relative(fraction))
            .rounded_l(inner_radius)
            .rounded_r(right_radius)
            .when(active_count == 0 && !highlighted, |el| el.invisible())
            .bg(fill_color),
    );

    if let Some(title) = title {
        let status_icon = if completing {
            icon_sized("check", px(16.), t.brand).into_any_element()
        } else if failed {
            icon_sized("circle-alert", px(16.), t.orange).into_any_element()
        } else if paused {
            icon_sized("pause", px(16.), t.base).into_any_element()
        } else {
            spinning("download-bar-spinner", "loader-spinner", px(20.), t.base).into_any_element()
        };
        el = el.child(
            div()
                .relative()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .h_full()
                .px(px(12.))
                .border_r_1()
                .border_color(border)
                .child(div().flex().flex_none().size(px(16.)).items_center().justify_center().child(status_icon))
                .child(div().ml(px(6.)).min_w_0().truncate().text_color(t.contrast).child(title))
                .when(!rate.is_empty(), |el| {
                    el.child(div().flex_none().ml(px(8.)).w(px(73.)).overflow_hidden().whitespace_nowrap().text_right().text_color(t.base).child(rate.clone()))
                }),
        );
    }
    el = el.child(
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .px(px(12.))
            .child(icon_sized("download", px(16.), if highlighted { t.contrast } else { t.base }))
            .when(active_count > 0, |el| el.child(div().ml(px(4.)).child(count_badge(active_count, &t, px(20.), px(12.)))))
            .when(attention, |el| el.child(div().ml(px(4.)).child(icon_sized("circle-alert", px(16.), t.orange)))),
    );
    Some(el.into_any_element())
}

thread_local! {
    static PANEL_OPEN: Cell<bool> = const { Cell::new(false) };
}

fn toggle_panel(tracker: &Entity<DownloadTracker>, cx: &mut App) {
    if PANEL_OPEN.get() && ui::overlay(cx).read(cx).popover_open() {
        PANEL_OPEN.set(false);
        ui::close_menu(cx);
        return;
    }
    let Some(trigger) = BAR_BOUNDS.get() else { return };
    let tracker = tracker.clone();
    let panel = cx.new(|cx| {
        cx.observe(&tracker, |_, _, cx| cx.notify()).detach();
        TasksPanel { tracker, trigger }
    });
    ui::open_popover(panel, cx);
    PANEL_OPEN.set(true);
}

/// The "Tasks" panel (`download-manager-panel.vue`).
struct TasksPanel {
    tracker: Entity<DownloadTracker>,
    trigger: Bounds<Pixels>,
}

impl Render for TasksPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let (expand, live) = ui::floating_state(cx.entity_id(), window, cx);
        let tracker = self.tracker.clone();
        let this = tracker.read(cx);
        let store = this.store.read(cx);
        let active = this.active(cx);
        let attention = this.finished(true, cx);
        let complete = this.finished(false, cx);
        let rate = format_rate(this.total_rate(cx));
        let sections: Vec<(&'static str, String, Vec<Entry>)> = [
            ("active", fl!("app-download-manager-active"), active.clone()),
            ("attention", fl!("app-download-manager-attention"), attention),
            ("complete", fl!("app-download-manager-complete"), complete.clone()),
        ]
        .into_iter()
        .filter(|(_, _, jobs)| !jobs.is_empty())
        .collect();
        let count = sections.len();
        let complete_busy = complete.iter().any(|j| this.busy.contains(j.id()));
        let complete_ids: Vec<String> = complete.iter().map(|j| j.id().to_string()).collect();

        let mut content = div().flex().flex_col().gap(px(16.)).p(px(10.));
        for (index, (key, label, jobs)) in sections.into_iter().enumerate() {
            if index > 0 {
                content = content.child(div().h(px(1.)).flex_none().bg(t.surface_5));
            }
            let collapsed = this.collapsed.contains(key);
            let toggle = tracker.clone();
            let clear = tracker.clone();
            let clear_ids = complete_ids.clone();
            let header = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .when(index == 0, |el| el.pt(px(6.)))
                .when(index + 1 == count, |el| el.pb(px(6.)))
                .child(
                    div()
                        .id(("tasks-section", index))
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(8.))
                        .px(px(6.))
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.base)
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            toggle.update(cx, |this, cx| {
                                if !this.collapsed.remove(key) {
                                    this.collapsed.insert(key);
                                }
                                cx.notify();
                            })
                        })
                        .child(icon_sized("dropdown", px(16.), t.base).with_transformation(Transformation::rotate(
                            gpui::radians(if collapsed { -std::f32::consts::FRAC_PI_2 } else { 0. }),
                        )))
                        .child(label),
                )
                .when(key == "complete", |el| {
                    el.child(
                        Button::new("tasks-clear")
                            .label(fl!("button-clear-all"))
                            .kind(ButtonKind::Quiet(None))
                            .size(ButtonSize::Xs)
                            .tooltip(fl!("app-download-manager-clear-completed"))
                            .disabled(complete_busy)
                            .on_click(move |_, _, cx| {
                                clear.update(cx, |this, cx| {
                                    for id in &clear_ids {
                                        this.job_action(id, JobAction::Dismiss, cx);
                                    }
                                })
                            }),
                    )
                });
            let rows = (!collapsed).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .when(index + 1 != count, |el| el.pt(px(6.)))
                    .gap(if key == "complete" { px(8.) } else { px(6.) })
                    .children(jobs.into_iter().map(|entry| {
                        let row = match entry {
                            Entry::Job(job) => job_row_data(job, store, this),
                            Entry::Publish(task) => publish_row_data(task, store, this),
                        };
                        job_row(row, &tracker, &t)
                    }))
            });
            content = content.child(div().flex().flex_col().child(header).children(rows));
        }
        if count == 0 {
            content = content.child(div().p(px(6.)).text_size(px(14.)).text_color(t.base).child(fl!("app-download-manager-no-tasks")));
        }

        let max_h = (window.viewport_size().height - px(128.)).min(px(512.)).max(px(0.));
        let trigger = self.trigger;
        let panel = div()
            .id("tasks-panel")
            .w(px(360.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(16.))
            .bg(t.surface_3)
            .border_1()
            .border_color(t.surface_5)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(2.), gpui::hsla(0., 0., 0., 0.04)).blur_radius(px(4.)),
                gpui::BoxShadow::new(px(0.), px(5.), gpui::hsla(0., 0., 0., 0.04)).blur_radius(px(8.)),
                gpui::BoxShadow::new(px(0.), px(10.), gpui::hsla(0., 0., 0., 0.03)).blur_radius(px(18.)),
                gpui::BoxShadow::new(px(0.), px(24.), gpui::hsla(0., 0., 0., 0.03)).blur_radius(px(48.)),
            ])
            // While collapsing after being closed, the panel ignores the pointer.
            .when(live, |el| {
                el.occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down_out(move |event, _, cx| {
                        if !trigger.contains(&event.position) {
                            PANEL_OPEN.set(false);
                            ui::close_menu(cx);
                        }
                    })
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .h(px(56.))
                    .p(px(16.))
                    .border_b_1()
                    .border_color(t.surface_5)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(24.))
                            .text_color(t.contrast)
                            .child(fl!("app-download-manager-tasks")),
                    )
                    .when(!active.is_empty(), |el| el.child(count_badge(active.len(), &t, px(24.), px(14.))))
                    .when(!rate.is_empty(), |el| {
                        el.child(
                            div()
                                .id("tasks-rate")
                                .tooltip_text(fl!("app-download-manager-estimated-rate"))
                                .whitespace_nowrap()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.base)
                                .child(rate),
                        )
                    }),
            )
            .child(crate::ui::with_scrollbar(
                div().id("tasks-scroll").max_h(max_h).overflow_y_scroll().child(content),
                "tasks-scroll-scrollbar",
                None,
                crate::ui::ScrollbarStyle::Native,
                window,
                cx,
            ));

        deferred(
            anchored()
                .position(point(trigger.right(), trigger.bottom() + px(4.)))
                .anchor(Anchor::TopRight)
                .snap_to_window_with_margin(px(8.))
                .child(ui::anim::expand(panel, expand, trigger.center(), false)),
        )
        .with_priority(1)
    }
}

/// `DownloadManagerJob`: what one row of the panel shows.
struct RowData {
    id: String,
    publish: bool,
    status: InstallJobStatus,
    paused: bool,
    canceling: bool,
    can_pause: bool,
    can_cancel: bool,
    title: String,
    icon: Option<AvatarSource>,
    text: String,
    task_type: Option<String>,
    link: Option<String>,
    finished: String,
    progress: f32,
    progress_label: String,
    eta: String,
    can_retry: bool,
    can_copy_details: bool,
    copied: bool,
    busy: bool,
}

fn job_row_data(job: &Arc<InstallJobSnapshot>, store: &Store, this: &DownloadTracker) -> RowData {
    let id = job.job_id.clone();
    let needs_attention = matches!(job.status, InstallJobStatus::Failed | InstallJobStatus::Interrupted);
    let instance_id = job.instance_id.clone().filter(|i| store.instance(i).is_some());
    let (rate, eta) = this.transfer(&id);
    let progress_label = {
        let mut parts = vec![progress_label(job)];
        if job.kind == InstallJobKind::BulkUpdateContent {
            parts.push(format_rate(rate));
        }
        parts.retain(|p| !p.is_empty());
        parts.join(" · ")
    };
    RowData {
        publish: false,
        status: job.status,
        paused: job.paused,
        canceling: job.canceling,
        can_pause: job.can_pause,
        can_cancel: job.can_cancel,
        title: job_title(job, store),
        icon: job_icon(job, store),
        text: job_text(job),
        task_type: (job.kind == InstallJobKind::BulkUpdateContent).then(|| task_type(job)),
        link: (job.status == InstallJobStatus::Succeeded).then_some(instance_id).flatten(),
        finished: finished_at(job).to_string(),
        progress: effective_progress(job).map_or(0., |(c, total)| fraction(c, total)),
        progress_label,
        eta: if job.paused || job.canceling { String::new() } else { format_eta(eta) },
        can_retry: needs_attention,
        can_copy_details: needs_attention,
        copied: this.copied.contains(&id),
        busy: this.busy.contains(&id),
        id,
    }
}

/// `buildPublishRow`.
fn publish_row_data(task: &PublishTask, store: &Store, this: &DownloadTracker) -> RowData {
    let uploading = task.total > 0;
    let rate = (task.status == InstallJobStatus::Running).then_some(task.rate);
    let text = task.error.clone().unwrap_or_else(|| {
        if task.status == InstallJobStatus::Succeeded {
            fl!("app-shared-instance-publish-pushed")
        } else if uploading {
            fl!("app-shared-instance-publish-uploading")
        } else {
            fl!("app-shared-instance-publish-preparing")
        }
        .into()
    });
    let progress_label = if task.status == InstallJobStatus::Running && uploading {
        let mut parts = vec![
            format!(
                "{} / {}",
                format_bytes(task.uploaded),
                format_bytes(task.total)
            ),
            format_rate(rate),
        ];
        parts.retain(|p| !p.is_empty());
        parts.join(" · ")
    } else {
        String::new()
    };
    let eta = match rate {
        Some(rate) if rate > 0. && uploading => format_eta(Some(task.total.saturating_sub(task.uploaded) as f64 / rate)),
        _ => String::new(),
    };
    let instance = store.instance(&task.instance_id).is_some().then(|| task.instance_id.clone());
    RowData {
        id: task.id.clone(),
        publish: true,
        status: task.status,
        paused: false,
        canceling: false,
        can_pause: false,
        can_cancel: false,
        title: task.name.clone(),
        icon: task.icon.as_deref().map(|p| AvatarSource::from_icon(Some(p))),
        text,
        task_type: None,
        link: (task.status == InstallJobStatus::Succeeded).then_some(instance).flatten(),
        finished: task.finished.clone().unwrap_or_default(),
        progress: publish_progress(task),
        progress_label,
        eta,
        can_retry: false,
        can_copy_details: task.error.is_some(),
        copied: this.copied.contains(&task.id),
        busy: this.busy.contains(&task.id),
    }
}

fn job_row(row: RowData, tracker: &Entity<DownloadTracker>, t: &Theme) -> impl IntoElement {
    let id = row.id.clone();
    let title = row.title.clone();
    let text = row.text.clone();
    let (busy, copied) = (row.busy, row.copied);
    let link = row.link.clone();
    let needs_attention = matches!(row.status, InstallJobStatus::Failed | InstallJobStatus::Interrupted);
    let complete = matches!(row.status, InstallJobStatus::Succeeded | InstallJobStatus::Canceled);
    let task = row.task_type.clone().filter(|tt| *tt != text);
    let progress_text = row.progress_label.clone();
    let eta = row.eta.clone();
    let text_color = if needs_attention {
        if row.status == InstallJobStatus::Failed { t.red } else { t.orange }
    } else {
        t.base
    };
    let icon = match row.icon.clone() {
        Some(source) => div()
            .flex_none()
            .rounded(px(12.))
            .border_1()
            .border_color(t.surface_5)
            .overflow_hidden()
            .child(Avatar::new(source, px(34.)).radius(px(11.)))
            .into_any_element(),
        None => div()
            .flex()
            .flex_none()
            .size(px(36.))
            .items_center()
            .justify_center()
            .rounded(px(12.))
            .border_1()
            .border_color(t.surface_5)
            .bg(crate::theme::with_alpha(t.purple, 0.1))
            .child(icon_sized(if row.publish { "upload" } else { "box" }, px(24.), t.base))
            .into_any_element(),
    };

    let action = |label: String, icon: &'static str, suffix: &str, act: JobAction, disabled: bool| {
        let tracker = tracker.clone();
        let id = id.clone();
        Button::icon_button(SharedString::from(format!("job-{suffix}-{id}")), icon, label)
            .kind(ButtonKind::Quiet(None))
            .size(ButtonSize::Sm)
            .disabled(disabled)
            .on_click(move |_, _, cx| tracker.update(cx, |this, cx| this.job_action(&id, act, cx)))
    };
    let mut buttons = div().flex().items_center().gap(px(2.));
    if row.can_pause {
        buttons = buttons.child(if row.paused {
            action(fl!("app-download-manager-resume"), "play", "resume", JobAction::Resume, busy)
        } else {
            action(fl!("app-download-manager-pause"), "pause", "pause", JobAction::Pause, busy)
        });
    }
    if row.can_cancel || row.canceling || needs_attention {
        buttons = buttons.child(if needs_attention {
            action(fl!("app-action-bar-install-dismiss"), "x", "dismiss", JobAction::Dismiss, busy)
        } else {
            action(fl!("app-download-manager-cancel"), "x", "cancel", JobAction::Cancel, busy || row.canceling)
        });
    } else if complete {
        buttons = buttons.child(action(fl!("app-download-manager-remove"), "trash", "remove", JobAction::Dismiss, busy));
    }

    let finished = complete.then(|| narrow_ago(&row.finished)).filter(|s| !s.is_empty());
    let main = div()
        .id(SharedString::from(format!("job-main-{id}")))
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(8.))
        .when_some(link.clone(), |el, instance| {
            el.cursor_pointer().on_click(move |_, _, cx| {
                PANEL_OPEN.set(false);
                ui::close_menu(cx);
                super::navigate(Route::Instance { id: instance.clone(), tab: InstanceTab::Content }, cx);
            })
        })
        .child(icon)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(20.))
                        .text_color(t.contrast)
                        .child(title),
                )
                .when_some(task, |el, task| {
                    el.child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.base)
                            .child(task),
                    )
                })
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(4.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_color)
                        .when_some(finished, |el, ago| {
                            el.child(div().flex_none().child(ago))
                                .child(div().flex_none().size(px(4.)).rounded_full().bg(t.secondary))
                        })
                        .child(div().min_w_0().truncate().child(text)),
                ),
        );

    let copy_tracker = tracker.clone();
    let copy_id = id.clone();
    div()
        .id(SharedString::from(format!("job-{id}")))
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(6.))
        .rounded(px(12.))
        .when(complete, |el| el.hover(|s| s.bg(t.surface_4)))
        .child(div().flex().items_center().justify_between().gap(px(8.)).child(main).child(buttons))
        .when(row.status == InstallJobStatus::Running, |el| {
            let fraction = row.progress;
            el.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(ProgressBar::new(fraction).full_width().id(gpui::ElementId::Name(format!("job-progress-{}", row.id).into())))
                    .when(!progress_text.is_empty() || !eta.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.base)
                                .child(progress_text)
                                .when(!eta.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .id(SharedString::from(format!("job-eta-{id}")))
                                            .pr(px(8.))
                                            .tooltip_text(fl!("app-download-manager-eta"))
                                            .child(eta),
                                    )
                                }),
                        )
                    }),
            )
        })
        .when(row.can_retry || row.can_copy_details, |el| {
            el.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .when(row.can_copy_details, |el| el.child(
                        Button::new(SharedString::from(format!("job-copy-{id}")))
                            .label(if copied { fl!("app-action-bar-install-copied-details") } else { fl!("app-action-bar-install-inspect-details") })
                            .icon(if copied { "check" } else { "text-search" })
                            .kind(ButtonKind::Outlined(None))
                            .size(ButtonSize::Xs)
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                let id = copy_id.clone();
                                copy_tracker.update(cx, |this, cx| this.copy_details(id, cx))
                            }),
                    ))
                    .when(row.can_retry, |el| el.child(
                        Button::new(SharedString::from(format!("job-retry-label-{id}")))
                            .label(fl!("app-action-bar-install-retry"))
                            .icon("updated")
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .size(ButtonSize::Xs)
                            .disabled(busy)
                            .on_click({
                                let tracker = tracker.clone();
                                let id = id.clone();
                                move |_, _, cx| tracker.update(cx, |this, cx| this.job_action(&id, JobAction::Retry, cx))
                            }),
                    )),
            )
        })
}
