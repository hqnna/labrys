//! Port of `ErrorModal.vue` and `use-error.js` (`handleSevereError`), without the
//! original's "Get support" link and support-chat text.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, AppContext as _, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::{
    Button, ButtonColor, ButtonKind, ButtonSize, MarkdownDoc, MarkdownView, ModalFrame, close_modal, icon_sized,
    notify_error, open_locked_modal, open_modal,
};
use crate::theme::ActiveTheme as _;

const BODY_WIDTH: f32 = 550.;

/// Extra information some error kinds act on, like the original's `context`.
#[derive(Default, Clone)]
pub struct ErrorContext {
    pub instance_id: Option<String>,
}

#[derive(Clone)]
enum Kind {
    Unknown,
    MinecraftAuth { network: bool, hosts_file: bool },
    DirectoryMove { read_only: bool, no_space: bool },
    NoLoaderVersion { instance_id: Option<String> },
    StateInit,
}

type Action = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct ErrorModal {
    title: SharedString,
    kind: Kind,
    /// A friendlier explanation shown above the kind's own text.
    message: Option<SharedString>,
    debug: SharedString,
    closable: bool,
    /// "Try signing in again" for Minecraft sign-in errors.
    retry: Option<Action>,
    collapsed: bool,
    copied: bool,
    busy: bool,
}

/// `handleSevereError`: logs `error` and shows it in the error modal (or the
/// "Minecraft required" modal for `not_logged_in`).
pub fn handle_severe_error(error: &anyhow::Error, cx: &mut App) {
    show_error(error, ErrorContext::default(), cx);
}

/// `useError().showError(error, context)`.
pub fn show_error(error: &anyhow::Error, context: ErrorContext, cx: &mut App) {
    tracing::error!("{error:#}");
    let code = theseus::error_code(error);
    if code == "not_logged_in" {
        let view = cx.new(|_| crate::pages::instance::MinecraftRequiredModal);
        open_modal(view, cx);
        return;
    }
    let debug: SharedString = format!("{error:#}").into();
    let (title, kind) = if code.starts_with("minecraft_auth_") {
        (
            "Unable to sign in to Minecraft",
            Kind::MinecraftAuth {
                network: code == "minecraft_auth_network",
                hosts_file: code == "minecraft_auth_connection_refused",
            },
        )
    } else if code.starts_with("directory_move_") {
        (
            "Could not change app directory",
            Kind::DirectoryMove {
                read_only: code == "directory_move_permission_denied",
                no_space: code == "directory_move_no_space",
            },
        )
    } else if code == "no_loader_version" {
        ("No loader selected", Kind::NoLoaderVersion { instance_id: context.instance_id })
    } else {
        ("An error occurred", Kind::Unknown)
    };
    let retry: Option<Action> = matches!(kind, Kind::MinecraftAuth { .. })
        .then(|| Rc::new(crate::pages::accounts::minecraft_sign_in) as Action);
    open(ErrorModal::new(title, kind, None, debug, retry), true, cx);
}

/// The startup failure (`source: 'state_init'`), which can't be closed. A failed app directory
/// move gets its own help and actions, like `showError` checks the code before the source.
pub fn show_state_init_error(debug: impl Into<SharedString>, code: Option<&str>, cx: &mut App) {
    let (title, kind) = match code {
        Some(code) if code.starts_with("directory_move_") => (
            "Could not change app directory",
            Kind::DirectoryMove {
                read_only: code == "directory_move_permission_denied",
                no_space: code == "directory_move_no_space",
            },
        ),
        _ => ("Error initializing Monolith", Kind::StateInit),
    };
    open(ErrorModal::new(title, kind, None, debug.into(), None), false, cx);
}

/// A sign-in failure with a friendlier `message`. Minecraft errors (`retry` given) get the
/// original's Minecraft sign-in help and "Try signing in again".
pub fn show_sign_in_error(
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    error: &anyhow::Error,
    retry: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    cx: &mut App,
) {
    tracing::error!("Sign-in failed: {error:#}");
    let code = theseus::error_code(error);
    let kind = if retry.is_some() {
        Kind::MinecraftAuth {
            network: matches!(code, "minecraft_auth_network" | "network_error"),
            hosts_file: code == "minecraft_auth_connection_refused",
        }
    } else {
        Kind::Unknown
    };
    let modal = ErrorModal::new(title.into(), kind, Some(message.into()), format!("{error:#}").into(), retry);
    open(modal, true, cx);
}

fn open(modal: ErrorModal, closable: bool, cx: &mut App) {
    let view = cx.new(|_| ErrorModal { closable, ..modal });
    if closable { open_modal(view, cx) } else { open_locked_modal(view, cx) }
}

impl ErrorModal {
    fn new(
        title: impl Into<SharedString>,
        kind: Kind,
        message: Option<SharedString>,
        debug: SharedString,
        retry: Option<Action>,
    ) -> Self {
        Self {
            title: title.into(),
            kind,
            message,
            debug,
            closable: true,
            retry,
            collapsed: false,
            copied: false,
            busy: false,
        }
    }

    fn has_debug_info(&self) -> bool {
        match self.kind {
            Kind::Unknown => self.message.as_ref().is_some_and(|m| *m != self.debug),
            _ => true,
        }
    }

    fn copy_debug_info(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.debug.to_string()));
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |modal, cx| {
                modal.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn repair_instance(&mut self, id: String, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let task = crate::backend::run(async move { theseus::install::install_existing_instance(id, false).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |modal, cx| {
                modal.busy = false;
                match result {
                    Ok(_) => close_modal(cx),
                    Err(error) => handle_severe_error(&error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_directory_change(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(async {
            theseus::settings::cancel_directory_change(crate::APP_IDENTIFIER).await
        });
        cx.spawn(async move |_, cx| match task.await {
            Ok(()) => {
                let _ = cx.update(|cx| cx.restart());
            }
            Err(error) => {
                let _ = cx.update(|cx| notify_error(cx, &error));
            }
        })
        .detach();
    }
}

fn markdown(id: &str, source: &str) -> MarkdownView {
    MarkdownView::new(SharedString::from(id.to_string()), &MarkdownDoc::parse(source), px(BODY_WIDTH))
}

/// `.cta-button`: a centered row of buttons between the text.
fn cta() -> gpui::Div {
    div().flex().items_center().justify_center().gap(px(8.)).p(px(8.))
}

impl Render for ErrorModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let mut body = div().flex().flex_col().w(px(BODY_WIDTH));

        if let Some(message) = &self.message
            && !matches!(self.kind, Kind::MinecraftAuth { network: true, .. } | Kind::MinecraftAuth { hosts_file: true, .. })
        {
            body = body.child(markdown("error-message", message));
        }

        match self.kind.clone() {
            Kind::MinecraftAuth { network, hosts_file } => {
                let retry = self.retry.clone();
                let retry_button = |id: &'static str, label: &'static str| {
                    let retry = retry.clone();
                    Button::new(id)
                        .label(label)
                        .icon("log-in")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .on_click(move |_, window, cx| {
                            close_modal(cx);
                            if let Some(retry) = &retry {
                                retry(window, cx);
                            }
                        })
                };
                if network {
                    body = body.child(markdown(
                        "error-network",
                        "### Network issues\n\nIt looks like there were issues with Monolith connecting to Microsoft's servers. This is often the result of a poor connection, so we recommend trying again to see if it works.",
                    ));
                } else if hosts_file {
                    body = body.child(markdown(
                        "error-hosts",
                        "### Network issues\n\nMonolith tried to connect to Microsoft / Xbox / Minecraft services, but the remote server rejected the connection. This may indicate that these services are blocked by the hosts file.",
                    ));
                } else {
                    body = body
                        .child(markdown(
                            "error-account",
                            "### Try another Microsoft account\n\nDouble check you've signed in with the right account. You may own Minecraft on a different Microsoft account.",
                        ))
                        .child(cta().child(retry_button("error-try-another", "Try another account")))
                        .child(markdown(
                            "error-game-pass",
                            "### Using PC Game Pass, coming from Bedrock, or just bought the game?\n\nTry signing in with the [official Minecraft Launcher](https://www.minecraft.net/en-us/download) first. Once you're done, come back here and sign in!",
                        ));
                }
                body = body.child(cta().child(retry_button("error-try-again", "Try signing in again")));
            }
            Kind::DirectoryMove { read_only, no_space } => {
                let text = if read_only {
                    "### Change directory permissions\n\nIt looks like Monolith is unable to write to the directory you selected. Please adjust the permissions of the directory and try again or cancel the directory change."
                } else if no_space {
                    "### Not enough space\n\nIt looks like there is not enough space on the disk containing the directory you selected. Please free up some space and try again or cancel the directory change."
                } else {
                    "Monolith is unable to migrate to the new directory you selected. Please try again or cancel the directory change."
                };
                body = body.child(markdown("error-directory", text)).child(
                    cta()
                        .child(
                            Button::new("error-retry-directory")
                                .label("Retry directory change")
                                .icon("updated")
                                .on_click(|_, _, cx| cx.restart()),
                        )
                        .child(
                            Button::new("error-cancel-directory")
                                .label("Cancel directory change")
                                .icon("x")
                                .kind(ButtonKind::Colored(ButtonColor::Red))
                                .on_click(cx.listener(|modal, _, _, cx| modal.cancel_directory_change(cx))),
                        ),
                );
            }
            Kind::StateInit => {
                body = body.child(markdown(
                    "error-state-init",
                    "Monolith failed to load correctly. This may be because of a corrupted file, or because the app is missing crucial files.\n\nYou may be able to fix it through one of the following ways:\n\n- Ensuring you are connected to the internet, then try restarting the app.\n- Redownloading the app.",
                ));
            }
            Kind::NoLoaderVersion { instance_id } => {
                body = body
                    .child(markdown(
                        "error-no-loader",
                        "Monolith failed to find the loader version for this instance.\n\nTo resolve this, you need to repair the instance. Click the button below to do so.",
                    ))
                    .child(
                        cta().child(
                            Button::new("error-repair")
                                .label("Repair instance")
                                .icon("hammer")
                                .kind(ButtonKind::Colored(ButtonColor::Brand))
                                .disabled(self.busy || instance_id.is_none())
                                .on_click(cx.listener(move |modal, _, _, cx| {
                                    if let Some(id) = instance_id.clone() {
                                        modal.repair_instance(id, cx);
                                    }
                                })),
                        ),
                    );
            }
            Kind::Unknown => {
                if self.message.is_none() {
                    body = body.child(div().text_color(t.base).child(self.debug.clone()));
                }
            }
        }

        let has_debug = self.has_debug_info();
        let collapsed = self.collapsed;
        let debug_section = has_debug.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().w_full().h(px(1.)).bg(t.surface_5))
                .child(
                    div()
                        .id("error-debug-toggle")
                        .flex()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .py(px(16.))
                        .cursor_pointer()
                        .on_click(cx.listener(|modal, _, _, cx| {
                            modal.collapsed = !modal.collapsed;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .font_weight(FontWeight::EXTRA_BOLD)
                                .text_color(t.contrast)
                                .child(icon_sized("wrench", px(16.), t.contrast))
                                .child("Debug information"),
                        )
                        .child(icon_sized("dropdown", px(20.), t.secondary).with_transformation(
                            gpui::Transformation::rotate(gpui::radians(if collapsed { 0. } else { std::f32::consts::PI })),
                        )),
                )
                .when(!collapsed, |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .p(px(12.))
                            .rounded(px(16.))
                            .bg(t.surface_2)
                            .text_size(px(12.))
                            .child(
                                div()
                                    .id("error-debug-text")
                                    .max_h(px(240.))
                                    .overflow_y_scroll()
                                    .text_size(px(14.))
                                    .font_family("monospace")
                                    .text_color(t.base)
                                    .child(self.debug.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        Button::new("error-copy-debug")
                                            .label(if self.copied { "Copied" } else { "Inspect debug info" })
                                            .icon(if self.copied { "check" } else { "text-search" })
                                            .kind(ButtonKind::Outlined(None))
                                            .size(ButtonSize::Xs)
                                            .disabled(self.copied)
                                            .on_click(cx.listener(|modal, _, _, cx| modal.copy_debug_info(cx))),
                                    )
                                    .child(
                                        Button::new("error-backups")
                                            .label("Open backups folder")
                                            .icon("folder-open")
                                            .kind(ButtonKind::Outlined(None))
                                            .size(ButtonSize::Xs)
                                            .on_click(|_, _, cx| match theseus::prelude::app_db_backup_dir() {
                                                Ok(path) => {
                                                    let _ = std::fs::create_dir_all(&path);
                                                    let _ = open::that_detached(path);
                                                }
                                                Err(error) => notify_error(cx, &error),
                                            }),
                                    ),
                            ),
                    )
                })
        });

        ModalFrame::new(self.title.clone())
            .closable(self.closable)
            .width(px(BODY_WIDTH + 50.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(body)
                    .when(self.closable, |el| {
                        el.child(
                            div().flex().items_center().gap(px(8.)).child(
                                Button::new("error-close").label("Close").icon("x").on_click(|_, _, cx| close_modal(cx)),
                            ),
                        )
                    })
                    .children(debug_section),
            )
    }
}
