//! "Push update" (`SharedInstancePublishModal.vue` around `SharedFilesPublishModal.vue`): the
//! detected changes (`ContentDiffList`) and extra files to include, then `publish_shared_instance`.

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
    relative,
};
use theseus::instance::{SharedInstancePublishFile, SharedInstanceUpdateDiff, SharedInstanceUpdateDiffType};

/// [`SharedInstanceUpdateDiffType`] as a comparable value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Added,
    Removed,
    Updated,
    ModpackLinked,
    ModpackUpdated,
    ModpackUnlinked,
    GameVersionUpdated,
    LoaderUpdated,
    ConfigFilesUpdated,
}

fn kind(diff: &SharedInstanceUpdateDiff) -> Kind {
    match diff.type_ {
        SharedInstanceUpdateDiffType::Added => Kind::Added,
        SharedInstanceUpdateDiffType::Removed => Kind::Removed,
        SharedInstanceUpdateDiffType::Updated => Kind::Updated,
        SharedInstanceUpdateDiffType::ModpackLinked => Kind::ModpackLinked,
        SharedInstanceUpdateDiffType::ModpackUpdated => Kind::ModpackUpdated,
        SharedInstanceUpdateDiffType::ModpackUnlinked => Kind::ModpackUnlinked,
        SharedInstanceUpdateDiffType::GameVersionUpdated => Kind::GameVersionUpdated,
        SharedInstanceUpdateDiffType::LoaderUpdated => Kind::LoaderUpdated,
        SharedInstanceUpdateDiffType::ConfigFilesUpdated => Kind::ConfigFilesUpdated,
    }
}

use crate::theme::ActiveTheme as _;
use crate::ui::TooltipExt as _;
use crate::ui::{Button, ButtonColor, ButtonKind, Checkbox, ModalFrame, Tabs, close_modal, icon_sized, open_modal};

/// `STORAGE_LIMIT_BYTES`.
const STORAGE_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PublishState {
    #[default]
    Idle,
    Reviewing,
    Publishing,
}

pub type StateHandler = Rc<dyn Fn(PublishState, &mut App)>;

/// `show`: loads the publish preview and opens the review. `on_state` follows
/// `idle → reviewing → publishing → idle`.
pub fn review(instance_id: String, on_state: StateHandler, cx: &mut App) {
    on_state(PublishState::Reviewing, cx);
    let id = instance_id.clone();
    let task = crate::backend::run(async move { Ok(theseus::instance::get_shared_instance_publish_preview(&id).await?) });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(Some(preview)) => {
                let modal = cx.new(|cx| PublishModal::new(instance_id, preview.diffs, preview.files, on_state, cx));
                open_modal(modal, cx);
            }
            Ok(None) => {
                super::notify_unavailable(cx, None, None);
                on_state(PublishState::Idle, cx);
            }
            Err(error) => {
                handle_publish_error(&error, cx);
                on_state(PublishState::Idle, cx);
            }
        });
    })
    .detach();
}

fn handle_publish_error(error: &anyhow::Error, cx: &mut App) {
    if let Some(reason) = super::unavailable_reason(error) {
        super::notify_unavailable(cx, Some(reason), Some(theseus::prelude::SharedInstanceRole::Owner));
    } else {
        super::notify_error(cx, error);
    }
}

pub struct PublishModal {
    instance_id: String,
    diffs: Vec<SharedInstanceUpdateDiff>,
    files: Vec<SharedInstancePublishFile>,
    on_state: StateHandler,
    tab: usize,
    /// Include (true) / exclude (false) rules by path prefix; children inherit the nearest rule.
    rules: BTreeMap<String, bool>,
    dir: String,
    config_expanded: bool,
    confirmed: bool,
}

impl PublishModal {
    fn new(
        instance_id: String,
        diffs: Vec<SharedInstanceUpdateDiff>,
        files: Vec<SharedInstancePublishFile>,
        on_state: StateHandler,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|this: &mut Self, cx| {
            if !this.confirmed {
                (this.on_state)(PublishState::Idle, cx);
            }
        })
        .detach();
        Self {
            instance_id,
            diffs,
            files,
            on_state,
            tab: 0,
            rules: BTreeMap::new(),
            dir: String::new(),
            config_expanded: false,
            confirmed: false,
        }
    }

    fn rule_selected(&self, path: &str) -> bool {
        let mut prefix = String::new();
        let mut value = false;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if let Some(rule) = self.rules.get(&prefix) {
                value = *rule;
            }
        }
        value
    }

    fn selected_files(&self) -> Vec<&SharedInstancePublishFile> {
        self.files.iter().filter(|f| !f.blocked && self.rule_selected(&f.path)).collect()
    }

    fn selected_size(&self) -> u64 {
        self.selected_files().iter().map(|f| f.size).sum()
    }

    fn confirm_disabled(&self) -> bool {
        self.selected_size() > STORAGE_LIMIT || (self.diffs.is_empty() && self.selected_files().is_empty())
    }

    fn set(&mut self, path: &str, value: bool) {
        let prefix = format!("{path}/");
        self.rules.retain(|k, _| !k.starts_with(&prefix));
        self.rules.insert(path.to_string(), value);
    }

    /// Files under `dir` (or `dir` itself), not blocked.
    fn selectable_under<'a>(&'a self, dir: &'a str) -> impl Iterator<Item = &'a SharedInstancePublishFile> + 'a {
        let prefix = format!("{dir}/");
        self.files.iter().filter(move |f| !f.blocked && (f.path == dir || f.path.starts_with(&prefix)))
    }

    /// (checked, indeterminate) of a file or folder.
    fn check_state(&self, path: &str) -> (bool, bool) {
        let mut total = 0;
        let mut on = 0;
        for file in self.selectable_under(path) {
            total += 1;
            if self.rule_selected(&file.path) {
                on += 1;
            }
        }
        (total > 0 && on == total, on > 0 && on < total)
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.confirm_disabled() {
            return;
        }
        self.confirmed = true;
        let paths: Vec<String> = self.selected_files().into_iter().map(|f| f.path.clone()).collect();
        let on_state = self.on_state.clone();
        close_modal(cx);
        on_state(PublishState::Publishing, cx);
        let id = self.instance_id.clone();
        let progress = crate::shell::track_publish(&id, cx);
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<(u64, u64)>();
        let task = crate::backend::run(async move {
            let result = theseus::instance::publish_shared_instance(&id, paths, &move |uploaded, total| {
                let _ = tx.unbounded_send((uploaded, total));
            })
            .await
            .map(|_| ());
            // `loadSupportDetails`, after success or failure.
            let details = theseus::instance::get_shared_instance_publish_support_details(&id).await.ok().flatten();
            Ok((result, details))
        });
        cx.spawn(async move |_, cx| {
            use futures::StreamExt as _;
            while let Some((uploaded, total)) = rx.next().await {
                cx.update(|cx| progress.update(uploaded, total, cx));
            }
            let (result, details) = match task.await {
                Ok(done) => done,
                Err(error) => (Err(error), None),
            };
            cx.update(|cx| {
                if let Some(details) = details {
                    progress.set_details(details, cx);
                }
                match result {
                    Ok(()) => progress.succeed(cx),
                    Err(error) => {
                        progress.fail(error.to_string(), cx);
                        handle_publish_error(&error, cx);
                    }
                }
                on_state(PublishState::Idle, cx);
            });
        })
        .detach();
    }

    fn diff_list(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        diff_list(&self.diffs, false, self.config_expanded, |this: &mut Self| &mut this.config_expanded, window, cx)
    }

    fn file_tree(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let mut entries: BTreeMap<String, (bool, u64, bool)> = BTreeMap::new();
        let prefix = if self.dir.is_empty() { String::new() } else { format!("{}/", self.dir) };
        for file in &self.files {
            let Some(rest) = file.path.strip_prefix(&prefix) else { continue };
            match rest.split_once('/') {
                Some((folder, _)) => {
                    let entry = entries.entry(folder.to_string()).or_insert((true, 0, true));
                    entry.1 += file.size;
                    entry.2 &= file.blocked;
                }
                None => {
                    entries.insert(rest.to_string(), (false, file.size, file.blocked));
                }
            }
        }
        let mut entries: Vec<_> = entries.into_iter().collect();
        entries.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        let mut rows: Vec<AnyElement> = Vec::new();
        if !self.dir.is_empty() {
            let parent = self.dir.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
            rows.push(
                div()
                    .id("publish-parent")
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(24.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(t.surface_4)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2_5))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.dir = parent.clone();
                        cx.notify();
                    }))
                    .child(div().size(px(20.)))
                    .child(icon_sized("undo", px(20.), t.secondary))
                    .child(div().flex_1().text_color(t.base).child(fl!("files-row-parent-folder")))
                    .into_any_element(),
            );
        }
        if entries.is_empty() {
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(24.))
                    .py(px(10.))
                    .text_color(t.base)
                    .child(icon_sized("file", px(20.), t.base))
                    .child(fl!("files-layout-empty-folder-title"))
                    .into_any_element(),
            );
        }
        for (i, (name, (is_dir, size, blocked))) in entries.into_iter().enumerate() {
            let path = format!("{prefix}{name}");
            let (checked, mixed) = if is_dir { self.check_state(&path) } else { (self.rule_selected(&path), false) };
            let toggle = path.clone();
            let open_path = path.clone();
            let icon = if is_dir { "folder-open" } else { "file" };
            let row = div()
                .id(("publish-file", i))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(24.))
                .py(px(10.))
                .border_b_1()
                .border_color(t.surface_4)
                .when(blocked, |el| el.opacity(0.5))
                .when(blocked && !is_dir, |el| el.tooltip_text(fl!("instance-shared-instance-publish-review-file-type-not-allowed")))
                .when(!blocked || is_dir, |el| el.cursor_pointer().hover(|s| s.bg(t.surface_2_5)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if is_dir {
                        this.dir = open_path.clone();
                    } else if !blocked {
                        let value = !this.rule_selected(&open_path);
                        this.set(&open_path, value);
                    }
                    cx.notify();
                }))
                .child(
                    div().id(("publish-check", i)).on_click(|_, _, cx| cx.stop_propagation()).child(
                        Checkbox::new(("publish-cb", i), checked).indeterminate(mixed).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if !blocked {
                                    this.set(&toggle, !checked);
                                    cx.notify();
                                }
                            },
                        )),
                    ),
                )
                .child(icon_sized(icon, px(20.), t.secondary))
                .child(div().flex_1().min_w_0().truncate().text_color(t.base).child(name))
                .child(div().flex_none().text_color(t.base).child(format_bytes_precision(size, 2)))
                .child(icon_sized("chevron-right", px(20.), if is_dir { t.secondary } else { gpui::transparent_black() }));
            rows.push(row.into_any_element());
        }
        crate::ui::with_scrollbar(
            div().id("publish-files").max_h(px(336.)).overflow_y_scroll().border_y_1().border_color(t.surface_5).children(rows),
            "publish-files-scrollbar",
            None,
            crate::ui::ScrollbarStyle::Native,
            window,
            cx,
        )
        .into_any_element()
    }

    fn storage_meter(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let used = self.selected_size();
        let over = used > STORAGE_LIMIT;
        let scale = used.max(STORAGE_LIMIT) as f32;
        let within = used.min(STORAGE_LIMIT) as f32 / scale;
        let marker = STORAGE_LIMIT as f32 / scale;
        div()
            .px(px(24.))
            .pt(px(16.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().text_color(t.contrast).child(fl!("instance-shared-instance-publish-review-storage-title")))
                    .child(div().text_color(if over { t.red } else { t.contrast }).child(fl!(
                        "instance-shared-instance-publish-review-storage-usage",
                        used = format_bytes_precision(used, 1),
                        limit = format_bytes_precision(STORAGE_LIMIT, 0)
                    ))),
            )
            .child(
                div()
                    .relative()
                    .h(px(14.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(t.surface_4)
                    .child(div().absolute().top_0().bottom_0().left_0().w(relative(within)).rounded_l(px(7.)).bg(t.brand))
                    .when(over, |el| {
                        el.child(div().absolute().top_0().bottom_0().right_0().left(relative(marker)).ml(px(2.)).rounded_r(px(7.)).bg(t.red))
                            .child(div().absolute().top_0().bottom_0().left(relative(marker)).w(px(2.)).bg(t.contrast))
                    }),
            )
            .when(over, |el| {
                el.child(div().text_size(px(14.)).text_color(t.red).child(fl!(
                    "instance-shared-instance-publish-review-storage-over-limit",
                    size = format_bytes_precision(used - STORAGE_LIMIT, 1)
                )))
            })
            .into_any_element()
    }
}

impl Render for PublishModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let tab = self.tab;
        let description = if tab == 0 {
            fl!("instance-shared-instance-publish-review-changes-description")
        } else {
            fl!("instance-shared-instance-publish-review-files-description")
        };
        let weak = cx.weak_entity();
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .px(px(24.))
                    .py(px(16.))
                    .child(
                        Tabs::new("publish-tabs", tab).tab(fl!("instance-shared-instance-publish-review-changes-tab"), None).tab(fl!("instance-shared-instance-publish-review-files-tab"), None).on_select(move |i, _, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.tab = i;
                                cx.notify();
                            });
                        }),
                    )
                    .child(div().text_color(t.base).child(description)),
            )
            .child(if tab == 0 {
                self.diff_list(window, cx)
            } else {
                div().flex().flex_col().child(self.file_tree(window, cx)).child(self.storage_meter(cx)).into_any_element()
            });
        let disabled = self.confirm_disabled();
        ModalFrame::new(fl!("instance-shared-instance-publish-review-header")).width(px(544.)).flush_scroll().child(body).actions(
            div().flex().justify_end().gap(px(8.)).p(px(8.)).child(
                Button::new("publish-cancel")
                    .label(fl!("button-cancel"))
                    .icon("x")
                    .kind(ButtonKind::Outlined(None))
                    .on_click(|_, _, cx| close_modal(cx)),
            )
            .child(
                Button::new("publish-confirm")
                    .label(fl!("instance-shared-instance-publish-review-header"))
                    .icon("upload")
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .disabled(disabled)
                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
            ),
        )
    }
}

/// `ContentDiffList`: the changes, one 40px row each, with the config files row expanding into
/// its folders. `expanded` points at the view's "config folders open" flag. With
/// `show_external_warnings`, added files that aren't on Modrinth come first, tinted orange.
pub(super) fn diff_list<V: 'static>(
    all: &[SharedInstanceUpdateDiff],
    show_external_warnings: bool,
    config_expanded: bool,
    expanded: fn(&mut V) -> &mut bool,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let t = cx.theme().clone();
    let warns = |d: &SharedInstanceUpdateDiff| show_external_warnings && is_external(d);
    let mut diffs = all.to_vec();
    diffs.sort_by_key(|d| (!warns(d), diff_order(kind(d))));
    let config_folders = config_folders(all);
    let count = diffs.len();
    let mut list = div()
        .id("publish-diffs")
        .max_h(px(272.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .border_y_1()
        .border_color(t.surface_5)
        .bg(t.surface_2)
        .px(px(12.))
        .py(px(8.));
    if diffs.is_empty() {
        list = list.child(
            div()
                .h(px(40.))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .child(div().w(px(16.)).flex().justify_center().child(icon_sized("minus", px(16.), t.base)))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.contrast)
                        .child(fl!("content-diff-modal-no-content-changes")),
                ),
        );
    }
    for (index, diff) in diffs.iter().enumerate() {
        let expandable = kind(diff) == Kind::ConfigFilesUpdated && !config_folders.is_empty();
        let open = expandable && config_expanded;
        let (icon, color) = match kind(diff) {
            Kind::Added | Kind::ModpackLinked => ("plus", t.base),
            Kind::Removed | Kind::ModpackUnlinked => ("minus", t.red),
            Kind::ConfigFilesUpdated => ("file-cog", t.base),
            _ => ("refresh-cw", t.base),
        };
        let external = warns(diff);
        let name = diff_name(diff);
        let version = if external { diff.file_name.as_deref().map(percent_decode) } else { version_label(diff) };
        let line = t.surface_5;
        let row = div()
            .id(("publish-diff", index))
            .h(px(40.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .map(|el| {
                if external {
                    el.mx(px(-12.)).px(px(20.)).bg(crate::theme::with_alpha(t.orange, 0.1))
                } else {
                    el.px(px(8.))
                }
            })
            .child(
                div()
                    .relative()
                    .w(px(16.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(index > 0, |el| {
                        el.child(div().absolute().top_0().left(px(7.5)).h(px(12.)).w(px(1.)).bg(line))
                    })
                    .child(icon_sized(icon, px(16.), color))
                    .when(index + 1 < count || open, |el| {
                        el.child(div().absolute().top(px(28.)).bottom_0().left(px(7.5)).w(px(1.)).bg(line))
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(14.))
                    .child(div().flex_none().text_color(t.base).child(diff_type_label(diff)))
                    .when(external, |el| {
                        el.child(icon_sized("circle-alert", px(16.), t.orange))
                            .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(t.orange).child(fl!("content-diff-modal-unknown-project")))
                    })
                    .when_some(name.filter(|_| !external), |el, name| {
                        el.child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(t.contrast).child(name))
                    }),
            )
            .when_some(version, |el, version| {
                el.child(
                    div()
                        .ml(px(8.))
                        .max_w(relative(0.6))
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(if external { t.orange } else { t.base })
                        .child(version),
                )
            })
            .when(expandable, |el| {
                el.rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_3))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let open = expanded(this);
                        *open = !*open;
                        cx.notify();
                    }))
                    .child(icon_sized(if open { "chevron-up" } else { "chevron-down" }, px(16.), t.secondary))
            });
        list = list.child(row);
        if open {
            let folders = config_folders.len();
            for (i, (path, files)) in config_folders.iter().enumerate() {
                let last = i + 1 == folders && index + 1 == count;
                list = list.child(
                    div()
                        .h(px(32.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .child(
                            div().relative().w(px(16.)).h_full().child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left(px(7.5))
                                    .w(px(1.))
                                    .when(last, |el| el.h(px(16.)))
                                    .when(!last, |el| el.bottom_0())
                                    .bg(line),
                            ),
                        )
                        .child(icon_sized("folder", px(16.), t.secondary))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .text_color(t.base)
                                .child(if path.is_empty() { fl!("content-diff-modal-instance-folder").to_string() } else { path.clone() }),
                        )
                        .child(div().flex_none().text_size(px(12.)).text_color(t.secondary).child(file_count(*files))),
                );
            }
        }
    }
    crate::ui::with_scrollbar(list, "publish-diffs-scrollbar", None, crate::ui::ScrollbarStyle::Native, window, cx).into_any_element()
}

/// `showsExternalWarning` without the flag: an added file that isn't a Modrinth project.
pub(super) fn is_external(diff: &SharedInstanceUpdateDiff) -> bool {
    kind(diff) == Kind::Added && diff.project_id.is_none() && diff.file_name.is_some()
}

fn diff_order(kind: Kind) -> u8 {
    match kind {
        Kind::ModpackLinked
        | Kind::ModpackUpdated
        | Kind::ModpackUnlinked => 0,
        Kind::GameVersionUpdated => 1,
        Kind::LoaderUpdated => 2,
        Kind::Added => 3,
        Kind::Updated => 4,
        Kind::Removed => 5,
        Kind::ConfigFilesUpdated => 6,
    }
}

fn is_configuration(kind: Kind) -> bool {
    !matches!(
        kind,
        Kind::Added | Kind::Removed | Kind::Updated
    )
}

/// `getDiffTypeLabel` with the publish review's "Added" / "Removed" labels.
fn diff_type_label(diff: &SharedInstanceUpdateDiff) -> String {
    match kind(diff) {
        Kind::ModpackUpdated | Kind::Updated => fl!("content-diff-modal-diff-type-updated"),
        Kind::ModpackLinked => fl!("content-diff-modal-modpack-linked"),
        Kind::ModpackUnlinked => fl!("content-diff-modal-modpack-unlinked"),
        Kind::GameVersionUpdated => fl!("content-diff-modal-game-version-updated"),
        Kind::LoaderUpdated => fl!("content-diff-modal-loader-updated"),
        Kind::ConfigFilesUpdated => fl!("content-diff-modal-config-files-updated"),
        Kind::Removed if diff.disabled => fl!("content-diff-modal-diff-type-removed-disabled"),
        Kind::Removed => fl!("instance-shared-instance-publish-review-removed-label"),
        Kind::Added => fl!("instance-shared-instance-publish-review-added-label"),
    }
}

fn diff_name(diff: &SharedInstanceUpdateDiff) -> Option<String> {
    if is_configuration(kind(diff)) && kind(diff) != Kind::ModpackUpdated {
        return None;
    }
    diff.project_name
        .clone()
        .or_else(|| diff.file_name.as_deref().map(percent_decode))
        .filter(|s: &String| !s.is_empty())
}

fn version_label(diff: &SharedInstanceUpdateDiff) -> Option<String> {
    if kind(diff) == Kind::ConfigFilesUpdated {
        return diff.config_file_count.map(file_count);
    }
    if kind(diff) == Kind::ModpackUpdated {
        return diff.new_version_name.clone();
    }
    if is_configuration(kind(diff)) {
        return match (&diff.current_version_name, &diff.new_version_name) {
            (Some(current), Some(new)) => Some(format!("{current} → {new}")),
            (current, new) => new.clone().or_else(|| current.clone()),
        };
    }
    if kind(diff) == Kind::Removed {
        diff.current_version_name.clone()
    } else {
        diff.new_version_name.clone()
    }
}

fn file_count(count: usize) -> String {
    fl!("content-diff-modal-file-count", count = count)
}

/// `configFolders`: config file counts by their first two folders, largest first.
fn config_folders(diffs: &[SharedInstanceUpdateDiff]) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let names = diffs
        .iter()
        .find(|d| kind(d) == Kind::ConfigFilesUpdated)
        .map(|d| d.config_file_names.clone())
        .unwrap_or_default();
    for name in names {
        let parts: Vec<&str> = name.split('/').collect();
        let folder = parts[..parts.len().saturating_sub(1)].iter().take(2).copied().collect::<Vec<_>>().join("/");
        *counts.entry(folder).or_default() += 1;
    }
    let mut folders: Vec<_> = counts.into_iter().collect();
    folders.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    folders
}

/// `useFormatBytes(bytes, precision)`: "1.2 GiB"-style binary units.
fn format_bytes_precision(bytes: u64, precision: usize) -> String {
    crate::i18n::format_bytes(bytes, precision as i32)
}

/// `decodeURIComponent`, keeping the input when it isn't valid.
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(byte) = value.get(i + 1..i + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| value.to_string())
}
