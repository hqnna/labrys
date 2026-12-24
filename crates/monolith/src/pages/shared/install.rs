//! Accepting shared instance invites (`use-shared-instance-invite-handler.ts`): the "Install to play"
//! modal (`shared-instance-install-modal`), its report mode, "Shared instance content", and
//! `SharedInstanceAlreadyInstalledModal`.

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use theseus::instance::SharedInstanceInstallPreview;
use theseus::reports::{CreateReportRequest, ReportItemType};

use super::SITE_URL;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Admonition, AdmonitionKind, Avatar, AvatarSource, Button, ButtonColor, ButtonKind, Checkbox, Dropdown, ModalFrame,
    TextArea, TextInput, Toast, ToastKind, close_modal, icon_sized, notify, open_modal, spinner,
};

/// Who created the invite (`SharedInstanceCreator`).
#[derive(Clone, Debug)]
pub struct Creator {
    pub id: Option<String>,
    pub username: String,
    pub avatar_url: Option<String>,
}

/// Starts the install once "Install" is chosen, with the sandbox turned on for "Sandbox and
/// install" (`InstallSandboxChoice`). It reports its own errors.
pub type InstallFn = Rc<dyn Fn(bool, &mut App)>;
pub type Callback = Rc<dyn Fn(&mut App)>;

/// `installFromInviteId`: a `modrinth://share/{id}` link. Asks for a sign-in first, previews the
/// invite, then offers to install it.
pub fn install_from_invite_id(invite_id: String, cx: &mut App) {
    super::require_account(cx, move |cx| {
        let id = invite_id.clone();
        let task = crate::backend::run(async move {
            Ok(theseus::instance::get_shared_instance_invite_install_preview(&id).await?)
        });
        cx.spawn(async move |cx| {
            let result = task.await;
            cx.update(|cx| match result {
                Ok(invite) => {
                    let shared_id = invite.shared_instance_id.clone();
                    let preview = invite.preview.clone();
                    let creator = invite.inviter.clone().map(|inviter| Creator {
                        id: Some(inviter.id),
                        username: inviter.name,
                        avatar_url: inviter.avatar,
                    });
                    let install: InstallFn = Rc::new(move |sandbox, cx| {
                        let invite = invite.clone();
                        let invite_id = invite_id.clone();
                        let task = crate::backend::run(async move {
                            theseus::instance::accept_shared_instance_invite_for_install(
                                &invite.shared_instance_id,
                                &invite_id,
                            )
                            .await?;
                            let job = theseus::instance::install_shared_instance(
                                &invite.shared_instance_id,
                                invite.preview.name,
                                invite.manager_id,
                                invite.server_manager_name,
                                invite.server_manager_icon_url,
                                invite.instance_icon_url,
                                invite.instance_icon_config,
                            )
                            .await?;
                            Ok(job)
                        });
                        let task = with_sandbox(task, sandbox);
                        report_failure(task, None, cx);
                    });
                    show_install_or_already_installed(&shared_id, preview, install, creator, None, cx);
                }
                Err(error) => super::notify_error(cx, &error),
            });
        })
        .detach();
    });
}

/// Turns the new instance's sandbox on once its install job starts, when `sandbox` is set.
pub fn with_sandbox(
    task: impl std::future::Future<Output = anyhow::Result<theseus::install::InstallJobSnapshot>> + 'static,
    sandbox: bool,
) -> impl std::future::Future<Output = anyhow::Result<()>> + 'static {
    async move {
        let job = task.await?;
        if sandbox {
            crate::pages::unknown_file::enable_install_job_sandbox(&job).await?;
        }
        Ok(())
    }
}

/// Runs an install started from the modal, toasting its error (`notifySharedInstanceError`) and
/// then calling `on_error` with it.
pub fn report_failure(
    task: impl std::future::Future<Output = anyhow::Result<()>> + 'static,
    on_error: Option<Rc<dyn Fn(&anyhow::Error, &mut App)>>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        if let Err(error) = task.await {
            cx.update(|cx| {
                super::notify_error(cx, &error);
                if let Some(on_error) = on_error {
                    on_error(&error, cx);
                }
            });
        }
    })
    .detach();
}

/// `showInstallOrAlreadyInstalled`: warns first when a local copy of this shared instance exists,
/// unless non-essential warnings are skipped.
pub fn show_install_or_already_installed(
    shared_instance_id: &str,
    preview: SharedInstanceInstallPreview,
    install: InstallFn,
    creator: Option<Creator>,
    on_go_to_instance: Option<Callback>,
    cx: &mut App,
) {
    let store = crate::shell::store(cx).read(cx);
    let skip = store.settings.as_ref().is_some_and(|s| s.skip_non_essential_warnings);
    let existing = store
        .instances
        .iter()
        .find(|meta| meta.shared_instance.as_ref().is_some_and(|s| s.id == shared_instance_id))
        .map(|meta| (meta.instance.id.clone(), meta.instance.name.clone()));
    match existing {
        Some((instance_id, instance_name)) if !skip => {
            let modal = AlreadyInstalledModal { instance_id, instance_name, preview, install, creator, on_go_to_instance };
            open_modal(cx.new(|_| modal), cx);
        }
        _ => InstallModal::open(preview, install, creator, cx),
    }
}

/// `SharedInstanceAlreadyInstalledModal`.
struct AlreadyInstalledModal {
    instance_id: String,
    instance_name: String,
    preview: SharedInstanceInstallPreview,
    install: InstallFn,
    creator: Option<Creator>,
    on_go_to_instance: Option<Callback>,
}

impl Render for AlreadyInstalledModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let go = self.on_go_to_instance.clone();
        let id = self.instance_id.clone();
        ModalFrame::new(fl!("app-instance-shared-instance-already-installed-header"))
            .width(px(500.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .text_color(t.secondary)
                    .child(fl!("monolith-shared-install-this-shared-instance-is-already-installed"))
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(t.contrast).child(self.instance_name.clone()))
                    .child(". Are you sure you want to install another copy?"),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("already-installed-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("already-installed-instance")
                            .label(fl!("app-instance-shared-instance-already-installed-instance"))
                            .trailing_icon("right-arrow")
                            .on_click(move |_, _, cx| {
                                close_modal(cx);
                                if let Some(go) = go.clone() {
                                    go(cx);
                                }
                                crate::shell::navigate(
                                    crate::router::Route::Instance { id: id.clone(), tab: Default::default() },
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("already-installed-anyway")
                            .label(fl!("app-instance-shared-instance-already-installed-install-anyway"))
                            .icon("download")
                            .kind(ButtonKind::Colored(ButtonColor::Orange))
                            .on_click(cx.listener(|this, _, _, cx| {
                                close_modal(cx);
                                InstallModal::open(this.preview.clone(), this.install.clone(), this.creator.clone(), cx);
                            })),
                    ),
            )
    }
}

const REPORT_REASONS: [(&str, &str); 3] = [("malicious", "Malicious"), ("inappropriate", "Inappropriate"), ("spam", "Spam")];

/// "Install to play" (`SharedInstanceInstallModal`), and "Report shared instance" in report mode.
pub struct InstallModal {
    preview: SharedInstanceInstallPreview,
    install: InstallFn,
    creator: Option<Creator>,
    report_mode: bool,
    /// `reportOnly` (`showReport`): opened straight into the report, with "Delete instance".
    report_only: bool,
    delete_instance: bool,
    /// `blockTargetUserId`: the invite's creator, or the instance's manager when reporting.
    block_target: Option<String>,
    /// `reported(deleteInstance)`.
    on_reported: Option<Rc<dyn Fn(bool, &mut App)>>,
    reason: usize,
    context: Entity<TextArea>,
    block_user: bool,
    submitting: bool,
    offer_sandbox: bool,
}

impl InstallModal {
    pub fn open(preview: SharedInstanceInstallPreview, install: InstallFn, creator: Option<Creator>, cx: &mut App) {
        let block_target = creator.as_ref().and_then(|c| c.id.clone());
        Self::open_with(preview, install, creator, block_target, None, cx);
    }

    /// `showReport`: "Report shared instance" for an installed member instance. `on_reported`
    /// gets whether "Delete instance" was left checked.
    pub fn open_report(
        preview: SharedInstanceInstallPreview,
        block_target: Option<String>,
        on_reported: impl Fn(bool, &mut App) + 'static,
        cx: &mut App,
    ) {
        Self::open_with(preview, Rc::new(|_, _| {}), None, block_target, Some(Rc::new(on_reported)), cx);
    }

    fn open_with(
        preview: SharedInstanceInstallPreview,
        install: InstallFn,
        creator: Option<Creator>,
        block_target: Option<String>,
        on_reported: Option<Rc<dyn Fn(bool, &mut App)>>,
        cx: &mut App,
    ) {
        let report_only = on_reported.is_some();
        let modal = cx.new(|cx: &mut Context<Self>| {
            let context = cx.new(|cx| TextArea::new(fl!("app-modal-install-to-play-additional-context-placeholder"), cx));
            cx.observe(&context, |_, _, cx| cx.notify()).detach();
            let offer = crate::pages::unknown_file::offer_sandbox(None);
            cx.spawn(async move |this, cx| {
                let offer = offer.await;
                let _ = this.update(cx, |this, cx| {
                    this.offer_sandbox = offer;
                    cx.notify();
                });
            })
            .detach();
            Self {
                preview,
                install,
                creator,
                report_mode: report_only,
                report_only,
                delete_instance: true,
                block_target,
                on_reported,
                reason: 0,
                context,
                block_user: true,
                submitting: false,
                offer_sandbox: false,
            }
        });
        open_modal(modal, cx);
    }

    fn accept(&mut self, sandbox: bool, cx: &mut Context<Self>) {
        let install = self.install.clone();
        close_modal(cx);
        install(sandbox, cx);
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.report_mode && !self.report_only {
            self.report_mode = false;
            cx.notify();
        } else {
            close_modal(cx);
        }
    }

    fn submit_report(&mut self, cx: &mut Context<Self>) {
        let body = self.context.read(cx).text().trim().to_string();
        if body.is_empty() || self.submitting {
            return;
        }
        self.submitting = true;
        cx.notify();
        let request = CreateReportRequest {
            report_type: REPORT_REASONS[self.reason].0.to_string(),
            item_id: format!("{}/{}", self.preview.shared_instance_id, self.preview.version),
            item_type: ReportItemType::SharedInstance,
            body,
            uploaded_images: Vec::new(),
        };
        let block = self.block_user.then(|| self.block_target.clone()).flatten();
        let task = crate::backend::run(async move {
            let block_target = block.clone();
            let (report, blocked) = futures::join!(theseus::reports::create_report(request), async move {
                match block_target {
                    Some(id) => theseus::users::block_user(&id).await.map(|_| true),
                    None => Ok(false),
                }
            });
            Ok((report.map(|_| ()), blocked))
        });
        cx.spawn(async move |this, cx| {
            let Ok((report, blocked)) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.submitting = false;
                match blocked {
                    Ok(true) => {
                        this.block_user = false;
                        notify(cx, Toast::new(ToastKind::Success, fl!("app-modal-install-to-play-user-blocked")));
                    }
                    Ok(false) => {}
                    Err(error) => crate::ui::notify_error(cx, &error),
                }
                match report {
                    Ok(()) => {
                        let delete = this.report_only && this.delete_instance;
                        close_modal(cx);
                        notify(cx, Toast::new(ToastKind::Success, fl!("app-modal-install-to-play-report-submitted")));
                        if let Some(on_reported) = this.on_reported.clone() {
                            on_reported(delete, cx);
                        }
                    }
                    Err(error) => crate::ui::notify_error(cx, &error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn intro(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let Some(creator) = self.creator.clone() else {
            return div()
                .text_color(t.base)
                .child(fl!("app-modal-install-to-play-invite-warning"))
                .into_any_element();
        };
        let username = creator.username.clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .text_color(t.base)
            .child(fl!("monolith-shared-install-this-invite-was-created-by"))
            .child(
                div()
                    .id("install-creator")
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.contrast)
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .on_click(move |_, _, _| {
                        let _ = open::that_detached(format!("{SITE_URL}/user/{username}"));
                    })
                    .child(
                        Avatar::new(AvatarSource::from_icon(creator.avatar_url.as_deref()), px(24.))
                            .circle()
                            .tint_by(creator.username.clone()),
                    )
                    .child(creator.username.clone()),
            )
            // One element per word so the sentence wraps like inline text around the creator chip.
            .children(
                fl!("monolith-shared-install-not-modrinth-only-accept-invites-from")
                    .split_inclusive(' ')
                    .map(|word| word.replace(' ', "\u{a0}")),
            )
            .into_any_element()
    }

    fn summary(&self, heading: String, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let preview = self.preview.clone();
        let mods = match preview.mod_count {
            0 => String::new(),
            1 => fl!("monolith-shared-install-1-mod").to_string(),
            n => format!(" · {n} mods"),
        };
        let loader = crate::ui::loader_label(preview.loader.as_str());
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(heading))
                    .child(
                        Button::new("install-view-contents")
                            .label(fl!("app-modal-install-to-play-view-contents"))
                            .icon("eye")
                            .kind(ButtonKind::Quiet(None))
                            .on_click(move |_, _, cx| ContentModal::open(preview.clone(), cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .p(px(12.))
                    .rounded(px(20.))
                    .bg(t.surface_2)
                    .child(
                        Avatar::new(AvatarSource::from_icon(self.preview.icon_url.as_deref()), px(56.))
                            .radius(px(16.))
                            .tint_by(self.preview.name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(self.preview.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.secondary)
                                    .child(format!("{loader} {}{mods}", self.preview.game_version)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn external_files(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let mut names: Vec<String> = self.preview.external_files.iter().map(|f| f.file_name.clone()).collect();
        names.sort();
        let last = names.len().saturating_sub(1);
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(
                Admonition::new(AdmonitionKind::Warning)
                    .header("Unknown files warning")
                    .child(fl!("app-modal-install-to-play-shared-instance-unknown-files-description")),
            )
            .child(
                div()
                    .id("install-external-files")
                    .max_h(px(242.))
                    .overflow_y_scroll()
                    .rounded(px(16.))
                    .border_1()
                    .border_color(t.surface_4)
                    .child(
                        div()
                            .h(px(48.))
                            .flex()
                            .items_center()
                            .px(px(16.))
                            .rounded_t(px(15.))
                            .bg(t.surface_3)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.secondary)
                            .child(fl!("app-modal-install-to-play-unrecognized-files")),
                    )
                    .children(names.into_iter().enumerate().map(|(i, name)| {
                        div()
                            .when(i == last, |el| el.rounded_b(px(15.)))
                            .h(px(48.))
                            .flex()
                            .items_center()
                            .px(px(16.))
                            .border_t_1()
                            .border_color(t.surface_4)
                            .bg(if i % 2 == 0 { t.surface_2 } else { t.surface_1_5 })
                            .child(div().truncate().text_color(t.base).child(name))
                    })),
            )
            .child(if self.offer_sandbox {
                crate::pages::unknown_file::sandbox_notice(&t)
            } else {
                div().text_color(t.base).child(fl!("app-modal-install-to-play-reviewed-files")).into_any_element()
            })
            .into_any_element()
    }

    fn report_fields(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let link = |id: &'static str, label: String, url: &'static str| {
            div()
                .id(id)
                .text_color(t.link)
                .cursor_pointer()
                .hover(|s| s.underline())
                .on_click(move |_, _, _| {
                    let _ = open::that_detached(url);
                })
                .child(label)
        };
        let weak = cx.weak_entity();
        let reasons: Vec<SharedString> = REPORT_REASONS.iter().map(|(_, l)| SharedString::from(*l)).collect();
        let block_target = self.block_target.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(
                Admonition::new(AdmonitionKind::Info).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .child(fl!("monolith-shared-install-use-this-form-to-report-instances"))
                                .child(link("report-rules", fl!("monolith-shared-install-rules"), "https://modrinth.com/legal/rules"))
                                .child("\u{a0}or\u{a0}")
                                .child(link("report-terms", fl!("monolith-shared-install-terms-of-use"), "https://modrinth.com/legal/terms"))
                                .child("."),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .child(fl!("monolith-shared-install-for-support-requests-contact-our"))
                                .child(link("report-support", fl!("monolith-shared-install-support-team"), "https://support.modrinth.com"))
                                .child(". For bug reports, open a\u{a0}")
                                .child(link("report-github", fl!("monolith-shared-install-github-issue"), "https://github.com/modrinth/code/issues"))
                                .child("."),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .child(fl!("monolith-shared-install-for-dmca-notices-or-other-legal"))
                                .child(link("report-copyright", fl!("monolith-shared-install-copyright-policy"), "https://modrinth.com/legal/copyright"))
                                .child("."),
                        ),
                ),
            )
            .child(self.summary(fl!("app-modal-install-to-play-content-you-are-reporting"), cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("app-modal-install-to-play-report-reason")))
                    .child(Dropdown::new("report-reason", reasons, Some(self.reason)).on_select(move |i, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.reason = i;
                            cx.notify();
                        });
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("app-modal-install-to-play-additional-context")))
                    .child(
                        div()
                            .min_h(px(120.))
                            .max_h(px(240.))
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(12.))
                            .bg(t.surface_4)
                            .child(self.context.clone()),
                    ),
            )
            .when(self.report_only || block_target.is_some(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .when(self.report_only, |el| {
                            el.child(
                                Checkbox::new("report-delete-instance", self.delete_instance)
                                    .label(fl!("app-modal-install-to-play-delete-instance"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.delete_instance = !this.delete_instance;
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(block_target.is_some(), |el| {
                            el.child(
                                Checkbox::new("report-block-user", self.block_user)
                                    .label(fl!("app-modal-install-to-play-block-user"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.block_user = !this.block_user;
                                        cx.notify();
                                    })),
                            )
                        }),
                )
            })
            .into_any_element()
    }
}

impl Render for InstallModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        if self.report_mode {
            let can_submit = !self.context.read(cx).text().trim().is_empty() && !self.submitting;
            let submitting = self.submitting;
            let fields = self.report_fields(cx);
            return ModalFrame::new(fl!("app-modal-install-to-play-report-shared-instance-header"))
                .width(px(816.))
                .closable(!submitting)
                .child(div().pb(px(8.)).child(fields))
                .actions(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            Button::new("report-cancel")
                                .label(fl!("app-instance-add-server-cancel"))
                                .icon("x")
                                .kind(ButtonKind::Outlined(None))
                                .disabled(submitting)
                                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        )
                        .child(
                            Button::new("report-submit")
                                .label(fl!("button-report"))
                                .kind(ButtonKind::Colored(ButtonColor::Brand))
                                .disabled(!can_submit)
                                .when(submitting, |b| b.custom(spinner("report-spinner", px(20.), t.accent_contrast)))
                                .when(!submitting, |b| b.icon("send"))
                                .on_click(cx.listener(|this, _, _, cx| this.submit_report(cx))),
                        ),
                )
                .into_any_element();
        }
        let external = !self.preview.external_files.is_empty();
        let right = if external {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Button::new("install-anyway")
                        .label(fl!("app-instance-shared-instance-already-installed-install-anyway"))
                        .kind(ButtonKind::Quiet((!self.offer_sandbox).then_some(ButtonColor::Orange)))
                        .on_click(cx.listener(|this, _, _, cx| this.accept(false, cx))),
                )
                .child(if self.offer_sandbox {
                    Button::new("install-sandbox")
                        .label(fl!("app-modal-install-to-play-sandbox-and-install"))
                        .icon("shield-check")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .on_click(cx.listener(|this, _, _, cx| this.accept(true, cx)))
                } else {
                    Button::new("install-dont")
                        .label(fl!("app-modal-install-to-play-external-files-dont-install"))
                        .icon("ban")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel(cx)))
                })
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Button::new("install-cancel")
                        .label(fl!("app-instance-add-server-cancel"))
                        .icon("x")
                        .kind(ButtonKind::Outlined(None))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                )
                .child(
                    Button::new("install-confirm")
                        .label(fl!("app-modal-install-to-play-install-button"))
                        .icon("download")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .on_click(cx.listener(|this, _, _, cx| this.accept(false, cx))),
                )
        };
        let intro = self.intro(cx);
        let summary = self.summary(fl!("app-modal-install-to-play-shared-instance"), cx);
        ModalFrame::new(fl!("app-modal-install-to-play-header"))
            .width(px(544.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(intro)
                    .child(summary)
                    .when(external, |el| el.child(self.external_files(cx)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                Button::new("install-report")
                                    .label(fl!("button-report"))
                                    .icon("report")
                                    .kind(ButtonKind::Quiet(Some(ButtonColor::Red)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.report_mode = true;
                                        cx.notify();
                                    })),
                            )
                            .child(right),
                    ),
            )
            .into_any_element()
    }
}

#[derive(Clone)]
struct ContentRow {
    title: String,
    file_name: String,
    icon_url: Option<String>,
    version: Option<String>,
    project_type: String,
}

/// `ManagedContentModal` titled "Shared instance content", filled by
/// `useSharedInstancePreviewContent`: external files, then the projects of the shared versions.
struct ContentModal {
    name: String,
    icon_url: Option<String>,
    rows: Option<Vec<ContentRow>>,
    active: usize,
    search: Entity<TextInput>,
}

fn content_types() -> [(&'static str, String); 5] {

    [
        ("mod", fl!("app-browse-project-type-mods")),
        ("resourcepack", fl!("app-browse-project-type-resource-packs")),
        ("shader", fl!("app-browse-project-type-shaders")),
        ("datapack", fl!("app-browse-project-type-data-packs")),
        ("modpack", fl!("app-browse-project-type-modpacks")),
    ]

}

impl ContentModal {
    fn open(preview: SharedInstanceInstallPreview, cx: &mut App) {
        let modal = cx.new(|cx| {
            let search = cx.new(|cx| TextInput::new(fl!("label-search"), cx));
            cx.observe(&search, |_, _, cx| cx.notify()).detach();
            let versions = preview.content_version_ids.clone();
            let external = preview.external_files.clone();
            let task = crate::backend::run(async move {
                let mut ids: Vec<&str> = versions.iter().map(String::as_str).collect();
                ids.sort();
                ids.dedup();
                let versions = if ids.is_empty() {
                    Vec::new()
                } else {
                    theseus::cache::get_version_many(&ids, Some(theseus::prelude::CacheBehaviour::MustRevalidate)).await?
                };
                let mut project_ids: Vec<&str> = versions.iter().map(|v| v.project_id.as_str()).collect();
                project_ids.sort();
                project_ids.dedup();
                let projects = if project_ids.is_empty() {
                    Vec::new()
                } else {
                    theseus::cache::get_project_many(&project_ids, Some(theseus::prelude::CacheBehaviour::MustRevalidate))
                        .await?
                };
                let mut rows: Vec<ContentRow> = external
                    .into_iter()
                    .map(|f| ContentRow {
                        title: f.file_name.clone(),
                        file_name: f.file_name,
                        icon_url: None,
                        version: None,
                        project_type: f.file_type,
                    })
                    .collect();
                rows.extend(versions.iter().map(|version| {
                    let project = projects.iter().find(|p| p.id == version.project_id);
                    let file_name = version
                        .files
                        .first()
                        .map(|f| f.filename.clone())
                        .or_else(|| project.map(|p| p.title.clone()))
                        .unwrap_or_else(|| version.name.clone());
                    ContentRow {
                        title: project.map(|p| p.title.clone()).unwrap_or_else(|| version.name.clone()),
                        file_name,
                        icon_url: project.and_then(|p| p.icon_url.clone()),
                        version: Some(version.version_number.clone()),
                        project_type: project.map(|p| p.project_type.clone()).unwrap_or_else(|| "mod".into()),
                    }
                }));
                Ok(rows)
            });
            cx.spawn(async move |this, cx| {
                let rows = task.await.unwrap_or_else(|error| {
                    tracing::error!("Failed to load shared instance contents: {error:#}");
                    Vec::new()
                });
                this.update(cx, |this: &mut Self, cx| {
                    this.active = content_types()
                        .iter()
                        .position(|(kind, _)| rows.iter().any(|r| r.project_type == *kind))
                        .unwrap_or(0);
                    this.rows = Some(rows);
                    cx.notify();
                })
            })
            .detach();
            Self { name: preview.name.clone(), icon_url: preview.icon_url.clone(), rows: None, active: 0, search }
        });
        open_modal(modal, cx);
    }
}

impl Render for ContentModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let title = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(Avatar::new(AvatarSource::from_icon(self.icon_url.as_deref()), px(48.)).tint_by(self.name.clone()))
            .child(
                div()
                    .text_size(px(24.))
                    .line_height(px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.contrast)
                    .child(fl!("app-modal-install-to-play-shared-instance-content")),
            );
        let body: AnyElement = match &self.rows {
            None => div()
                .h(px(240.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(spinner("shared-content-loading", px(24.), t.secondary))
                .child(div().text_color(t.secondary).child(fl!("instances-managed-content-modal-loading")))
                .into_any_element(),
            Some(rows) => {
                let types: Vec<usize> = (0..content_types().len())
                    .filter(|i| rows.iter().any(|r| r.project_type == content_types()[*i].0))
                    .collect();
                let active = content_types()[self.active].0;
                let query = self.search.read(cx).text().to_lowercase();
                let mut visible: Vec<&ContentRow> = rows
                    .iter()
                    .filter(|r| r.project_type == active)
                    .filter(|r| {
                        query.is_empty() || r.title.to_lowercase().contains(&query) || r.file_name.to_lowercase().contains(&query)
                    })
                    .collect();
                visible.sort_by_key(|r| r.title.to_lowercase());
                let selected = types.iter().position(|i| *i == self.active).unwrap_or(0);
                let mut tabs = crate::ui::Tabs::new("shared-content-types", selected).style(crate::ui::TabsStyle::Toolbar);
                for i in &types {
                    tabs = tabs.tab(content_types()[*i].1.clone(), None);
                }
                let weak = cx.weak_entity();
                let ids = types.clone();
                let tabs = tabs.on_select(move |i, _, _, cx| {
                    let kind = ids[i];
                    let _ = weak.update(cx, |this, cx| {
                        this.active = kind;
                        cx.notify();
                    });
                });
                let mut list = div().flex().flex_col();
                if visible.is_empty() {
                    list = list.child(
                        div().h(px(160.)).flex().items_center().justify_center().text_color(t.secondary).child(
                            if rows.is_empty() {
                                fl!("instances-managed-content-modal-empty-description")
                            } else {
                                fl!("instances-managed-content-modal-no-results")
                            },
                        ),
                    );
                }
                for row in visible {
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
                                    .child(match &row.icon_url {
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
                                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(row.title.clone())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .children(row.version.clone().map(|v| {
                                        div().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(v)
                                    }))
                                    .child(div().truncate().text_color(t.secondary).child(row.file_name.clone())),
                            ),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .px(px(24.))
                            .pb(px(16.))
                            .when(types.len() > 1, |el| el.child(tabs))
                            .child(crate::ui::InputFrame::new(&self.search).icon("search")),
                    )
                    .child(list)
                    .into_any_element()
            }
        };
        ModalFrame::new(fl!("app-modal-install-to-play-shared-instance-content")).title_element(title).width(px(928.)).flush_scroll().child(body)
    }
}
