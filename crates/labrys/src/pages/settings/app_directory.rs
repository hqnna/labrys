//! "App directory" in Settings > Resource management
//! (`resource-management-settings/app-directory`): the current directory, a pending move, and the
//! "Change app directory" modal. The move itself runs on the next launch
//! (`DirectoryInfo::move_launcher_directory`), so changing the directory saves `custom_dir` and
//! optionally restarts the app.

use gpui::{
    Anchor, App, AppContext as _, ClickEvent, ClipboardItem, Context, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Render, StatefulInteractiveElement, Styled, WeakEntity, Window,
    div, prelude::FluentBuilder as _, px,
};

use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    Admonition, AdmonitionKind, Button, ButtonColor, ButtonKind, MenuItem, ModalFrame, Toast, ToastKind,
    close_modal, icon_sized, notify, notify_error, open_menu, open_modal_with_backdrop, DANGER_BACKDROP,
};

const CASE_INSENSITIVE: bool = cfg!(windows);

/// `paths.ts`: `normalizePath`.
fn normalize_path(path: &str, case_insensitive: bool) -> String {
    let normalized = path.replace('\\', "/");
    let normalized = normalized.trim_end_matches('/');
    if case_insensitive { normalized.to_lowercase() } else { normalized.to_string() }
}

/// `isNestedPath`: either path is inside the other.
fn is_nested_path(first: &str, second: &str) -> bool {
    first.starts_with(&format!("{second}/")) || second.starts_with(&format!("{first}/"))
}

/// `isDriveRoot`: the top of a drive or a mount point.
fn is_drive_root(path: &str) -> bool {
    let normalized = normalize_path(path, false);
    let parts: Vec<&str> = normalized.split('/').collect();
    let named = |part: &str| !part.is_empty();
    let windows_drive = {
        let bytes = normalized.as_bytes();
        bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
    };
    normalized.is_empty()
        || windows_drive
        || matches!(parts.as_slice(), ["", "Volumes" | "mnt", name] if named(name))
        || matches!(parts.as_slice(), ["", "media", user, name] if named(user) && named(name))
        || matches!(parts.as_slice(), ["", "run", "media", user, name] if named(user) && named(name))
}

/// `useCopyPath`.
fn copy_path(path: &str, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(path.to_string()));
    notify(
        cx,
        Toast::new(ToastKind::Success, fl!("app-settings-resource-management-app-directory-path-copied-title")).text(fl!("app-settings-resource-management-app-directory-path-copied-text")),
    );
}

/// A large full-width button showing a path (`Button size="lg" class="w-full !justify-between"`).
fn path_button(
    id: impl Into<ElementId>,
    text: String,
    placeholder: bool,
    trailing: &str,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    t: &Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .w_full()
        .h(px(40.))
        .px(px(16.))
        .rounded(px(12.))
        .bg(t.surface_4)
        .when(disabled, |el| el.opacity(0.5))
        .when(!disabled, |el| {
            el.cursor_pointer().hover(|s| s.bg(t.hover(t.surface_4))).on_click(on_click)
        })
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if placeholder { t.secondary } else { t.base })
                .child(text),
        )
        .child(div().flex_none().child(icon_sized(trailing, px(20.), t.secondary)))
}

/// `SplitButton`: the main button joined to a dropdown button (`ButtonGroup`).
fn split_button(main: Button, menu: Button) -> gpui::Div {
    div().flex().items_center().gap(px(1.)).child(main.square_right()).child(menu.square_left())
}

/// `useAppDirectory` plus the section's card (`app-directory/index.vue`).
pub struct AppDirectory {
    /// The saved `custom_dir` and `prev_custom_dir`, which the settings modal mirrors.
    pub custom_dir: Option<String>,
    pub prev_custom_dir: Option<String>,
    default_dir: Option<String>,
    busy: bool,
}

impl AppDirectory {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self { custom_dir: None, prev_custom_dir: None, default_dir: None, busy: false };
        let task = crate::backend::run(async { theseus::settings::default_app_directory().await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(dir) => {
                    this.default_dir = Some(dir.to_string_lossy().into_owned());
                    cx.notify();
                }
                Err(error) => notify_error(cx, &error),
            });
        })
        .detach();
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(async { theseus::settings::get().await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(settings) => {
                        this.custom_dir = settings.custom_dir;
                        this.prev_custom_dir = settings.prev_custom_dir;
                    }
                    Err(error) => notify_error(cx, &error),
                }
                cx.notify();
            });
            cx.update(|cx| crate::shell::store(cx).update(cx, |store, cx| store.refresh_settings(cx)));
        })
        .detach();
    }

    fn current_dir(&self) -> Option<String> {
        self.prev_custom_dir.clone().or_else(|| self.custom_dir.clone())
    }

    fn pending_dir(&self) -> Option<String> {
        match (&self.prev_custom_dir, &self.custom_dir) {
            (Some(prev), Some(custom)) if prev != custom => Some(custom.clone()),
            _ => None,
        }
    }

    fn is_default_dir(&self) -> bool {
        match (self.current_dir(), &self.default_dir) {
            (Some(current), Some(default)) => {
                normalize_path(&current, CASE_INSENSITIVE) == normalize_path(default, CASE_INSENSITIVE)
            }
            _ => true,
        }
    }

    /// Saves the new `custom_dir`, then restarts so the move runs, if asked to.
    fn change_directory(&mut self, directory: String, restart_now: bool, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let task = crate::backend::run(async move {
            let mut settings = theseus::settings::get().await?;
            settings.custom_dir = Some(directory);
            theseus::settings::set(settings).await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) if restart_now => cx.restart(),
                    Ok(()) => {}
                    Err(error) => notify_error(cx, &error),
                }
                this.load(cx);
            });
        })
        .detach();
    }

    fn cancel_move(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let task =
            crate::backend::run(async { theseus::settings::cancel_directory_change(crate::APP_IDENTIFIER).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                if let Err(error) = result {
                    notify_error(cx, &error);
                }
                this.load(cx);
            });
        })
        .detach();
    }

    fn show_modal(&self, locked_dir: Option<String>, cx: &mut Context<Self>) {
        let Some(current_dir) = self.current_dir() else { return };
        let owner = cx.weak_entity();
        let locked = locked_dir.is_some();
        let modal = cx.new(|_| ChangeDirectoryModal { owner, current_dir, new_dir: locked_dir, locked });
        open_modal_with_backdrop(modal, DANGER_BACKDROP, cx);
    }
}

impl Render for AppDirectory {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let current = self.current_dir();
        let busy = self.busy;
        let open_label = if cfg!(target_os = "macos") {
            fl!("app-settings-resource-management-app-directory-open-in-finder")
        } else if cfg!(windows) {
            fl!("app-settings-resource-management-app-directory-open-in-explorer")
        } else {
            fl!("app-settings-resource-management-app-directory-open-folder")
        };
        let open_dir = current.clone();
        let change = |id: &'static str| {
            Button::new(id).label(fl!("app-settings-resource-management-app-directory-change")).icon("folder-search")
        };
        let change_button = if self.is_default_dir() {
            change("change-app-dir")
                .disabled(current.is_none() || busy)
                .on_click(cx.listener(|this, _, _, cx| this.show_modal(None, cx)))
                .into_any_element()
        } else {
            let weak = cx.weak_entity();
            split_button(
                change("change-app-dir").disabled(busy).on_click(cx.listener(|this, _, _, cx| this.show_modal(None, cx))),
                Button::new("change-app-dir-more")
                    .icon("dropdown")
                    .tooltip(fl!("app-settings-resource-management-app-directory-more-change-options"))
                    .disabled(busy)
                    .on_click(move |event, _, cx| {
                        let weak = weak.clone();
                        let item = MenuItem::new(fl!("app-settings-resource-management-app-directory-change-to-default"), move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if let Some(default) = this.default_dir.clone() {
                                    this.show_modal(Some(default), cx);
                                }
                            });
                        })
                        .icon("undo");
                        open_menu(event.position(), Anchor::TopRight, vec![item], cx);
                    }),
            )
            .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_3)
            .when_some(current.clone(), |el, dir| {
                let copied = dir.clone();
                el.child(path_button("app-dir", dir, false, "clipboard-copy", false, move |_, _, cx| copy_path(&copied, cx), &t))
            })
            .when_some(self.pending_dir(), |el, pending| {
                el.child(
                    Admonition::new(AdmonitionKind::Warning)
                        .child(fl!("app-settings-resource-management-app-directory-pending", path = pending.clone()))
                        .actions(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.))
                                .child(
                                    Button::new("cancel-app-dir-move")
                                        .label(fl!("app-settings-resource-management-app-directory-cancel-move"))
                                        .icon("x")
                                        .kind(ButtonKind::Outlined(None))
                                        .disabled(busy)
                                        .on_click(cx.listener(|this, _, _, cx| this.cancel_move(cx))),
                                )
                                .child(
                                    Button::new("app-dir-move-now")
                                        .label(fl!("app-settings-resource-management-app-directory-move-now"))
                                        .icon("refresh-cw")
                                        .kind(ButtonKind::Colored(ButtonColor::Red))
                                        .disabled(busy)
                                        .on_click(|_, _, cx| cx.restart()),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        Button::new("open-app-dir")
                            .label(open_label)
                            .icon("folder-open")
                            .disabled(current.is_none())
                            .on_click(move |_, _, cx| {
                                if let Some(dir) = &open_dir {
                                    cx.open_with_system(std::path::Path::new(dir));
                                }
                            }),
                    )
                    .child(change_button),
            )
    }
}

/// `change-directory-modal.vue`.
struct ChangeDirectoryModal {
    owner: WeakEntity<AppDirectory>,
    current_dir: String,
    new_dir: Option<String>,
    /// Opened from "Change to default", so the new directory is fixed.
    locked: bool,
}

impl ChangeDirectoryModal {
    fn instances_running(cx: &App) -> bool {
        !crate::shell::store(cx).read(cx).processes.is_empty()
    }

    fn same_as_current(&self) -> bool {
        self.new_dir.as_deref().map(|dir| normalize_path(dir, CASE_INSENSITIVE))
            == Some(normalize_path(&self.current_dir, CASE_INSENSITIVE))
    }

    fn nested(&self) -> bool {
        self.new_dir.as_deref().is_some_and(|dir| {
            !self.same_as_current()
                && is_nested_path(
                    &normalize_path(dir, CASE_INSENSITIVE),
                    &normalize_path(&self.current_dir, CASE_INSENSITIVE),
                )
        })
    }

    fn can_move(&self, cx: &App) -> bool {
        self.new_dir.is_some() && !self.same_as_current() && !self.nested() && !Self::instances_running(cx)
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(fl!("app-settings-resource-management-app-directory-modal-picker-title").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                this.new_dir = Some(path.to_string_lossy().into_owned());
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm(&mut self, restart_now: bool, cx: &mut Context<Self>) {
        let Some(directory) = self.new_dir.clone().filter(|_| self.can_move(cx)) else { return };
        close_modal(cx);
        let _ = self.owner.update(cx, |owner, cx| owner.change_directory(directory, restart_now, cx));
    }
}

impl Render for ChangeDirectoryModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let running = Self::instances_running(cx);
        let nested = self.nested();
        let drive_root = self.new_dir.as_deref().is_some_and(is_drive_root);
        let can_move = self.can_move(cx);
        let label = |text: String| div().line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(text);
        let message = |text: String, color| div().text_size(px(14.)).line_height(px(20.)).text_color(color).child(text);
        let current = self.current_dir.clone();
        let weak = cx.weak_entity();
        ModalFrame::new(fl!("app-settings-resource-management-app-directory-modal-header"))
            .width(px(560.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(
                        Admonition::new(AdmonitionKind::Critical)
                            .header(fl!("app-settings-resource-management-app-directory-modal-admonition-header"))
                            .child(fl!("app-settings-resource-management-app-directory-modal-admonition-body")),
                    )
                    .child(
                        div().flex().flex_col().gap(px(8.)).child(label(fl!("app-settings-resource-management-app-directory-modal-current"))).child(path_button(
                            "app-dir-current",
                            current.clone(),
                            false,
                            "clipboard-copy",
                            false,
                            move |_, _, cx| copy_path(&current, cx),
                            &t,
                        )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(label(fl!("app-settings-resource-management-app-directory-modal-new")))
                            .child(path_button(
                                "app-dir-new",
                                self.new_dir.clone().unwrap_or_else(|| fl!("app-settings-resource-management-app-directory-modal-choose").into()),
                                self.new_dir.is_none(),
                                "folder-search",
                                self.locked,
                                move |_, _, cx| {
                                    let _ = weak.update(cx, |this, cx| this.browse(cx));
                                },
                                &t,
                            ))
                            .when(running || nested || drive_root, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .when(running, |el| {
                                            el.child(message(fl!("app-settings-resource-management-app-directory-modal-instances-running"), t.red))
                                        })
                                        .when(nested, |el| {
                                            el.child(message(fl!("app-settings-resource-management-app-directory-modal-nested"), t.red))
                                        })
                                        .when(!nested && drive_root, |el| {
                                            el.child(message(fl!("app-settings-resource-management-app-directory-modal-drive-root"), t.orange))
                                        }),
                                )
                            }),
                    ),
            )
            .actions({
                let weak = cx.weak_entity();
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("app-dir-cancel")
                            .label(fl!("app-java-detection-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(split_button(
                        Button::new("app-dir-move")
                            .label(fl!("app-settings-resource-management-app-directory-modal-move-and-restart"))
                            .icon("refresh-cw")
                            .kind(ButtonKind::Colored(ButtonColor::Red))
                            .disabled(!can_move)
                            .on_click(cx.listener(|this, _, _, cx| this.confirm(true, cx))),
                        Button::new("app-dir-move-more")
                            .icon("dropdown")
                            .tooltip(fl!("app-settings-resource-management-app-directory-modal-more-options"))
                            .kind(ButtonKind::Colored(ButtonColor::Red))
                            .disabled(!can_move)
                            .on_click(move |event, _, cx| {
                                let weak = weak.clone();
                                let item = MenuItem::new(fl!("app-settings-resource-management-app-directory-modal-move-later"), move |_, cx| {
                                    let _ = weak.update(cx, |this, cx| this.confirm(false, cx));
                                })
                                .icon("clock");
                                open_menu(event.position(), Anchor::TopRight, vec![item], cx);
                            }),
                    ))
            })
    }
}
