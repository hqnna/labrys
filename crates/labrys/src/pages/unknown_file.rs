//! `UnknownFileWarningModal` and `UnknownFileSandboxNotice`, with the sandbox helpers behind
//! "Sandbox and install" (`features/sandbox/use-offer-sandbox.ts`, `enable-instance-sandbox.ts`).

use std::future::Future;

use gpui::{
    AnyElement, App, AppContext as _, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use theseus::install::InstallJobSnapshot;
use theseus::prelude::{SandboxMode, SandboxOverrides};

use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    Admonition, AdmonitionKind, Button, ButtonColor, ButtonKind, Checkbox, ModalFrame, ScrollbarStyle, close_modal,
    icon_sized, open_modal, with_scrollbar,
};

pub const SANDBOX_HELP_URL: &str = "https://support.modrinth.com/en/articles/18689688-understanding-sandboxing";

/// `useOfferSandbox`: offer "Sandbox and install" when sandboxing works here and the effective
/// mode (the instance's override, else the app default) is "never". The original also hides it
/// behind the developer-only `sandbox_install_ctas` feature flag, which Labrys doesn't have.
pub fn offer_sandbox(overrides: Option<SandboxOverrides>) -> impl Future<Output = bool> {
    let task = crate::backend::run(async move {
        let settings = theseus::settings::get().await?;
        let unavailable = theseus::settings::sandbox_unavailable_reason().await?;
        let mode = overrides.and_then(|o| o.mode).unwrap_or(settings.sandbox.mode);
        Ok(unavailable.is_none() && mode == SandboxMode::Never)
    });
    async move { task.await.unwrap_or(false) }
}

/// `enableInstanceSandbox`: switches the instance's sandbox to "unrecognized".
pub async fn enable_instance_sandbox(instance_id: String) -> anyhow::Result<()> {
    crate::backend::run(async move {
        let Some(meta) = theseus::instance::get(&instance_id).await? else { return Ok(()) };
        let mut sandbox = meta.launch_overrides.sandbox.clone();
        sandbox.mode = Some(SandboxMode::Unrecognized);
        let patch = theseus::prelude::EditInstance {
            launch_overrides: Some(theseus::prelude::InstanceLaunchOverridesPatch {
                sandbox: Some(sandbox),
                ..Default::default()
            }),
            ..Default::default()
        };
        theseus::instance::edit(&instance_id, patch).await?;
        Ok(())
    })
    .await
}

/// `installJobInstanceId`.
pub fn install_job_instance_id(job: &InstallJobSnapshot) -> Option<String> {
    job.instance_id.clone().or_else(|| match &job.target {
        theseus::install::model::InstallTarget::NewInstance { instance_id } => instance_id.clone(),
        theseus::install::model::InstallTarget::ExistingInstance { instance_id } => Some(instance_id.clone()),
    })
}

/// `enableInstallJobSandbox`.
pub async fn enable_install_job_sandbox(job: &InstallJobSnapshot) -> anyhow::Result<()> {
    match install_job_instance_id(job) {
        Some(id) => enable_instance_sandbox(id).await,
        None => Ok(()),
    }
}

/// `UnknownFileSandboxNotice`.
pub fn sandbox_notice(t: &Theme) -> AnyElement {
    let link = t.link;
    div()
        .flex()
        .w_full()
        .flex_col()
        .gap(px(4.))
        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("unknown-file-sandbox-notice-title")))
        .child(div().line_height(px(24.)).text_color(t.base).child(
            fl!("unknown-file-sandbox-notice-description"),
        ))
        .child(
            div()
                .id("sandbox-notice-learn-more")
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .text_color(link)
                .hover(|s| s.underline())
                .on_click(|_, _, _| {
                    let _ = open::that_detached(SANDBOX_HELP_URL);
                })
                .child(fl!("unknown-file-sandbox-notice-learn-more"))
                .child(icon_sized("external", px(16.), link)),
        )
        .into_any_element()
}

/// The table of unrecognized files (`Table` in a `ScrollFade`, 242px tall at most).
pub fn files_table(id: &'static str, names: &[String], window: &mut Window, cx: &mut App) -> AnyElement {
    let t = cx.theme().clone();
    let last = names.len().saturating_sub(1);
    // The bordered table scrolls inside the rounded clip, so the scrollbar sits beside its border.
    let table = div()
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
                .child(fl!("unknown-file-warning-modal-unrecognized-files")),
        )
        .children(names.iter().enumerate().map(|(i, name)| {
            div()
                .when(i == last, |el| el.rounded_b(px(15.)))
                .h(px(48.))
                .flex()
                .items_center()
                .px(px(16.))
                .border_t_1()
                .border_color(t.surface_4)
                .bg(if i % 2 == 0 { t.surface_2 } else { t.surface_1_5 })
                .child(div().truncate().text_color(t.base).child(name.clone()))
        }));
    let scroller = div().id(id).w_full().max_h(px(242.)).overflow_y_scroll().rounded(px(16.)).child(table);
    with_scrollbar(scroller, (id, 1usize), None, ScrollbarStyle::Native, window, cx).into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Modpack,
    Mod,
}

/// What the user picked. Closing the modal any other way cancels.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Cancel,
    Continue { dont_show_again: bool },
    Sandbox,
}

type OnDone = Box<dyn FnOnce(Choice, &mut App)>;

/// `UnknownFileWarningModal`.
pub struct UnknownFileWarning {
    mode: Mode,
    file_name: String,
    files: Vec<String>,
    offer_sandbox: bool,
    dont_show_again: bool,
    choice: Choice,
    on_done: Option<OnDone>,
    _release: Option<Subscription>,
}

impl UnknownFileWarning {
    /// Opens the warning; `on_done` runs with the choice once it closes.
    pub fn show(
        mode: Mode,
        file_name: String,
        files: Vec<String>,
        offer_sandbox: bool,
        on_done: impl FnOnce(Choice, &mut App) + 'static,
        cx: &mut App,
    ) {
        let modal = cx.new(|cx| {
            let release = cx.on_release(|this: &mut Self, cx| {
                if let Some(on_done) = this.on_done.take() {
                    on_done(this.choice, cx);
                }
            });
            Self {
                mode,
                file_name,
                files,
                offer_sandbox,
                dont_show_again: false,
                choice: Choice::Cancel,
                on_done: Some(Box::new(on_done)),
                _release: Some(release),
            }
        });
        open_modal(modal, cx);
    }

    fn finish(&mut self, choice: Choice, cx: &mut Context<Self>) {
        self.choice = choice;
        close_modal(cx);
    }
}

impl Render for UnknownFileWarning {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let modpack = self.mode == Mode::Modpack;
        let offer = self.offer_sandbox;
        let body = if modpack {
            fl!("unknown-file-warning-modal-modpack-warning-body")
        } else {
            fl!("unknown-file-warning-modal-mod-warning-body")
        };
        let name_len = self.file_name.len();
        let files = modpack.then(|| files_table("unknown-file-list", &self.files, window, cx));
        let dont_show_again = self.dont_show_again;
        ModalFrame::new(fl!("unknown-file-warning-modal-header")).width(px(544.)).child(
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(24.))
                .child(
                    div().w_full().child(
                        Admonition::new(AdmonitionKind::Warning)
                            .header(if modpack { fl!("unknown-file-warning-modal-modpack-warning-title") } else { fl!("unknown-file-warning-modal-mod-warning-title") })
                            .child(gpui::StyledText::new(format!("{}{body}", self.file_name)).with_highlights([(
                                0..name_len,
                                gpui::HighlightStyle {
                                    font_weight: Some(FontWeight::MEDIUM),
                                    color: Some(t.contrast),
                                    ..Default::default()
                                },
                            )])),
                    ),
                )
                .when(!offer, |el| {
                    el.child(
                        div()
                            .w_full()
                            .line_height(px(24.))
                            .text_color(t.base)
                            .child(fl!("unknown-file-warning-modal-reviewed-files")),
                    )
                })
                .children(files)
                .when(offer, |el| el.child(sandbox_notice(&t)))
                .when(!offer, |el| {
                    el.child(
                        div()
                            .w_full()
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(24.))
                            .text_color(t.orange)
                            .child(fl!("unknown-file-warning-modal-malware-warning")),
                    )
                    .when(!modpack, |el| {
                        el.child(
                            div().w_full().child(
                                Checkbox::new("unknown-file-dont-show", dont_show_again)
                                    .label(fl!("unknown-file-warning-modal-dont-show-again"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dont_show_again = !this.dont_show_again;
                                        cx.notify();
                                    })),
                            ),
                        )
                    })
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            Button::new("unknown-file-install-anyway")
                                .label(fl!("unknown-file-warning-modal-install-anyway"))
                                .kind(ButtonKind::Quiet((!offer).then_some(ButtonColor::Orange)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let dont_show_again = !this.offer_sandbox && this.dont_show_again;
                                    this.finish(Choice::Continue { dont_show_again }, cx);
                                })),
                        )
                        .child(if offer {
                            Button::new("unknown-file-sandbox")
                                .label(fl!("unknown-file-warning-modal-sandbox-and-install"))
                                .icon("shield-check")
                                .kind(ButtonKind::Colored(ButtonColor::Brand))
                                .on_click(cx.listener(|this, _, _, cx| this.finish(Choice::Sandbox, cx)))
                        } else {
                            Button::new("unknown-file-dont-install")
                                .label(fl!("unknown-file-warning-modal-dont-install"))
                                .icon("ban")
                                .kind(ButtonKind::Colored(ButtonColor::Brand))
                                .on_click(cx.listener(|this, _, _, cx| this.finish(Choice::Cancel, cx)))
                        }),
                ),
        )
    }
}

/// Turns the unknown-file warning off (`warn_on_unknown_modpacks = false`), for "Don't show this
/// warning again".
pub fn disable_warning(cx: &mut App) {
    let task = crate::backend::run(async {
        let mut settings = theseus::settings::get().await?;
        settings.warn_on_unknown_modpacks = false;
        theseus::settings::set(settings).await
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            if let Err(error) = result {
                crate::ui::notify_error(cx, &error);
            }
            crate::shell::store(cx).update(cx, |store, cx| store.refresh_settings(cx));
        });
    })
    .detach();
}
