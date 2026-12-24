//! "Export modpack" (`components/ui/ExportModal.vue`): name, version, description and a lazy file
//! tree of exportable files (`FileTreeSelect`), exported with `instance::export_mrpack`.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

use crate::theme::ActiveTheme as _;
use crate::ui::{
    Button, ButtonColor, ButtonKind, Checkbox, InputFrame, ModalFrame, TextArea, TextInput, close_modal,
    icon_sized, open_modal, spinner,
};

#[derive(Clone)]
struct Candidate {
    path: String,
    name: String,
    is_dir: bool,
    size: Option<u64>,
    modified: Option<u64>,
    disabled: bool,
}

pub struct ExportModal {
    id: String,
    name: Entity<TextInput>,
    version: Entity<TextInput>,
    description: Entity<TextArea>,
    /// Loaded folders, keyed by path ("" is the instance root).
    entries: HashMap<String, Option<Vec<Candidate>>>,
    dir: String,
    /// Explicit include (true) / exclude (false) rules; children inherit from the nearest rule.
    rules: BTreeMap<String, bool>,
    sort_desc: bool,
}

pub fn open(id: &str, cx: &mut App) {
    let name = crate::shell::store(cx).read(cx).instance(id).map(|m| m.instance.name.clone()).unwrap_or_default();
    let id = id.to_string();
    let view = cx.new(|cx| {
        let name_input = cx.new(|cx| {
            let mut input = TextInput::new(fl!("app-export-modal-modpack-name-label"), cx);
            input.set_text(name, cx);
            input
        });
        let version = cx.new(|cx| {
            let mut input = TextInput::new("1.0.0", cx);
            input.set_text("1.0.0", cx);
            input
        });
        let description = cx.new(|cx| TextArea::new(fl!("app-export-modal-description-placeholder"), cx));
        let mut modal = ExportModal {
            id,
            name: name_input,
            version,
            description,
            entries: HashMap::new(),
            dir: String::new(),
            rules: BTreeMap::new(),
            sort_desc: false,
        };
        modal.load(String::new(), cx);
        modal
    });
    open_modal(view, cx);
}

impl ExportModal {
    fn load(&mut self, dir: String, cx: &mut Context<Self>) {
        if self.entries.contains_key(&dir) {
            return;
        }
        self.entries.insert(dir.clone(), None);
        let id = self.id.clone();
        let parent = dir.clone();
        let task = crate::backend::run(async move {
            if parent.is_empty() {
                theseus::instance::get_pack_export_candidates(&id).await
            } else {
                let path = path_util::SafeRelativeUtf8UnixPathBuf::try_from(parent)?;
                theseus::instance::get_pack_export_candidates_for_parent(&id, Some(path)).await
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let candidates: Vec<Candidate> = match result {
                    Ok(list) => list
                        .into_iter()
                        .map(|c| {
                            let path = c.path.as_str().to_string();
                            if dir.is_empty() && c.default_selected && !c.disabled {
                                this.rules.insert(path.clone(), true);
                            }
                            Candidate {
                                name: path.rsplit('/').next().unwrap_or(&path).to_string(),
                                // Only files carry a size.
                                is_dir: c.size.is_none(),
                                path,
                                size: c.size,
                                modified: c.modified,
                                disabled: c.disabled,
                            }
                        })
                        .collect(),
                    Err(error) => {
                        tracing::warn!("failed to list export candidates: {error:#}");
                        Vec::new()
                    }
                };
                this.entries.insert(dir, Some(candidates));
                cx.notify();
            })
        })
        .detach();
    }

    fn selected(&self, path: &str) -> bool {
        let mut prefix = String::new();
        let mut value = false;
        for part in path.split('/') {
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

    /// Whether some rule below `path` differs from its own state.
    fn mixed(&self, path: &str) -> bool {
        let own = self.selected(path);
        let prefix = format!("{path}/");
        self.rules.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix)).any(|(_, v)| *v != own)
    }

    fn set(&mut self, path: &str, value: bool) {
        let prefix = format!("{path}/");
        self.rules.retain(|k, _| !k.starts_with(&prefix));
        self.rules.insert(path.to_string(), value);
    }

    fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).text().to_string();
        let version = self.version.read(cx).text().to_string();
        let description = self.description.read(cx).text().to_string();
        let file_name: String = format!("{name} {version}")
            .chars()
            .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
            .collect();
        let included: Vec<String> = self.rules.iter().filter(|(_, v)| **v).map(|(k, _)| k.clone()).collect();
        let excluded: Vec<String> = self.rules.iter().filter(|(_, v)| !**v).map(|(k, _)| k.clone()).collect();
        let dir = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let receiver = cx.prompt_for_new_path(&dir, Some(&format!("{file_name}.mrpack")));
        let id = self.id.clone();
        let _ = window;
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(mut destination))) = receiver.await else { return };
            if destination.extension().is_none() {
                destination.set_extension("mrpack");
            }
            cx.update(|cx| close_modal(cx));
            let target = destination.clone();
            let result = crate::backend::run(async move {
                theseus::instance::export_mrpack(
                    &id,
                    target,
                    included,
                    excluded,
                    Some(version),
                    Some(description),
                    Some(name),
                )
                .await
            })
            .await;
            cx.update(|cx| match result {
                Ok(()) => {
                    let view = cx.new(|_| ExportCompleteModal { path: destination });
                    open_modal(view, cx);
                }
                Err(error) => super::show_error(&fl!("monolith-instance-export-export-failed"), &error, cx),
            });
        })
        .detach();
    }

    fn tree(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let entries = self.entries.get(&self.dir).cloned().flatten();
        let mut entries = entries.unwrap_or_default();
        let desc = self.sort_desc;
        entries.sort_by(|a, b| {
            b.is_dir.cmp(&a.is_dir).then_with(|| {
                let ord = a.name.to_lowercase().cmp(&b.name.to_lowercase());
                if desc { ord.reverse() } else { ord }
            })
        });
        let selectable: Vec<String> = entries.iter().filter(|e| !e.disabled).map(|e| e.path.clone()).collect();
        let all = !selectable.is_empty() && selectable.iter().all(|p| self.selected(p) && !self.mixed(p));
        let some = selectable.iter().any(|p| self.selected(p) || self.mixed(p));
        let row_bg = |i: usize| if i % 2 == 0 { t.surface_2 } else { t.surface_1_5 };
        let tail = |cx: &mut Context<Self>| {
            let _ = cx;
            div().ml(px(8.)).flex().flex_none().items_center().gap(px(16.))
        };

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .p(px(12.))
            .rounded_t(px(19.))
            .bg(t.surface_3)
            .font_weight(FontWeight::MEDIUM)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(10.))
                    .child(Checkbox::new("export-all", all).indeterminate(some && !all).on_click(cx.listener(
                        move |this, _, _, cx| {
                            for p in &selectable {
                                this.set(p, !all);
                            }
                            cx.notify();
                        },
                    )))
                    .child(
                        div()
                            .id("export-sort-name")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_color(t.contrast)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sort_desc = !this.sort_desc;
                                cx.notify();
                            }))
                            .child(fl!("files-table-header-name"))
                            .child(icon_sized(if desc { "chevron-down" } else { "chevron-up" }, px(20.), t.contrast)),
                    ),
            )
            .child(
                tail(cx)
                    .child(div().w(px(92.)).text_color(t.base).child(fl!("files-table-header-size")))
                    .child(div().w(px(132.)).text_color(t.base).child(fl!("files-table-header-modified")))
                    .child(div().size(px(20.))),
            );

        let loading = self.entries.get(&self.dir).is_some_and(|e| e.is_none());
        // The last row rounds its bottom corners to the tree's inner radius (GPUI clips to a rectangle).
        let total = usize::from(!self.dir.is_empty()) + if loading || entries.is_empty() { 1 } else { entries.len() };
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut index = 0;
        if !self.dir.is_empty() {
            let parent = self.dir.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
            rows.push(
                div()
                    .id("export-parent")
                    .group("export-parent")
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .p(px(12.))
                    .border_t_1()
                    .border_color(t.surface_4)
                    .bg(row_bg(0))
                    .when(total == 1, |el| el.rounded_b(px(19.)))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2_5))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.dir = parent.clone();
                        cx.notify();
                    }))
                    .child(div().size(px(20.)))
                    .child(icon_sized("undo", px(20.), t.secondary).group_hover("export-parent", |s| s.text_color(t.contrast)))
                    .child(div().flex_1().text_color(t.base).child(fl!("files-row-parent-folder")))
                    .into_any_element(),
            );
            index = 1;
        }
        if loading {
            rows.push(
                div()
                    .flex()
                    .justify_center()
                    .p(px(12.))
                    .border_t_1()
                    .border_color(t.surface_4)
                    .bg(t.surface_2)
                    .rounded_b(px(19.))
                    .child(spinner("export-loading", px(20.), t.secondary))
                    .into_any_element(),
            );
        } else if entries.is_empty() {
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .p(px(12.))
                    .border_t_1()
                    .border_color(t.surface_4)
                    .bg(t.surface_2)
                    .rounded_b(px(19.))
                    .text_color(t.base)
                    .child(icon_sized("file", px(20.), t.base))
                    .child(fl!("files-layout-empty-folder-title"))
                    .into_any_element(),
            );
        }
        for entry in entries {
            let checked = self.selected(&entry.path);
            let mixed = self.mixed(&entry.path);
            let group = SharedString::from(format!("export-row-{}", entry.path));
            let (toggle, open) = (entry.path.clone(), entry.clone());
            let icon = super::files::name_icon(&entry.name, entry.is_dir);
            rows.push(
                div()
                    .id(SharedString::from(format!("export-{}", entry.path)))
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(t.surface_4)
                    .bg(row_bg(index))
                    .when(index + 1 == total, |el| el.rounded_b(px(19.)))
                    .when(entry.disabled && !entry.is_dir, |el| el.opacity(0.5))
                    .when(!entry.disabled || entry.is_dir, |el| el.cursor_pointer().hover(|s| s.bg(t.surface_2_5)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if open.is_dir {
                            this.dir = open.path.clone();
                            this.load(open.path.clone(), cx);
                        } else if !open.disabled {
                            let value = !this.selected(&open.path);
                            this.set(&open.path, value);
                        }
                        cx.notify();
                    }))
                    .child(
                        div().id(SharedString::from(format!("export-check-{}", entry.path))).on_click(|_, _, cx| cx.stop_propagation()).child(
                            Checkbox::new(SharedString::from(format!("export-cb-{}", entry.path)), checked && !mixed)
                                .indeterminate(mixed)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let value = !(this.selected(&toggle) && !this.mixed(&toggle));
                                    this.set(&toggle, value);
                                    cx.notify();
                                })),
                        ),
                    )
                    .child(icon_sized(icon, px(20.), t.secondary).group_hover(group.clone(), |s| s.text_color(t.contrast)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(t.base)
                            .group_hover(group.clone(), |s| s.text_color(t.contrast))
                            .child(entry.name.clone()),
                    )
                    .child(
                        tail(cx)
                            .child(div().w(px(92.)).truncate().text_color(t.base).child(entry.size.map(super::files::format_bytes).unwrap_or_default()))
                            .child(
                                div().w(px(132.)).truncate().text_color(t.base).child(
                                    entry.modified.map(super::files::format_time).unwrap_or_default(),
                                ),
                            )
                            .child(
                                icon_sized("chevron-right", px(20.), if entry.is_dir { t.secondary } else { gpui::transparent_black() }),
                            ),
                    )
                    .into_any_element(),
            );
            index += 1;
        }
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(px(20.))
            .border_1()
            .border_color(t.surface_4)
            .child(header)
            .children(rows)
            .into_any_element()
    }
}

impl Render for ExportModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let label = |text: String| div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(text);
        let tree = self.tree(cx);
        ModalFrame::new(fl!("app-export-modal-header"))
            .width(px(736.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .gap(px(16.))
                            .child(div().flex_1().flex().flex_col().gap(px(8.)).child(label(fl!("app-export-modal-modpack-name-label"))).child(InputFrame::new(&self.name)))
                            .child(div().flex_1().flex().flex_col().gap(px(8.)).child(label(fl!("label-version-number"))).child(InputFrame::new(&self.version))),
                    )
                    .child(
                        div().flex().flex_col().gap(px(8.)).child(label(fl!("label-description"))).child(
                            div()
                                .h(px(96.))
                                .px(px(12.))
                                .py(px(8.))
                                .rounded(px(12.))
                                .bg(t.surface_4)
                                .child(self.description.clone()),
                        ),
                    )
                    .child(tree),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("export-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("export-submit")
                            .label(fl!("app-export-modal-export-button"))
                            .icon("package")
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .on_click(cx.listener(|this, _, window, cx| this.export(window, cx))),
                    ),
            )
    }
}

/// The "Export complete" notification, as a modal (there is no toast layer yet).
struct ExportCompleteModal {
    path: PathBuf,
}

impl Render for ExportCompleteModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let path = self.path.clone();
        ModalFrame::new(fl!("app-export-modal-export-complete"))
            .width(px(500.))
            .child(div().text_color(t.base).child(fl!("app-export-modal-export-complete-description", name = name.clone())))
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("export-open-folder")
                            .label(fl!("button-open-in-folder"))
                            .icon("folder-open")
                            .on_click(move |_, _, cx| {
                                cx.reveal_path(&path);
                                close_modal(cx);
                            }),
                    )
                    .child(
                        Button::new("export-done")
                            .label(fl!("notifications-close"))
                            .icon("x")
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .on_click(|_, _, cx| close_modal(cx)),
                    ),
            )
    }
}
