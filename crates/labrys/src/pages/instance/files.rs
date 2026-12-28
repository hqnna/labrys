//! Files tab (`pages/instance/files/index.vue` → `files-tab/layout.vue`): a file browser rooted at
//! the instance folder with breadcrumbs, search, sorting, row actions, uploads, and a text editor /
//! image viewer for openable files.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::PathBuf;

use gpui::{
    AnyElement, Anchor, App, AppContext as _, ClipboardItem, Context, Entity, ExternalPaths, Focusable as _, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ParentElement, PathPromptOptions, Render, SharedString,
    StatefulInteractiveElement, Styled, StyledImage as _, Window, div, img, prelude::FluentBuilder as _, px,
    relative,
};

use crate::theme::ActiveTheme as _;
use crate::ui::{
    Admonition, AdmonitionKind, Button, ButtonColor, ButtonKind, ButtonSize, Checkbox, InputEvent, InputFrame,
    MenuItem, ModalFrame, TextArea, TextAreaEvent, TextInput, TooltipExt as _, close_modal, icon_sized, open_menu,
    open_modal, spinner,
};

const CODE_EXTENSIONS: &[&str] = &[
    "json", "json5", "jsonc", "java", "kt", "kts", "sh", "bat", "ps1", "yml", "yaml", "toml", "js", "ts", "py", "rb",
    "php", "html", "css", "cpp", "c", "h", "rs", "go",
];
const TEXT_EXTENSIONS: &[&str] = &["txt", "md", "log", "cfg", "conf", "properties", "ini", "sk"];
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "svg", "webp"];
const ARCHIVE_EXTENSIONS: &[&str] = &["zip", "jar", "tar", "gz", "rar", "7z"];

fn extension(name: &str) -> String {
    name.rsplit('.').next().unwrap_or("").to_lowercase()
}

fn is_image(name: &str) -> bool {
    IMAGE_EXTENSIONS.contains(&extension(name).as_str())
}

/// `canOpenInFileEditor`: extensionless, text, code, and image files.
fn can_open(name: &str) -> bool {
    let ext = extension(name);
    !name.contains('.') || CODE_EXTENSIONS.contains(&ext.as_str()) || TEXT_EXTENSIONS.contains(&ext.as_str()) || is_image(name)
}

/// The row icon (`FileTableRow.vue` + `getFileExtensionIcon`).
fn item_icon(item: &FileItem) -> &'static str {
    name_icon(&item.name, item.is_dir)
}

pub(super) fn name_icon(name: &str, is_dir: bool) -> &'static str {
    if is_dir {
        return match name {
            "config" => "folder-cog",
            "world" | "saves" => "globe",
            "mods" => "box",
            "resourcepacks" => "paintbrush",
            "shaderpacks" => "glasses",
            "datapacks" => "braces",
            _ => "folder-open",
        };
    }
    let ext = extension(name);
    if CODE_EXTENSIONS.contains(&ext.as_str()) {
        "file-code"
    } else if TEXT_EXTENSIONS.contains(&ext.as_str()) {
        "file-text"
    } else if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        "file-image"
    } else if ARCHIVE_EXTENSIONS.contains(&ext.as_str()) {
        "file-archive"
    } else {
        "file"
    }
}

/// `useFormatBytes`: bytes, then KiB/MiB/… with up to two decimals.
pub(crate) fn format_bytes(bytes: u64) -> String {
    crate::i18n::format_bytes(bytes, 2)
}

/// `useFormatDateTime({ year: '2-digit', month: '2-digit', day: '2-digit', hour, minute })`.
pub(super) fn format_time(secs: u64) -> String {
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|t| crate::i18n::format_date(t, crate::i18n::DateStyle::ShortWithTime))
        .unwrap_or_default()
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") }
}

#[derive(Clone)]
struct FileItem {
    name: String,
    path: String,
    is_dir: bool,
    modified: u64,
    created: u64,
    size: Option<u64>,
    count: Option<usize>,
    read_only: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortField {
    Name,
    Size,
    Created,
    Modified,
}

struct Find {
    query: Entity<TextInput>,
    replace: Entity<TextInput>,
    replace_open: bool,
    matches: Vec<Range<usize>>,
    current: usize,
}

struct Editor {
    name: String,
    path: String,
    /// The image's full path, for images.
    image: Option<PathBuf>,
    original: String,
    area: Entity<TextArea>,
    loading: bool,
    read_only: bool,
    find: Option<Find>,
}

pub struct FilesTab {
    id: String,
    root: Option<PathBuf>,
    path: String,
    items: Option<Vec<FileItem>>,
    error: bool,
    search: Entity<TextInput>,
    sort: SortField,
    desc: bool,
    selected: BTreeSet<String>,
    editor: Option<Editor>,
    refreshing: bool,
    uploading: Option<(usize, usize)>,
    drag_over: bool,
}

impl FilesTab {
    pub fn new(id: String, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("files-navbar-search-files"), cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        super::listen(cx, |this: &mut Self, event, cx| {
            if super::is_instance_event(event, &this.id) {
                this.reload(cx);
            }
        });
        let root_id = id.clone();
        let root = crate::backend::run(async move { theseus::instance::get_full_path(&root_id).await });
        cx.spawn(async move |this, cx| {
            let root = root.await.ok();
            this.update(cx, |this, cx| {
                this.root = root;
                cx.notify();
            })
        })
        .detach();
        let mut tab = Self {
            id,
            root: None,
            path: String::new(),
            items: None,
            error: false,
            search,
            sort: SortField::Name,
            desc: false,
            selected: BTreeSet::new(),
            editor: None,
            refreshing: false,
            uploading: None,
            drag_over: false,
        };
        tab.reload(cx);
        tab
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let (id, path) = (self.id.clone(), self.path.clone());
        let task = crate::backend::run(async move { theseus::instance::list_instance_files(&id, &path).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.refreshing = false;
                match result {
                    Ok(items) => {
                        this.error = false;
                        this.items = Some(
                            items
                                .into_iter()
                                .map(|i| FileItem {
                                    is_dir: i.kind == "directory",
                                    name: i.name,
                                    path: i.path,
                                    modified: i.modified,
                                    created: i.created,
                                    size: i.size,
                                    count: i.count,
                                    read_only: i.read_only,
                                })
                                .collect(),
                        );
                    }
                    Err(error) => {
                        tracing::warn!("failed to list files: {error:#}");
                        this.error = true;
                        this.items = Some(Vec::new());
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn is_read_only(&self, path: &str) -> bool {
        path.split('/').next().is_some_and(|p| p.eq_ignore_ascii_case("mods"))
            || self.items.iter().flatten().any(|i| i.path == path && i.read_only)
    }

    /// Changes directory, resetting search, sort and selection like the original's path watcher.
    fn navigate(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_unsaved_changes(cx) {
            let weak = cx.weak_entity();
            UnsavedChangesModal::open(
                move |save, window, cx| {
                    let path = path.clone();
                    let _ = weak.update(cx, |this, cx| {
                        if save {
                            this.save(cx);
                        }
                        this.editor = None;
                        this.navigate(path, window, cx);
                    });
                },
                cx,
            );
            return;
        }
        self.editor = None;
        if path == self.path && self.items.is_some() {
            cx.notify();
            return;
        }
        self.path = path;
        self.sort = SortField::Name;
        self.desc = false;
        self.selected.clear();
        self.search.update(cx, |s, cx| s.set_text("", cx));
        self.items = None;
        self.reload(cx);
        let _ = window;
        cx.notify();
    }

    fn visible(&self, cx: &App) -> Vec<FileItem> {
        let query = self.search.read(cx).text().to_lowercase();
        let mut items: Vec<FileItem> = self
            .items
            .iter()
            .flatten()
            .filter(|i| query.is_empty() || i.name.to_lowercase().contains(&query))
            .cloned()
            .collect();
        let (sort, desc) = (self.sort, self.desc);
        items.sort_by(|a, b| {
            b.is_dir.cmp(&a.is_dir).then_with(|| match sort {
                SortField::Modified if desc => a.modified.cmp(&b.modified),
                SortField::Modified => b.modified.cmp(&a.modified),
                SortField::Created if desc => a.created.cmp(&b.created),
                SortField::Created => b.created.cmp(&a.created),
                SortField::Size => {
                    let value = |i: &FileItem| if i.is_dir { i.count.unwrap_or(0) as u64 } else { i.size.unwrap_or(0) };
                    if desc { value(a).cmp(&value(b)) } else { value(b).cmp(&value(a)) }
                }
                SortField::Name if desc => b.name.to_lowercase().cmp(&a.name.to_lowercase()),
                SortField::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            })
        });
        items
    }

    fn set_sort(&mut self, field: SortField, cx: &mut Context<Self>) {
        if self.sort == field {
            self.desc = !self.desc;
        } else {
            self.sort = field;
            self.desc = false;
        }
        cx.notify();
    }

    fn open_item(&mut self, item: &FileItem, window: &mut Window, cx: &mut Context<Self>) {
        if item.is_dir {
            let path = join(&self.path, &item.name);
            self.navigate(path, window, cx);
        } else if can_open(&item.name) {
            self.start_editing(item, cx);
        }
    }

    fn start_editing(&mut self, item: &FileItem, cx: &mut Context<Self>) {
        let area = cx.new(|cx| TextArea::new("", cx).code());
        let read_only = self.is_read_only(&item.path);
        area.update(cx, |a, _| a.set_read_only(read_only));
        cx.subscribe(&area, |this, _, event: &TextAreaEvent, cx| match event {
            TextAreaEvent::Changed => {
                this.refresh_find(cx);
                cx.notify();
            }
            TextAreaEvent::Save => {
                if this.has_unsaved_changes(cx) {
                    this.save(cx);
                }
            }
        })
        .detach();
        let image = is_image(&item.name).then(|| self.root.clone().unwrap_or_default().join(&item.path));
        self.editor = Some(Editor {
            name: item.name.clone(),
            path: item.path.clone(),
            image: image.clone(),
            original: String::new(),
            area: area.clone(),
            loading: image.is_none(),
            read_only,
            find: None,
        });
        cx.notify();
        if image.is_some() {
            return;
        }
        let (id, path) = (self.id.clone(), item.path.clone());
        let task = crate::backend::run(async move { theseus::instance::read_instance_file(&id, &path).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let Some(editor) = this.editor.as_mut().filter(|e| e.area == area) else { return };
                editor.loading = false;
                match result {
                    Ok(bytes) => {
                        let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
                        editor.original = text.clone();
                        area.update(cx, |a, cx| a.set_text(text, cx));
                    }
                    Err(error) => {
                        this.editor = None;
                        super::show_error(&fl!("files-editor-failed-to-open-title"), &error, cx);
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn has_unsaved_changes(&self, cx: &App) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|e| e.image.is_none() && !e.loading && e.area.read(cx).text() != e.original)
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let text = editor.area.read(cx).text().to_string();
        let (id, path) = (self.id.clone(), editor.path.clone());
        let saved = text.clone();
        let task =
            crate::backend::run(async move { theseus::instance::write_instance_file(&id, &path, text.as_bytes(), false).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        if let Some(editor) = this.editor.as_mut() {
                            editor.original = saved;
                        }
                    }
                    Err(error) => super::show_error(&fl!("files-editor-save-failed-title"), &error, cx),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn revert(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            let original = editor.original.clone();
            editor.area.update(cx, |a, cx| a.set_text(original, cx));
        }
    }

    fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_mut() else { return };
        if editor.find.take().is_some() {
            editor.area.update(cx, |a, cx| a.set_highlights(Vec::new(), None, cx));
            cx.notify();
            return;
        }
        let query = cx.new(|cx| TextInput::new(fl!("files-editor-find-in-file"), cx));
        let replace = cx.new(|cx| TextInput::new(fl!("files-editor-replace-in-file"), cx));
        cx.subscribe(&query, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Changed => {
                if let Some(find) = this.editor.as_mut().and_then(|e| e.find.as_mut()) {
                    find.current = 0;
                }
                this.refresh_find(cx);
            }
            InputEvent::Submit => this.step_find(1, cx),
        })
        .detach();
        cx.subscribe(&replace, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Submit) {
                this.replace(false, cx);
            }
        })
        .detach();
        let focus = query.read(cx).focus_handle(cx);
        editor.find = Some(Find { query, replace, replace_open: false, matches: Vec::new(), current: 0 });
        window.focus(&focus, cx);
        cx.notify();
    }

    fn refresh_find(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_mut() else { return };
        let Some(find) = editor.find.as_mut() else { return };
        let query = find.query.read(cx).text().to_lowercase();
        let text = editor.area.read(cx).text().to_lowercase();
        find.matches = if query.is_empty() {
            Vec::new()
        } else {
            text.match_indices(&query).map(|(i, m)| i..i + m.len()).collect()
        };
        if find.current >= find.matches.len() {
            find.current = 0;
        }
        let (matches, current) = (find.matches.clone(), (!find.matches.is_empty()).then_some(find.current));
        editor.area.update(cx, |a, cx| a.set_highlights(matches, current, cx));
        cx.notify();
    }

    fn step_find(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(find) = self.editor.as_mut().and_then(|e| e.find.as_mut()) else { return };
        if find.matches.is_empty() {
            return;
        }
        let len = find.matches.len() as isize;
        find.current = ((find.current as isize + step).rem_euclid(len)) as usize;
        self.refresh_find(cx);
    }

    fn replace(&mut self, all: bool, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref() else { return };
        if editor.read_only {
            return;
        }
        let Some(find) = editor.find.as_ref() else { return };
        let with = find.replace.read(cx).text().to_string();
        let area = editor.area.clone();
        if all {
            for range in find.matches.iter().rev().cloned().collect::<Vec<_>>() {
                area.update(cx, |a, cx| a.replace_range(range, &with, cx));
            }
        } else if let Some(range) = find.matches.get(find.current).cloned() {
            area.update(cx, |a, cx| a.replace_range(range, &with, cx));
        }
        self.refresh_find(cx);
    }

    fn create(&mut self, dir: bool, name: String, cx: &mut Context<Self>) {
        let (id, path) = (self.id.clone(), join(&self.path, &name));
        let task = crate::backend::run(async move {
            if dir {
                theseus::instance::create_instance_directory(&id, &path).await
            } else {
                theseus::instance::write_instance_file(&id, &path, &[], true).await
            }
        });
        self.run(task, fl!("label-create-failed"), cx);
    }

    fn rename(&mut self, item: FileItem, name: String, cx: &mut Context<Self>) {
        let parent = item.path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
        let (id, destination) = (self.id.clone(), join(&parent, &name));
        let task =
            crate::backend::run(async move { theseus::instance::rename_instance_file(&id, &item.path, &destination).await });
        self.run(task, fl!("label-rename-failed"), cx);
    }

    fn move_item(&mut self, item: FileItem, destination: String, cx: &mut Context<Self>) {
        let destination = join(destination.trim_matches('/'), &item.name);
        let id = self.id.clone();
        let task =
            crate::backend::run(async move { theseus::instance::rename_instance_file(&id, &item.path, &destination).await });
        self.run(task, fl!("label-move-failed"), cx);
    }

    fn delete(&mut self, items: Vec<FileItem>, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            for item in items {
                theseus::instance::delete_instance_file(&id, &item.path, item.is_dir).await?;
            }
            Ok(())
        });
        self.selected.clear();
        self.run(task, fl!("label-delete-failed"), cx);
    }

    fn run(&mut self, task: impl std::future::Future<Output = anyhow::Result<()>> + 'static, failed: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if let Err(error) = result {
                    super::show_error(&failed, &error, cx);
                }
                this.reload(cx);
            })
        })
        .detach();
    }

    fn pick_upload(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(fl!("button-upload-files").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                let _ = this.update(cx, |this, cx| this.upload(paths, cx));
            }
        })
        .detach();
    }

    /// Copies local files into the current folder ("Adding files (n/total)").
    fn upload(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
        if paths.is_empty() || self.uploading.is_some() {
            return;
        }
        let total = paths.len();
        self.uploading = Some((0, total));
        cx.notify();
        let (id, dir) = (self.id.clone(), self.path.clone());
        cx.spawn(async move |this, cx| {
            for (i, path) in paths.into_iter().enumerate() {
                let (id, dir) = (id.clone(), dir.clone());
                let result = crate::backend::run(async move {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let bytes = tokio::fs::read(&path).await?;
                    theseus::instance::write_instance_file(&id, &join(&dir, &name), &bytes, false).await
                })
                .await;
                let stop = this
                    .update(cx, |this, cx| {
                        this.uploading = Some((i + 1, total));
                        cx.notify();
                        if let Err(error) = &result {
                            super::show_error(&fl!("label-upload-failed"), error, cx);
                        }
                        result.is_err()
                    })
                    .unwrap_or(true);
                if stop {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.uploading = None;
                this.reload(cx);
            });
        })
        .detach();
    }

    fn save_as(&self, item: &FileItem, cx: &mut Context<Self>) {
        let dir = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Downloads");
        let receiver = cx.prompt_for_new_path(&dir, Some(&item.name));
        let (id, path) = (self.id.clone(), item.path.clone());
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(destination))) = receiver.await {
                let result =
                    crate::backend::run(async move { theseus::instance::save_instance_file_as(&id, &path, &destination).await })
                        .await;
                if let Err(error) = result {
                    cx.update(|cx| super::show_error(&fl!("label-download-failed"), &error, cx));
                }
            }
        })
        .detach();
    }

    /// `file_extract_zip`: extracts a .zip next to itself, asking before overwriting files.
    fn extract(&mut self, item: FileItem, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let path = item.path.clone();
        let task = crate::backend::run(async move { extract_zip(&id, &path, true, true).await });
        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = task.await;
            cx.update(|cx| match result {
                Ok(conflicts) if conflicts.is_empty() => {
                    let _ = weak.update(cx, |this, cx| this.extract_confirmed(item.path.clone(), cx));
                }
                Ok(conflicts) => {
                    let view = cx.new(|_| ExtractConflictModal { conflicts, path: item.path.clone(), tab: weak.clone() });
                    open_modal(view, cx);
                }
                Err(error) => super::show_error(&fl!("label-extract-failed"), &error, cx),
            });
        })
        .detach();
    }

    fn extract_confirmed(&mut self, path: String, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move { extract_zip(&id, &path, true, false).await.map(|_| ()) });
        self.run(task, fl!("label-extract-failed"), cx);
    }

    fn row_menu(&self, item: &FileItem, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let weak = cx.weak_entity();
        let full = self.root.clone().unwrap_or_default().join(&item.path);
        let read_only = self.is_read_only(&item.path) || self.is_read_only(&self.path);
        let (name, full_text, reveal) = (item.name.clone(), full.to_string_lossy().into_owned(), full.clone());
        let mut items = vec![
            MenuItem::new(fl!("button-copy-filename"), move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(name.clone())))
                .icon("clipboard-copy"),
            MenuItem::new(fl!("button-copy-full-path"), move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(full_text.clone()))
            })
            .icon("clipboard-copy"),
            MenuItem::new(fl!("button-open-in-folder"), move |_, cx| cx.reveal_path(&reveal)).icon("folder-open"),
            MenuItem::Divider,
        ];
        let disabled = |m: MenuItem| if read_only { m.disabled(true) } else { m };
        if extension(&item.name) == "zip" && !item.is_dir {
            let (weak, it) = (weak.clone(), item.clone());
            items.push(disabled(
                MenuItem::new(fl!("button-extract"), move |_, cx| {
                    let _ = weak.update(cx, |this, cx| this.extract(it.clone(), cx));
                })
                .icon("package-open"),
            ));
            items.push(MenuItem::Divider);
        }
        let (w, it) = (weak.clone(), item.clone());
        items.push(disabled(
            MenuItem::new(fl!("servers-backups-history-rename"), move |_, cx| NameModal::rename(it.clone(), w.clone(), cx)).icon("edit"),
        ));
        let (w, it, current) = (weak.clone(), item.clone(), self.path.clone());
        items.push(disabled(
            MenuItem::new(fl!("button-move"), move |_, cx| MoveModal::open(it.clone(), current.clone(), w.clone(), cx))
                .icon("right-arrow"),
        ));
        if !item.is_dir {
            let (w, it) = (weak.clone(), item.clone());
            items.push(
                MenuItem::new(fl!("instance-files-save-as"), move |_, cx| {
                    let _ = w.update(cx, |this, cx| this.save_as(&it, cx));
                })
                .icon("download"),
            );
        }
        let (w, it) = (weak, item.clone());
        items.push(disabled(
            MenuItem::new(fl!("app-library-instance-action-delete"), move |_, cx| DeleteModal::open(vec![it.clone()], w.clone(), cx))
                .icon("trash")
                .tone(|t| t.red),
        ));
        items
    }

    fn navbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let editing = self.editor.as_ref().map(|e| (e.name.clone(), e.image.is_some(), e.find.is_some()));
        let segments: Vec<String> = self.path.split('/').filter(|s| !s.is_empty()).map(str::to_string).collect();
        let root_label = self
            .root
            .as_ref()
            .and_then(|r| r.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let crumb = |id: SharedString, label: String, current: bool, target: String, cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex_none()
                .h(px(36.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(12.))
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .text_color(if current { t.contrast } else { t.base })
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_4))
                .on_click(cx.listener(move |this, _, window, cx| this.navigate(target.clone(), window, cx)))
                .child(label)
        };
        let chevron = || icon_sized("chevron-right", px(16.), t.secondary);
        let mut trail = div().flex().items_center().min_w_0().overflow_hidden().ml(px(8.));
        if !root_label.is_empty() {
            trail = trail.child(crumb("crumb-root".into(), root_label, editing.is_none() && segments.is_empty(), String::new(), cx));
            if !segments.is_empty() || editing.is_some() {
                trail = trail.child(chevron());
            }
        }
        for (i, segment) in segments.iter().enumerate() {
            let target = segments[..=i].join("/");
            let current = editing.is_none() && i == segments.len() - 1;
            trail = trail.child(crumb(SharedString::from(format!("crumb-{i}")), segment.clone(), current, target, cx));
            if i + 1 < segments.len() || editing.is_some() {
                trail = trail.child(chevron());
            }
        }
        if let Some((name, ..)) = &editing {
            trail = trail.child(
                div().px(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).whitespace_nowrap().child(name.clone()),
            );
        }
        let busy = self.uploading.is_some() || self.is_read_only(&self.path);
        let actions: AnyElement = match editing {
            None => super::split_button(
                Button::new("files-upload")
                    .label(fl!("button-upload-files"))
                    .icon("upload")
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .size(ButtonSize::Lg)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.pick_upload(cx))),
                Button::new("files-upload-more")
                    .icon("chevron-down")
                    .tooltip(fl!("files-navbar-more-create-options"))
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .size(ButtonSize::Lg)
                    .disabled(busy)
                    .on_click(cx.listener(|_, event: &gpui::ClickEvent, _, cx| {
                        let (a, b) = (cx.weak_entity(), cx.weak_entity());
                        open_menu(
                            event.position(),
                            Anchor::TopRight,
                            vec![
                                MenuItem::new(fl!("files-navbar-new-file"), move |_, cx| NameModal::create(false, a.clone(), cx)).icon("box"),
                                MenuItem::new(fl!("files-navbar-new-folder"), move |_, cx| NameModal::create(true, b.clone(), cx))
                                    .icon("folder-open"),
                            ],
                            cx,
                        );
                    })),
            )
            .ml_auto()
            .flex_none()
            .into_any_element(),
            Some((_, false, find_open)) => Button::icon_button("files-find", "search", &fl!("files-navbar-find-in-file"))
                .kind(if find_open { ButtonKind::Colored(ButtonColor::Brand) } else { ButtonKind::Quiet(None) })
                .on_click(cx.listener(|this, _, window, cx| this.toggle_find(window, cx)))
                .into_any_element(),
            Some(_) => div().into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .min_h(px(42.))
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .child(
                                div()
                                    .id("files-home")
                                    .flex_none()
                                    .size(px(36.))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(t.surface_4)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.hover(t.surface_4)))
                                    .tooltip_text(fl!("files-navbar-back-to-home"))
                                    .on_click(cx.listener(|this, _, window, cx| this.navigate(String::new(), window, cx)))
                                    .child(icon_sized("home", px(20.), t.contrast)),
                            )
                            .child(trail),
                    )
                    .child(actions),
            )
            .when(self.editor.is_none(), |el| {
                el.child(
                    div()
                        .pt(px(16.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().child(InputFrame::new(&self.search).icon("search").medium()))
                        .child(
                            Button::icon_button("files-refresh", "refresh-cw", &if self.refreshing { fl!("labrys-instance-files-refreshing").to_string() } else { fl!("button-refresh") })
                                .kind(ButtonKind::Outlined(None))
                                .size(ButtonSize::Lg)
                                .circular(true)
                                .disabled(self.refreshing)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refreshing = true;
                                    this.reload(cx);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn table(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        // The table is a container query in the original (`@container`): Size from 640px,
        // Modified from 500px and Created from 900px.
        let width = window.viewport_size().width - px(65.) - crate::shell::sidebar_width() - crate::ui::PAGE_GUTTER - px(48.);
        let (show_size, show_created, show_modified) = (width >= px(640.), width >= px(900.), width >= px(500.));
        let wide = width >= px(900.);
        // `min-w-[51px]` on both the header and the rows; the header grows to its label, so
        // the rows take the same width to keep the columns lined up in longer languages.
        let actions_label = fl!("app-java-detection-columns-actions");
        let actions_w = crate::ui::text_width(&actions_label, px(16.), FontWeight::SEMIBOLD, window).ceil().max(px(51.));
        let items = self.visible(cx);
        let all = !items.is_empty() && items.iter().all(|i| self.selected.contains(&i.path));
        let some = items.iter().any(|i| self.selected.contains(&i.path));

        let grow = |el: gpui::Div, g: f32, min: f32| {
            let mut el = el.flex_basis(relative(0.)).min_w(px(min));
            el.style().flex_grow = Some(g);
            el.style().flex_shrink = Some(1.);
            el
        };
        let header_button = |id: &'static str, label: String, field: SortField, cx: &mut Context<Self>| {
            let active = self.sort == field;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if active { t.contrast } else { t.secondary })
                .cursor_pointer()
                .hover(|s| s.text_color(t.base))
                .on_click(cx.listener(move |this, _, _, cx| this.set_sort(field, cx)))
                .child(label)
                .when(active, |el| el.child(icon_sized(if self.desc { "chevron-down" } else { "chevron-up" }, px(16.), t.contrast)))
        };
        let visible_paths: Vec<String> = items.iter().map(|i| i.path.clone()).collect();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .h(px(48.))
            .px(px(12.))
            .bg(t.surface_3)
            .rounded_t(px(19.))
            .child(
                grow(div().flex().items_center().gap(px(16.)), 2.5, 0.)
                    .child(Checkbox::new("files-select-all", all).indeterminate(some && !all).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if visible_paths.iter().all(|p| this.selected.contains(p)) {
                                this.selected.clear();
                            } else {
                                this.selected.extend(visible_paths.iter().cloned());
                            }
                            cx.notify();
                        },
                    )))
                    .child(header_button("sort-name", fl!("files-validation-name-label"), SortField::Name, cx)),
            )
            .when(show_size, |el| el.child(grow(div(), 0.5, 100.).child(header_button("sort-size", fl!("image-viewer-editor-size"), SortField::Size, cx))))
            .when(show_created, |el| {
                el.child(grow(div().ml(px(32.)), 0.6, 160.).child(header_button("sort-created", fl!("servers-backups-history-column-created"), SortField::Created, cx)))
            })
            .when(show_modified, |el| {
                el.child(
                    grow(div().when(wide, |el| el.ml(px(32.))), 0.6, 160.)
                        .child(header_button("sort-modified", fl!("files-table-header-modified"), SortField::Modified, cx)),
                )
            })
            .child(
                div()
                    .w(actions_w)
                    .flex_none()
                    .when(wide, |el| el.ml(px(32.)))
                    .text_right()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.secondary)
                    .whitespace_nowrap()
                    .child(actions_label.clone()),
            );

        let count = items.len();
        let rows: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let selected = self.selected.contains(&item.path);
                let clickable = item.is_dir || can_open(&item.name);
                let bg = if selected {
                    t.surface_2_5
                } else if index % 2 == 0 {
                    t.surface_2
                } else {
                    t.surface_1_5
                };
                let size = if item.is_dir {
                    fl!("label-item-count", count = item.count.unwrap_or(0))
                } else {
                    item.size.map(format_bytes).unwrap_or_default()
                };
                let (open, toggle, menu, rmenu) = (item.clone(), item.path.clone(), item.clone(), item.clone());
                let group = SharedString::from(format!("file-row-{index}"));
                div()
                    .id(SharedString::from(format!("file-{}", item.path)))
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .px(px(12.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(t.surface_4)
                    .bg(bg)
                    .when(index + 1 == count, |el| el.rounded_b(px(19.)))
                    .when(clickable, |el| el.cursor_pointer().hover(|s| s.bg(t.surface_2_5)))
                    .on_click(cx.listener(move |this, _, window, cx| this.open_item(&open, window, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            let items = this.row_menu(&rmenu, cx);
                            open_menu(event.position, Anchor::TopLeft, items, cx);
                        }),
                    )
                    .child(
                        grow(div().flex().items_center().gap(px(16.)), 2.5, 0.)
                            .child(
                                div().id(SharedString::from(format!("file-check-{index}"))).on_click(|_, _, cx| cx.stop_propagation()).child(
                                    Checkbox::new(SharedString::from(format!("file-select-{index}")), selected).on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if !this.selected.remove(&toggle) {
                                                this.selected.insert(toggle.clone());
                                            }
                                            cx.notify();
                                        },
                                    )),
                                ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .min_w_0()
                                    .child(
                                        icon_sized(item_icon(item), px(20.), t.base)
                                            .group_hover(group.clone(), |s| s.text_color(t.contrast)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_color(t.base)
                                            .group_hover(group.clone(), |s| s.text_color(t.contrast))
                                            .child(item.name.clone()),
                                    ),
                            ),
                    )
                    .when(show_size, |el| {
                        el.child(grow(div(), 0.5, 100.).text_size(px(14.)).text_color(t.secondary).whitespace_nowrap().child(size))
                    })
                    .when(show_created, |el| {
                        el.child(
                            grow(div().ml(px(32.)), 0.6, 160.)
                                .text_size(px(14.))
                                .text_color(t.secondary)
                                .whitespace_nowrap()
                                .child(format_time(item.created)),
                        )
                    })
                    .when(show_modified, |el| {
                        el.child(
                            grow(div().when(wide, |el| el.ml(px(32.))), 0.6, 160.)
                                .text_size(px(14.))
                                .text_color(t.secondary)
                                .whitespace_nowrap()
                                .child(format_time(item.modified)),
                        )
                    })
                    .child(
                        div().w(actions_w).flex_none().when(wide, |el| el.ml(px(32.))).flex().justify_end().child(
                            Button::icon_button(SharedString::from(format!("file-actions-{index}")), "more-horizontal", &actions_label)
                                .kind(ButtonKind::Quiet(None))
                                .circular(true)
                                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                                    cx.stop_propagation();
                                    let items = this.row_menu(&menu, cx);
                                    open_menu(event.position(), Anchor::TopRight, items, cx);
                                })),
                        ),
                    )
                    .into_any_element()
            })
            .collect();

        let body: AnyElement = if self.error {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .py(px(48.))
                .border_t_1()
                .border_color(t.surface_4)
                .bg(t.surface_2)
                .rounded_b(px(19.))
                .child(icon_sized("folder-open", px(48.), t.secondary))
                .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("files-layout-error-title")))
                .child(div().text_color(t.secondary).child(fl!("files-layout-error-message")))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(Button::new("files-retry").label(fl!("app-settings-synced-options-game-settings-retry")).icon("refresh-cw").on_click(cx.listener(|this, _, _, cx| this.reload(cx))))
                        .child(
                            Button::new("files-go-home")
                                .label(fl!("labrys-instance-files-go-home"))
                                .icon("home")
                                .on_click(cx.listener(|this, _, window, cx| this.navigate(String::new(), window, cx))),
                        ),
                )
                .into_any_element()
        } else if rows.is_empty() && self.items.as_ref().is_some_and(|i| i.is_empty()) {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .py(px(64.))
                .border_t_1()
                .border_color(t.surface_4)
                .bg(t.surface_2)
                .rounded_b(px(19.))
                .child(icon_sized("folder-open", px(72.), t.base))
                .child(div().mt(px(16.)).child(crate::ui::heading(fl!("files-layout-empty-folder-title"), cx)))
                .child(div().text_color(t.base).child(fl!("files-layout-empty-folder-description")))
                .into_any_element()
        } else {
            div().flex().flex_col().children(rows).into_any_element()
        };

        div()
            .id("files-table")
            .flex()
            .flex_col()
            .rounded(px(20.))
            .border_1()
            .border_color(if self.drag_over { t.brand } else { t.surface_4 })
            .shadow(crate::pages::home::card_shadow())
            .drag_over::<ExternalPaths>(|style, _, _, _| style)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.drag_over = false;
                this.upload(paths.paths().to_vec(), cx);
            }))
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn editor_view(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let editor = self.editor.as_ref().expect("editing");
        let height = (window.viewport_size().height - px(320.)).max(px(300.));
        let content: AnyElement = if let Some(path) = &editor.image {
            div()
                .h(height)
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(19.))
                .bg(t.surface_2)
                .child(img(path.clone()).max_w_full().max_h_full().object_fit(gpui::ObjectFit::Contain).with_fallback({
                    let color = t.secondary;
                    move || div().text_color(color).child(fl!("files-image_viewer-load_failed")).into_any_element()
                }))
                .into_any_element()
        } else if editor.loading {
            div().h(height).flex().items_center().justify_center().rounded(px(19.)).bg(t.surface_2).child(spinner("file-loading", px(32.), t.secondary)).into_any_element()
        } else {
            div().h(height).rounded(px(19.)).bg(t.surface_2).py(px(8.)).child(editor.area.clone()).into_any_element()
        };
        let find = editor.find.as_ref().map(|find| {
            let status = if !find.matches.is_empty() {
                fl!("files-editor-find-match-count", current = (find.current + 1), total = find.matches.len())
            } else if !find.query.read(cx).text().is_empty() {
                fl!("files-editor-find-no-results").into()
            } else {
                String::new()
            };
            let none = find.matches.is_empty();
            div()
                .absolute()
                .top(px(12.))
                .right(px(12.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(6.))
                .rounded(px(16.))
                .border_1()
                .border_color(t.surface_5)
                .bg(t.surface_3)
                .shadow_lg()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            Button::icon_button("find-toggle-replace", if find.replace_open { "chevron-down" } else { "chevron-right" }, &fl!("files-editor-find-toggle-replace"))
                                .kind(ButtonKind::Quiet(None))
                                .disabled(editor.read_only)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(find) = this.editor.as_mut().and_then(|e| e.find.as_mut()) {
                                        find.replace_open = !find.replace_open;
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(div().w(px(176.)).child(InputFrame::new(&find.query).small()))
                        .child(div().min_w(px(96.)).px(px(4.)).text_size(px(14.)).text_color(t.secondary).child(status))
                        .child(
                            Button::icon_button("find-prev", "chevron-up", &fl!("files-editor-find-previous-match"))
                                .kind(ButtonKind::Quiet(None))
                                .disabled(none)
                                .on_click(cx.listener(|this, _, _, cx| this.step_find(-1, cx))),
                        )
                        .child(
                            Button::icon_button("find-next", "chevron-down", &fl!("files-editor-find-next-match"))
                                .kind(ButtonKind::Quiet(None))
                                .disabled(none)
                                .on_click(cx.listener(|this, _, _, cx| this.step_find(1, cx))),
                        )
                        .child(div().mx(px(2.)).w(px(1.)).h(px(16.)).bg(t.surface_5))
                        .child(
                            Button::icon_button("find-close", "x", &fl!("image-viewer-close"))
                                .kind(ButtonKind::Quiet(None))
                                .on_click(cx.listener(|this, _, window, cx| this.toggle_find(window, cx))),
                        ),
                )
                .when(find.replace_open, |el| {
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(div().w(px(36.)))
                            .child(div().w(px(176.)).child(InputFrame::new(&find.replace).small()))
                            .child(
                                Button::new("find-replace")
                                    .label(fl!("files-editor-replace-in-file"))
                                    .kind(ButtonKind::Outlined(None))
                                    .size(ButtonSize::Sm)
                                    .disabled(none || editor.read_only)
                                    .on_click(cx.listener(|this, _, _, cx| this.replace(false, cx))),
                            )
                            .child(
                                Button::new("find-replace-all")
                                    .label(fl!("files-editor-replace-all"))
                                    .kind(ButtonKind::Outlined(None))
                                    .size(ButtonSize::Sm)
                                    .disabled(none || editor.read_only)
                                    .on_click(cx.listener(|this, _, _, cx| this.replace(true, cx))),
                            ),
                    )
                })
        });
        div()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(20.))
            .border_1()
            .border_color(t.surface_4)
            .shadow(crate::pages::home::card_shadow())
            .child(content)
            .children(find)
            .into_any_element()
    }

    /// The floating bars: unsaved editor changes, or the selection's bulk actions.
    pub fn floating_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = cx.theme().clone();
        if self.has_unsaved_changes(cx) {
            return Some(super::floating_bar(
                "files-unsaved",
                div()
                    .px(px(8.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.contrast)
                    .child(fl!("files-layout-unsaved-changes"))
                    .into_any_element(),
                div()
                    .ml_auto()
                    .flex()
                    .gap(px(8.))
                    .child(
                        Button::new("files-reset")
                            .label(fl!("profile-restrict-user-reset-button"))
                            .icon("history")
                            .kind(ButtonKind::Quiet(None))
                            .on_click(cx.listener(|this, _, _, cx| this.revert(cx))),
                    )
                    .child(
                        Button::new("files-save")
                            .label(fl!("sharing-invite-players-modal-save-button"))
                            .icon("save")
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .disabled(self.editor.as_ref().is_some_and(|e| e.read_only))
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
                    .into_any_element(),
                cx,
            ));
        }
        if let Some((done, total)) = self.uploading {
            return Some(super::floating_bar(
                "files-uploading",
                div()
                    .px(px(8.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.contrast)
                    .child(fl!("instance-files-adding-files", completed = done, total = total))
                    .into_any_element(),
                div().into_any_element(),
                cx,
            ));
        }
        if self.selected.is_empty() || self.editor.is_some() {
            return None;
        }
        let count = self.selected.len();
        let selection: Vec<FileItem> =
            self.items.iter().flatten().filter(|i| self.selected.contains(&i.path)).cloned().collect();
        let read_only = selection.iter().any(|i| self.is_read_only(&i.path));
        let weak = cx.weak_entity();
        Some(super::floating_bar(
            "files-selection",
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(div().px(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("content-selection-bar-selected-count-simple", count = count)))
                .child(div().mx(px(4.)).w(px(1.)).h(px(24.)).bg(t.surface_5))
                .child(
                    Button::new("files-clear")
                        .label(fl!("time-frame-picker-clear-range"))
                        .kind(ButtonKind::Quiet(None))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.selected.clear();
                            cx.notify();
                        })),
                )
                .into_any_element(),
            div()
                .ml_auto()
                .child(
                    Button::new("files-bulk-delete")
                        .label(fl!("app-library-instance-action-delete"))
                        .icon("trash")
                        .kind(ButtonKind::Quiet(Some(ButtonColor::Red)))
                        .disabled(read_only)
                        .when(read_only, |b| b.tooltip(fl!("instance-files-managed-content-read-only")))
                        .on_click(move |_, _, cx| DeleteModal::open(selection.clone(), weak.clone(), cx)),
                )
                .into_any_element(),
            cx,
        ))
    }
}

impl Render for FilesTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let body: AnyElement = if self.items.is_none() && self.editor.is_none() {
            div().py(px(48.)).flex().justify_center().child(spinner("files-loading", px(32.), t.secondary)).into_any_element()
        } else if self.editor.is_some() {
            self.editor_view(window, cx)
        } else {
            self.table(window, cx)
        };
        let navbar = self.navbar(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .pb(if self.selected.is_empty() && !self.has_unsaved_changes(cx) { px(0.) } else { px(88.) })
            .child(navbar)
            .child(body)
    }
}

/// `file_extract_zip` from the app's Tauri commands: returns the files that already exist on a dry
/// run, otherwise writes every entry (overwriting when `overwrite` is set).
async fn extract_zip(id: &str, path: &str, overwrite: bool, dry_run: bool) -> anyhow::Result<Vec<String>> {
    let (id, path) = (id.to_string(), path.to_string());
    crate::backend::run(async move {
        use std::io::Read as _;
        theseus::instance::validate_instance_file_write(&id, &path).await?;
        let parent = path.trim_start_matches('/').rsplit_once('/').map_or("", |(p, _)| p).to_string();
        let bytes = theseus::instance::read_instance_file(&id, &path).await?;
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
        let mut entries = Vec::new();
        for index in 0..archive.len() {
            let name = archive.by_index_raw(index)?.name()?.to_string();
            if name.ends_with('/') {
                continue;
            }
            if name.starts_with('/') || name.contains('\\') {
                anyhow::bail!("invalid archive path");
            }
            let target = join(&parent, &name);
            let resolved = theseus::instance::validate_instance_file_write(&id, &target).await?;
            entries.push((index, target, resolved));
        }
        if dry_run {
            return Ok(entries.iter().filter(|(_, _, p)| p.exists()).map(|(_, n, _)| n.clone()).collect());
        }
        for (index, target, resolved) in entries {
            if !overwrite && resolved.exists() {
                continue;
            }
            let mut data = Vec::new();
            archive.by_index(index)?.read_to_end(&mut data)?;
            theseus::instance::write_instance_file(&id, &target, &data, !overwrite).await?;
        }
        Ok(Vec::new())
    })
    .await
}

/// `FileCreateItemModal` and `FileRenameItemModal`: one name field with validation.
struct NameModal {
    title: String,
    label: String,
    button: (String, &'static str),
    dir: bool,
    input: Entity<TextInput>,
    submitted: bool,
    focused: bool,
    on_submit: Box<dyn Fn(String, &mut App)>,
}

impl NameModal {
    fn open(
        title: String,
        label: String,
        placeholder: &str,
        initial: &str,
        button: (String, &'static str),
        dir: bool,
        on_submit: impl Fn(String, &mut App) + 'static,
        cx: &mut App,
    ) {
        let placeholder = placeholder.to_string();
        let initial = initial.to_string();
        let view = cx.new(|cx| {
            let input = cx.new(|cx| {
                let mut input = TextInput::new(placeholder, cx);
                input.set_text(initial, cx);
                input
            });
            cx.subscribe(&input, |this: &mut Self, _, event: &InputEvent, cx| match event {
                InputEvent::Submit => this.submit(cx),
                InputEvent::Changed => cx.notify(),
            })
            .detach();
            Self { title, label, button, dir, input, submitted: false, focused: false, on_submit: Box::new(on_submit) }
        });
        open_modal(view, cx);
    }

    fn create(dir: bool, tab: gpui::WeakEntity<FilesTab>, cx: &mut App) {
        Self::open(
            if dir { fl!("labrys-instance-files-create-folder-header") } else { fl!("labrys-instance-files-create-file-header") },
            fl!("files-validation-name-label"),
            &if dir { fl!("files-create-modal-placeholder-directory") } else { fl!("files-create-modal-placeholder-file") },
            "",
            (if dir { fl!("labrys-instance-files-create-folder-button") } else { fl!("labrys-instance-files-create-file-button") }, "plus"),
            dir,
            move |name, cx| {
                let _ = tab.update(cx, |this, cx| this.create(dir, name, cx));
            },
            cx,
        );
    }

    fn rename(item: FileItem, tab: gpui::WeakEntity<FilesTab>, cx: &mut App) {
        let dir = item.is_dir;
        Self::open(
            fl!("files-rename-modal-header", name = item.name.clone()),
            fl!("files-rename-modal-new-name-label"),
            "",
            &item.name.clone(),
            (fl!("servers-backups-history-rename").into(), "edit"),
            dir,
            move |name, cx| {
                let item = item.clone();
                let _ = tab.update(cx, |this, cx| this.rename(item, name, cx));
            },
            cx,
        );
    }

    fn error(&self, cx: &App) -> Option<String> {
        let name = self.input.read(cx).text();
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c.is_whitespace() || (!self.dir && c == '.');
        if name.is_empty() {
            Some(fl!("files-validation-name-required"))
        } else if !name.chars().all(allowed) {
            Some(if self.dir {
                fl!("files-validation-name-invalid-directory")
            } else {
                fl!("files-validation-name-invalid-file")
            })
        } else {
            None
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        self.submitted = true;
        cx.notify();
        if self.error(cx).is_some() {
            return;
        }
        let name = self.input.read(cx).text().to_string();
        close_modal(cx);
        (self.on_submit)(name, cx);
    }
}

impl Render for NameModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.focused, true) {
            let focus = self.input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        let t = cx.theme().clone();
        let error = self.submitted.then(|| self.error(cx)).flatten();
        ModalFrame::new(self.title.clone())
            .width(px(500.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .min_w(px(400.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(self.label.clone()))
                    .child(InputFrame::new(&self.input))
                    .when_some(error.clone(), |el, e| el.child(div().text_size(px(14.)).text_color(t.red).child(e))),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("name-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("name-submit")
                            .label(self.button.0.clone())
                            .icon(self.button.1)
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .disabled(error.is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }
}

/// `FileMoveItemModal`.
struct MoveModal {
    item: FileItem,
    current: String,
    input: Entity<TextInput>,
    tab: gpui::WeakEntity<FilesTab>,
    focused: bool,
}

impl MoveModal {
    fn open(item: FileItem, current: String, tab: gpui::WeakEntity<FilesTab>, cx: &mut App) {
        let view = cx.new(|cx| {
            let input = cx.new(|cx| TextInput::new(fl!("files-move-modal-destination-placeholder"), cx));
            cx.subscribe(&input, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Submit) {
                    this.submit(cx);
                }
            })
            .detach();
            Self { item, current, input, tab, focused: false }
        });
        open_modal(view, cx);
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let destination = self.input.read(cx).text().to_string();
        let item = self.item.clone();
        close_modal(cx);
        let _ = self.tab.update(cx, |this, cx| this.move_item(item, destination, cx));
    }
}

impl Render for MoveModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.focused, true) {
            let focus = self.input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        let t = cx.theme().clone();
        let location = format!("/{}", join(&self.current, &self.item.name));
        ModalFrame::new(if self.item.is_dir { fl!("labrys-instance-files-move-folder") } else { fl!("labrys-instance-files-move-file") })
            .width(px(500.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .min_w(px(400.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("files-move-modal-current-location")))
                            .child(div().text_color(t.secondary).child(location)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("files-move-modal-destination-path")))
                            .child(InputFrame::new(&self.input)),
                    ),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("move-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("move-submit")
                            .label(fl!("button-move"))
                            .icon("right-arrow")
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }
}

/// `FileDeleteItemModal` (one item) or the bulk delete confirmation.
struct DeleteModal {
    items: Vec<FileItem>,
    tab: gpui::WeakEntity<FilesTab>,
}

impl DeleteModal {
    fn open(items: Vec<FileItem>, tab: gpui::WeakEntity<FilesTab>, cx: &mut App) {
        if items.is_empty() {
            return;
        }
        let view = cx.new(|_| Self { items, tab });
        open_modal(view, cx);
    }
}

impl Render for DeleteModal {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (header, warning) = match self.items.as_slice() {
            [item] => (
                fl!("files-delete-modal-deleting-name", name = item.name.clone()),
                if item.is_dir {
                    fl!("files-delete-modal-warning-folder")
                } else {
                    fl!("files-delete-modal-warning-file")
                },
            ),
            items => (
                fl!("labrys-instance-files-deleting-items", count = items.len()),
                fl!("labrys-instance-files-these-items-will-be-permanently-deleted"),
            ),
        };
        ModalFrame::new(fl!("files-delete-modal-header"))
            .width(px(500.))
            .child(div().min_w(px(400.)).child(Admonition::new(AdmonitionKind::Critical).header(header).child(warning)))
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("delete-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("delete-confirm")
                            .label(fl!("app-library-instance-action-delete"))
                            .icon("trash")
                            .kind(ButtonKind::Colored(ButtonColor::Red))
                            .on_click(cx_listener_delete(self.items.clone(), self.tab.clone())),
                    ),
            )
    }
}

fn cx_listener_delete(
    items: Vec<FileItem>,
    tab: gpui::WeakEntity<FilesTab>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        close_modal(cx);
        let items = items.clone();
        let _ = tab.update(cx, |this, cx| this.delete(items, cx));
    }
}

/// `FileUnsavedChangesModal`.
struct UnsavedChangesModal {
    on_choice: Box<dyn Fn(bool, &mut Window, &mut App)>,
}

impl UnsavedChangesModal {
    fn open(on_choice: impl Fn(bool, &mut Window, &mut App) + 'static, cx: &mut App) {
        let view = cx.new(|_| Self { on_choice: Box::new(on_choice) });
        open_modal(view, cx);
    }
}

impl Render for UnsavedChangesModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        ModalFrame::new(fl!("files-unsaved-changes-modal-header"))
            .width(px(500.))
            .child(div().text_color(t.secondary).child(fl!("labrys-instance-files-you-have-unsaved-changes-do-you")))
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("unsaved-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("unsaved-discard")
                            .label(fl!("files-unsaved-changes-modal-discard"))
                            .icon("trash")
                            .kind(ButtonKind::Colored(ButtonColor::Red))
                            .on_click(cx.listener(|this, _, window, cx| {
                                close_modal(cx);
                                (this.on_choice)(false, window, cx);
                            })),
                    )
                    .child(
                        Button::new("unsaved-save")
                            .label(fl!("sharing-invite-players-modal-save-button"))
                            .icon("save")
                            .kind(ButtonKind::Colored(ButtonColor::Green))
                            .on_click(cx.listener(|this, _, window, cx| {
                                close_modal(cx);
                                (this.on_choice)(true, window, cx);
                            })),
                    ),
            )
    }
}

/// `FileUploadConflictModal` for extracting: lists files that would be overwritten.
struct ExtractConflictModal {
    conflicts: Vec<String>,
    path: String,
    tab: gpui::WeakEntity<FilesTab>,
}

impl Render for ExtractConflictModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let shown: Vec<String> = self.conflicts.iter().take(50).cloned().collect();
        let more = self.conflicts.len().saturating_sub(shown.len());
        ModalFrame::new(fl!("files-conflict-modal-header"))
            .width(px(560.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        Admonition::new(AdmonitionKind::Warning)
                            .header(fl!("files-conflict-modal-warning-header"))
                            .child(fl!("labrys-instance-files-conflicts-replaced", count = self.conflicts.len())),
                    )
                    .child(crate::ui::with_scrollbar(
                        div()
                            .id("extract-conflicts")
                            .max_h(px(240.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .font_family("monospace")
                            .text_size(px(13.))
                            .text_color(t.secondary)
                            .children(shown)
                            .when(more > 0, |el| el.child(fl!("labrys-instance-files-and-more", count = more))),
                        "extract-conflicts-scrollbar",
                        None,
                        crate::ui::ScrollbarStyle::Native,
                        window,
                        cx,
                    )),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("extract-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("extract-proceed")
                            .label(fl!("labrys-instance-files-proceed"))
                            .icon("package-open")
                            .kind(ButtonKind::Colored(ButtonColor::Orange))
                            .on_click(cx.listener(|this, _, _, cx| {
                                close_modal(cx);
                                let path = this.path.clone();
                                let _ = this.tab.update(cx, |tab, cx| tab.extract_confirmed(path, cx));
                            })),
                    ),
            )
    }
}
