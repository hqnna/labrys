//! The instance page's stacked shared-instance banners (`pages/instance/components/admonitions/`):
//! wrong account / signed out, unavailable or locked, owner update available, unpushed changes, and
//! "only pushed content was downloaded". Also holds the parts of `createSharedInstanceContext` they
//! read: the update preview (whose unavailable errors mark the instance unavailable), the moderation
//! lock reason, and the linked account's profile.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Context, Entity, FontWeight, IntoElement, ParentElement, Pixels, Render, Styled, Window, canvas, div,
    prelude::FluentBuilder as _, px,
};
use theseus::instance::SharedInstanceUpdatePreview;
use theseus::prelude::{InstanceMetadata, SharedInstanceRole, User};

use crate::pages::shared::publish::{PublishState, StateHandler};
use crate::pages::shared::{self, Unavailable};
use crate::store::Store;
use crate::theme::{ActiveTheme as _, with_alpha};
use crate::ui::{
    Admonition, AdmonitionKind, Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize,
    CollapsibleAdmonition, MarkdownDoc, MarkdownView, StackedAdmonitions, spinner,
};

/// Runs once, after a modal's confirm starts the work it waits for.
type Continuation = Rc<std::cell::RefCell<Option<Box<dyn FnOnce(&mut App)>>>>;

/// How often the update preview and lock are refetched (`refetchInterval`).
const REFETCH_INTERVAL: Duration = Duration::from_secs(60);

pub struct InstanceAdmonitions {
    id: String,
    store: Entity<Store>,
    /// `forcedUnavailableReason`: set by an unavailable error from the update preview or an update.
    forced: Option<Unavailable>,
    unavailable_dismissed: bool,
    /// The displayed reason the dismissal applies to; a new reason shows the banner again.
    dismissed_reason: Option<Unavailable>,
    restored_dismissed: bool,
    /// The locked banner's `expanded` (starts open).
    locked_expanded: bool,
    preview: Option<SharedInstanceUpdatePreview>,
    preview_failed: bool,
    preview_enabled: bool,
    preview_loading: bool,
    lock_enabled: bool,
    lock_reason: Option<MarkdownDoc>,
    /// The linked account's profile, once fetched, keyed by its ID.
    expected_user: Option<(String, Option<User>)>,
    publish_state: PublishState,
    /// The install job started by "Download update" or "Update to play", until it finishes.
    update_job: Option<String>,
    /// What runs once that job succeeds (`onComplete`: the member's launch after "Update to play").
    after_update: Option<Box<dyn FnOnce(&mut App)>>,
    width: Pixels,
}

/// What the banners are computed from (the props `layout.vue` passes to `index.vue`).
struct Inputs {
    wrong_account: bool,
    signed_out: bool,
    role: Option<SharedInstanceRole>,
    quarantined: bool,
    installed: bool,
    status: Option<&'static str>,
    restored: bool,
    reason: Option<Unavailable>,
    update_available: bool,
}

impl InstanceAdmonitions {
    pub fn new(id: String, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this, _, cx| {
            this.sync(cx);
            cx.notify();
        })
        .detach();
        // Pages are built while the shell is being updated, so the shell's download manager is
        // looked up once that update is over.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |_, cx| {
                if let Some(tracker) = crate::shell::download_tracker(cx) {
                    cx.observe(&tracker, |_, _, cx| cx.notify()).detach();
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFETCH_INTERVAL).await;
                let alive = this.update(cx, |this, cx| {
                    if this.preview_enabled {
                        this.fetch_preview(cx);
                    }
                    if this.lock_enabled {
                        this.fetch_lock(cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut this = Self {
            id,
            store,
            forced: None,
            unavailable_dismissed: false,
            dismissed_reason: None,
            restored_dismissed: false,
            locked_expanded: true,
            preview: None,
            preview_failed: false,
            preview_enabled: false,
            preview_loading: false,
            lock_enabled: false,
            lock_reason: None,
            expected_user: None,
            publish_state: PublishState::Idle,
            update_job: None,
            after_update: None,
            width: px(0.),
        };
        this.sync(cx);
        this
    }

    fn meta(&self, cx: &App) -> Option<InstanceMetadata> {
        self.store.read(cx).instance(&self.id).cloned()
    }

    /// `wrongAccount`: a linked account other than the signed-in one (or none), once auth is known.
    fn wrong_account(&self, meta: &InstanceMetadata, cx: &App) -> bool {
        let store = self.store.read(cx);
        let Some(expected) = meta.shared_instance.as_ref().and_then(|s| s.linked_user_id.as_deref()) else {
            return false;
        };
        store.ready && store.modrinth.as_ref().map(|c| c.user_id.as_str()) != Some(expected)
    }

    /// Starts or stops the queries whose `enabled` conditions changed, and settles a finished update.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let Some(meta) = self.meta(cx) else { return };
        let (signed_in, offline) = {
            let store = self.store.read(cx);
            (store.ready && store.modrinth.is_some(), store.offline)
        };
        let shared = meta.shared_instance.is_some();
        let wrong_account = self.wrong_account(&meta, cx);
        if !meta.quarantined && self.forced == Some(Unavailable::Quarantined) {
            self.forced = None;
        }

        let preview_enabled = meta.instance.install_stage.as_str() == "installed"
            && shared
            && !meta.quarantined
            && !wrong_account
            && !offline
            && signed_in;
        if preview_enabled && !self.preview_enabled {
            self.fetch_preview(cx);
        }
        self.preview_enabled = preview_enabled;

        let lock_enabled = meta.quarantined && shared && !wrong_account && !offline && signed_in;
        if lock_enabled && !self.lock_enabled {
            self.fetch_lock(cx);
        }
        self.lock_enabled = lock_enabled;
        if !meta.quarantined {
            self.lock_reason = None;
        }

        let expected = meta.shared_instance.as_ref().and_then(|s| s.linked_user_id.clone());
        match expected {
            Some(user_id) if self.expected_user.as_ref().is_none_or(|(id, _)| *id != user_id) => {
                self.expected_user = Some((user_id.clone(), None));
                let task = crate::backend::run(async move {
                    let id = user_id.clone();
                    Ok((id, theseus::cache::get_user(&user_id, Some(theseus::prelude::CacheBehaviour::Bypass)).await.ok().flatten()))
                });
                cx.spawn(async move |this, cx| {
                    let Ok((id, user)) = task.await else { return };
                    let _ = this.update(cx, |this, cx| {
                        if this.expected_user.as_ref().is_some_and(|(current, _)| *current == id) {
                            this.expected_user = Some((id, user));
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            None => self.expected_user = None,
            _ => {}
        }

        if let Some(job_id) = self.update_job.clone() {
            let job = self.store.read(cx).jobs.get(&job_id).cloned();
            if let Some(job) = job.filter(|job| {
                !matches!(job.status, theseus::install::InstallJobStatus::Queued | theseus::install::InstallJobStatus::Running)
            }) {
                self.update_job = None;
                let after_update = self.after_update.take();
                if job.status == theseus::install::InstallJobStatus::Succeeded {
                    if let Some(after_update) = after_update {
                        let app: &mut App = cx;
                        app.defer(after_update);
                    }
                } else {
                    let code = job.error.as_ref().map(|e| e.code.as_str()).unwrap_or_default();
                    let message = job.error.as_ref().map(|e| e.message.clone()).unwrap_or_else(|| fl!("servers-manage-error-unknown").into());
                    match code {
                        "shared_instance_deleted" => self.handle_unavailable(Some(Unavailable::Deleted), cx),
                        "shared_instance_access_revoked" => self.handle_unavailable(Some(Unavailable::AccessRevoked), cx),
                        "shared_instance_quarantined" => self.handle_unavailable(Some(Unavailable::Quarantined), cx),
                        _ => shared::notify_error(cx, &anyhow::anyhow!(message)),
                    }
                }
                self.refresh(cx);
            }
        }
    }

    /// `updatePreviewQuery`: unavailable errors mark the instance unavailable; other errors toast
    /// once, unless an earlier result is still shown.
    fn fetch_preview(&mut self, cx: &mut Context<Self>) {
        if self.preview_loading {
            return;
        }
        self.preview_loading = true;
        let id = self.id.clone();
        let task = crate::backend::run(async move { Ok(theseus::instance::get_shared_instance_update_preview(&id).await?) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.preview_loading = false;
                match result {
                    Ok(preview) => {
                        this.preview = preview;
                        this.preview_failed = false;
                        this.forced = None;
                    }
                    Err(error) => {
                        if let Some(reason) = shared::unavailable_reason(&error) {
                            this.forced = Some(reason);
                        } else if !this.preview_failed && this.preview.is_none() {
                            shared::notify_error(cx, &error);
                        }
                        this.preview_failed = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `lockQuery`: the moderation team's reason for a locked instance.
    fn fetch_lock(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move { Ok(theseus::instance::refresh_shared_instance_lock(&id).await?) });
        cx.spawn(async move |this, cx| {
            let Ok(lock) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.lock_reason = lock.reason.as_deref().map(MarkdownDoc::parse);
                cx.notify();
            });
        })
        .detach();
    }

    /// `refreshInstance`: the store follows instance events itself, so only availability is refetched.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.forced = None;
        if self.preview_enabled {
            self.fetch_preview(cx);
        }
    }

    /// `actionsLocked`: the instance is linked to another Modrinth account than the signed-in one.
    pub(super) fn actions_locked(&self, cx: &App) -> bool {
        self.meta(cx).is_some_and(|meta| self.wrong_account(&meta, cx))
    }

    /// `refreshUpdatePreview` for a launch: refetches the update preview (`null` when signed out),
    /// keeping the banners in step, without the query's own error toast.
    pub(super) fn refresh_preview_for_launch(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::Task<anyhow::Result<Option<SharedInstanceUpdatePreview>>> {
        self.forced = None;
        cx.notify();
        if self.store.read(cx).modrinth.is_none() {
            return gpui::Task::ready(Ok(None));
        }
        let id = self.id.clone();
        let task = crate::backend::run(async move { Ok(theseus::instance::get_shared_instance_update_preview(&id).await?) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match &result {
                    Ok(preview) => {
                        this.preview = preview.clone();
                        this.preview_failed = false;
                        this.forced = None;
                    }
                    Err(error) => {
                        if let Some(reason) = shared::unavailable_reason(error) {
                            this.forced = Some(reason);
                        }
                        this.preview_failed = true;
                    }
                }
                cx.notify();
            });
            result
        })
    }

    /// `handleSharedInstanceUnavailable`.
    pub(super) fn handle_unavailable(&mut self, reason: Option<Unavailable>, cx: &mut Context<Self>) {
        let role = self.meta(cx).and_then(|m| m.shared_instance.map(|s| s.role));
        shared::notify_unavailable(cx, reason, role);
        self.refresh(cx);
        self.forced = reason;
    }

    /// `reviewChanges`: the "Push update" review from `pages/shared/publish.rs`.
    fn review_changes(&mut self, cx: &mut Context<Self>) {
        if self.publish_state != PublishState::Idle {
            return;
        }
        let this = cx.weak_entity();
        let on_state: StateHandler = Rc::new(move |state, cx| {
            let _ = this.update(cx, |this, cx| {
                let published = this.publish_state == PublishState::Publishing && state == PublishState::Idle;
                this.publish_state = state;
                if published {
                    this.refresh(cx);
                }
                cx.notify();
            });
        });
        shared::publish::review(self.id.clone(), on_state, cx);
    }

    /// `reviewSharedInstanceUpdate`: the owner's update review, then `update_shared_instance`.
    fn review_update(&mut self, cx: &mut Context<Self>) {
        let Some(meta) = self.meta(cx) else { return };
        if meta.shared_instance.is_none() {
            return;
        }
        if let Some(preview) = self.preview.clone().filter(|p| p.update_available) {
            self.show_update(preview, cx);
            return;
        }
        let id = self.id.clone();
        let task = crate::backend::run(async move { Ok(theseus::instance::get_shared_instance_update_preview(&id).await?) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(preview) => {
                    this.forced = None;
                    this.preview = preview.clone();
                    if let Some(preview) = preview.filter(|p| p.update_available) {
                        this.show_update(preview, cx);
                    }
                    cx.notify();
                }
                Err(error) => shared::notify_error(cx, &error),
            });
        })
        .detach();
    }

    fn show_update(&mut self, preview: SharedInstanceUpdatePreview, cx: &mut Context<Self>) {
        self.open_update(preview, shared::update::Reviewer::Owner, None, cx);
    }

    /// The member's "Update to play" before a launch: `then` runs once the update has installed.
    pub(super) fn show_member_update(
        &mut self,
        preview: SharedInstanceUpdatePreview,
        then: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(meta) = self.meta(cx) else { return };
        let id = self.id.clone();
        let reviewer = shared::update::Reviewer::Member {
            name: meta.instance.name.clone(),
            on_report: Rc::new(move |cx| report(&id, true, cx)),
        };
        let then: Continuation = Rc::new(std::cell::RefCell::new(Some(Box::new(then))));
        self.open_update(preview, reviewer, Some(then), cx);
    }

    /// `SharedInstanceUpdateModal.update`: `update_shared_instance`, then `then` once its job succeeds.
    fn open_update(
        &mut self,
        preview: SharedInstanceUpdatePreview,
        reviewer: shared::update::Reviewer,
        then: Option<Continuation>,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let id = self.id.clone();
        shared::update::open(
            preview,
            reviewer,
            move |cx| {
                let this = this.clone();
                let id = id.clone();
                let then = then.as_ref().and_then(|then| then.borrow_mut().take());
                let task = crate::backend::run(async move { Ok(theseus::instance::update_shared_instance(&id).await?) });
                cx.spawn(async move |cx| {
                    let result = task.await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(job) => {
                                this.update_job = Some(job.job_id);
                                this.after_update = then;
                            }
                            Err(error) => match shared::unavailable_reason(&error) {
                                Some(reason) => this.handle_unavailable(Some(reason), cx),
                                None => shared::notify_error(cx, &error),
                            },
                        }
                        this.sync(cx);
                    });
                })
                .detach();
            },
            cx,
        );
    }

    fn dismiss_restored(&mut self, cx: &mut Context<Self>) {
        self.restored_dismissed = true;
        cx.notify();
        let id = self.id.clone();
        let task = crate::backend::run(async move { Ok(theseus::instance::dismiss_shared_instance_restored_notice(&id).await?) });
        cx.spawn(async move |this, cx| {
            if let Err(error) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.restored_dismissed = false;
                    crate::ui::notify_error(cx, &error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn inputs(&self, meta: &InstanceMetadata, cx: &App) -> Inputs {
        let shared = meta.shared_instance.as_ref();
        Inputs {
            wrong_account: self.wrong_account(meta, cx),
            signed_out: self.store.read(cx).modrinth.is_none(),
            role: shared.map(|s| s.role),
            quarantined: meta.quarantined,
            installed: meta.instance.install_stage.as_str() == "installed",
            status: shared.map(|s| s.status.as_str()),
            restored: shared.is_some_and(|s| s.restored_from_remote),
            reason: if meta.quarantined { Some(Unavailable::Quarantined) } else { self.forced },
            update_available: self.forced.is_none() && self.preview.as_ref().is_some_and(|p| p.update_available),
        }
    }

    fn wrong_account_card(&self, inputs: &Inputs, cx: &App) -> Admonition {
        let t = cx.theme();
        let user = self.expected_user.as_ref().and_then(|(_, user)| user.as_ref());
        let header = if inputs.signed_out {
            fl!("app-instance-shared-instance-wrong-account-signed-out-header")
        } else {
            fl!("app-instance-shared-instance-wrong-account-warning-header")
        };
        let body = if inputs.role == Some(SharedInstanceRole::Owner) {
            fl!("app-instance-shared-instance-wrong-account-owner-admonition-body-v2")
        } else {
            fl!("app-instance-shared-instance-wrong-account-user-admonition-body-v2")
        };
        let name = match user {
            Some(user) => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.contrast)
                .child(
                    Avatar::new(AvatarSource::from_icon(user.avatar_url.as_deref()), px(20.))
                        .circle()
                        .tint_by(user.id.clone()),
                )
                .child(div().min_w_0().truncate().child(user.username.clone())),
            None => div().font_weight(FontWeight::SEMIBOLD).child(fl!("app-instance-shared-instance-wrong-account-fallback-username")),
        };
        Admonition::new(AdmonitionKind::Warning).header(header).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(6.))
                .gap_y(px(4.))
                .child(fl!("app-instance-shared-instance-wrong-account-sign-in-as-label"))
                .child(name)
                .child(body),
        )
    }

    fn unavailable_card(&self, inputs: &Inputs, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = cx.theme().clone();
        let title = shared::unavailable_title(inputs.reason, inputs.role);
        let text = shared::unavailable_text(inputs.reason, inputs.role);
        if inputs.reason != Some(Unavailable::Quarantined) {
            return Admonition::new(AdmonitionKind::Warning)
                .header(title)
                .child(text)
                .dismissible(
                    "instance-unavailable-dismiss",
                    cx.listener(|this, _, _, cx| {
                        this.unavailable_dismissed = true;
                        cx.notify();
                    }),
                )
                .into_any_element();
        }
        let owner = inputs.role == Some(SharedInstanceRole::Owner);
        let reason = self.lock_reason.clone().filter(|_| owner);
        // The lock reason box: the card minus its border, `pl-12 pr-4`, and its own `px-4`.
        let markdown_width = (self.width - px(2. + 48. + 16. + 32.)).max(px(100.));
        let id = self.id.clone();
        CollapsibleAdmonition::new("instance-locked", AdmonitionKind::Warning, title, self.locked_expanded)
            .on_toggle(cx.listener(|this, _, _, cx| {
                this.locked_expanded = !this.locked_expanded;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .bg(t.orange_bg)
                    .rounded_b(px(15.))
                    .pb(px(16.))
                    .pl(px(48.))
                    .pr(px(16.))
                    .line_height(gpui::relative(1.25))
                    .text_color(with_alpha(t.contrast, 0.85))
                    .child(text)
                    .when_some(reason, |el, doc| {
                        el.child(
                            div()
                                .rounded(px(12.))
                                .bg(gpui::hsla(0., 0., 0., 0.2))
                                .px(px(16.))
                                .py(px(12.))
                                .child(MarkdownView::new("instance-lock-reason", &doc, markdown_width)),
                        )
                    })
                    .when(!owner, |el| {
                        el.child(
                            div().mt(px(8.)).flex().child(
                                Button::new("instance-locked-delete")
                                    .label(fl!("app-instance-confirm-delete-header"))
                                    .icon("trash")
                                    .size(ButtonSize::Lg)
                                    .kind(ButtonKind::Colored(ButtonColor::Orange))
                                    .on_click(move |_, window, cx| crate::pages::home::confirm_delete(&id, window, cx)),
                            ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn owner_update_card(&self, cx: &mut Context<Self>) -> Admonition {
        Admonition::new(AdmonitionKind::Info)
            .header(fl!("app-instance-admonitions-shared-instance-owner-update-header"))
            .child(
                fl!("app-instance-admonitions-shared-instance-owner-update-body"),
            )
            .inline_actions()
            .actions(
                Button::new("instance-owner-update")
                    .label(fl!("app-instance-admonitions-shared-instance-owner-update-button"))
                    .icon("download")
                    .size(ButtonSize::Lg)
                    .kind(ButtonKind::Colored(ButtonColor::Blue))
                    .on_click(cx.listener(|this, _, _, cx| this.review_update(cx))),
            )
    }

    fn stale_card(&self, cx: &mut Context<Self>) -> Admonition {
        let t = cx.theme().clone();
        let task = crate::shell::running_publish(&self.id, cx);
        let publishing = self.publish_state == PublishState::Publishing || task.is_some();
        let reviewing = self.publish_state == PublishState::Reviewing;
        let progress = task.map(|(uploaded, total)| if total > 0 { uploaded as f32 / total as f32 } else { 0. });
        let label = if publishing {
            fl!("app-instance-admonitions-shared-instance-publishing-button")
        } else if reviewing {
            fl!("app-instance-admonitions-shared-instance-reviewing-button")
        } else {
            fl!("app-instance-admonitions-shared-instance-publish-button")
        };
        Admonition::new(AdmonitionKind::Info)
            .header(fl!("app-instance-admonitions-shared-instance-changes-header"))
            .child(fl!("app-instance-admonitions-shared-instance-changes-body"))
            .inline_actions()
            .progress(publishing.then(|| progress.unwrap_or(0.)))
            .waiting(publishing && task.is_none_or(|(_, total)| total == 0))
            .actions(
                Button::new("instance-push-update")
                    .label(label)
                    .size(ButtonSize::Lg)
                    .kind(ButtonKind::Colored(ButtonColor::Blue))
                    .disabled(publishing || reviewing)
                    .when(publishing || reviewing, |b| b.custom(spinner("instance-push-spinner", px(20.), t.accent_contrast)))
                    .when(!publishing && !reviewing, |b| b.icon("upload"))
                    .on_click(cx.listener(|this, _, _, cx| this.review_changes(cx))),
            )
    }

    fn restored_card(&self, cx: &mut Context<Self>) -> Admonition {
        Admonition::new(AdmonitionKind::Info)
            .header(fl!("app-instance-admonitions-shared-instance-restored-header"))
            .child(
                fl!("app-instance-admonitions-shared-instance-restored-body"),
            )
            .dismissible("instance-restored-dismiss", cx.listener(|this, _, _, cx| this.dismiss_restored(cx)))
    }
}

impl Render for InstanceAdmonitions {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(meta) = self.meta(cx) else { return div().into_any_element() };
        let i = self.inputs(&meta, cx);
        if self.dismissed_reason != i.reason {
            self.dismissed_reason = i.reason;
            self.unavailable_dismissed = false;
        }
        let owner = i.role == Some(SharedInstanceRole::Owner);
        let active = !i.quarantined && i.installed && owner;

        let mut stack = StackedAdmonitions::new("instance-admonitions");
        let mut any = false;
        if i.wrong_account {
            stack = stack.item(AdmonitionKind::Warning, self.wrong_account_card(&i, cx));
            any = true;
        }
        if i.reason.is_some() && (i.reason == Some(Unavailable::Quarantined) || !self.unavailable_dismissed) {
            stack = stack.item(AdmonitionKind::Warning, self.unavailable_card(&i, cx));
            any = true;
        }
        if !i.wrong_account && active && (i.status == Some("update_available") || i.update_available) {
            stack = stack.item(AdmonitionKind::Info, self.owner_update_card(cx));
            any = true;
        }
        if !i.wrong_account && active && i.status == Some("stale") {
            stack = stack.item(AdmonitionKind::Warning, self.stale_card(cx));
            any = true;
        }
        if !self.restored_dismissed && active && i.restored {
            stack = stack.item(AdmonitionKind::Info, self.restored_card(cx));
            any = true;
        }
        if !any {
            return div().into_any_element();
        }
        let this = cx.weak_entity();
        div()
            .relative()
            .mb(px(16.))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            if this.width != bounds.size.width {
                                this.width = bounds.size.width;
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(stack)
            .into_any_element()
    }
}

/// `reportSharedInstance`: a member reports the shared instance from its install preview, closing
/// "Update to play" first when it was opened from there. Leaving "Delete instance" checked asks to
/// delete the local copy afterwards.
pub(super) fn report(instance_id: &str, close_update: bool, cx: &mut App) {
    let Some(meta) = crate::shell::store(cx).read(cx).instance(instance_id).cloned() else { return };
    let Some(attachment) = meta.shared_instance.filter(|s| s.role == SharedInstanceRole::Member) else { return };
    let shared_id = attachment.id.clone();
    let name = meta.instance.name.clone();
    let task = crate::backend::run(async move {
        Ok(theseus::instance::get_shared_instance_install_preview(&shared_id, name).await?)
    });
    let instance_id = instance_id.to_string();
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(preview) => {
                if close_update {
                    crate::ui::close_modal(cx);
                }
                shared::install::InstallModal::open_report(
                    preview,
                    attachment.manager_id.clone(),
                    move |delete, cx| {
                        let Some(window) = cx.active_window() else { return };
                        if delete {
                            let id = instance_id.clone();
                            let _ = window.update(cx, |_, window, cx| crate::pages::home::confirm_delete(&id, window, cx));
                        }
                    },
                    cx,
                );
            }
            Err(error) => shared::notify_error(cx, &error),
        });
    })
    .detach();
}
