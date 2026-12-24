//! The Logs tab (`pages/instance/logs` → `UI/layouts/shared/console`): live and past game logs.

use std::collections::HashSet;

use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, UniformListScrollHandle, Window, anchored, deferred, div, point, prelude::FluentBuilder as _, px,
    uniform_list,
};
use theseus::event::{AppEvent, LogEvent, ProcessPayloadType};
use theseus::logs::LogType;

use crate::theme::ActiveTheme as _;
use crate::ui::{
    Button, ButtonColor, ButtonKind, ButtonSize, Dropdown, InputEvent, InputFrame, ModalFrame, TextInput, close_modal,
    icon_sized, open_modal, spinner,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Level {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl Level {
    fn label(self) -> String {
        match self {
            Self::Error => fl!("label-error").to_string(),
            Self::Warn => fl!("monolith-instance-logs-warn").to_string(),
            Self::Info => fl!("servers-notice-heading-info").to_string(),
            Self::Debug => fl!("monolith-instance-logs-debug").to_string(),
            Self::Trace => fl!("monolith-instance-logs-trace").to_string(),
        }
    }
}

/// `log-level.ts`: the level a line belongs to, if any.
fn detect_level(line: &str) -> Option<Level> {
    if line.contains("/INFO") || line.contains("[System] [CHAT]") {
        return Some(Level::Info);
    }
    if line.contains("/WARN") {
        return Some(Level::Warn);
    }
    if line.contains("/DEBUG") {
        return Some(Level::Debug);
    }
    if line.contains("/TRACE") {
        return Some(Level::Trace);
    }
    const ERROR_TRIGGERS: [&str; 6] = ["/ERROR", "Exception:", ":?]", "Error", "[thread", "\tat"];
    ERROR_TRIGGERS.iter().any(|t| line.contains(t)).then_some(Level::Error)
}

#[derive(Clone)]
struct Line {
    text: SharedString,
    level: Option<Level>,
}

impl Line {
    fn new(text: &str, previous: Option<Level>) -> Self {
        // Continuation lines (stack traces) inherit the level of the line they belong to.
        let level = detect_level(text).or(if text.starts_with('\t') || text.starts_with("Caused by") { previous } else { None });
        Self { text: text.replace('\t', "    ").into(), level }
    }
}

#[derive(Clone)]
struct LogFile {
    log_type: LogType,
    filename: String,
}

pub struct LogsTab {
    id: String,
    files: Vec<LogFile>,
    /// 0 = Live Log, otherwise `files[selected - 1]`.
    selected: usize,
    live: Vec<Line>,
    historical: Vec<Line>,
    loading: bool,
    search: Entity<TextInput>,
    filters: HashSet<Level>,
    scroll: UniformListScrollHandle,
    fullscreen: bool,
    focus: FocusHandle,
}

fn censored(s: theseus::logs::CensoredString) -> String {
    match serde_json::to_value(&s) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

fn push_lines(target: &mut Vec<Line>, text: &str) {
    for raw in text.lines() {
        let previous = target.last().and_then(|l| l.level);
        target.push(Line::new(raw, previous));
    }
}

impl LogsTab {
    pub fn new(id: String, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("monolith-instance-logs-search-logs"), cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let store = crate::shell::store(cx);
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let listen_id = id.clone();
        super::listen(cx, move |this: &mut Self, event, cx| match event {
            AppEvent::Log(payload) if payload.instance_id == listen_id => {
                let lines: Vec<String> = match &payload.event {
                    LogEvent::Log4j(event) => {
                        // Mirrors theseus' `format_log4j_entry` so live lines match the hydrated buffer.
                        let mut out = Vec::new();
                        if let Some(message) = &event.message {
                            let time = event
                                .timestamp_millis
                                .and_then(|ms| {
                                    let dt = if ms > i32::MAX as i64 {
                                        chrono::DateTime::from_timestamp_millis(ms)
                                    } else {
                                        chrono::DateTime::from_timestamp(ms, 0)
                                    };
                                    dt.map(|d| d.with_timezone(&chrono::Local).format("[%H:%M:%S]").to_string())
                                })
                                .unwrap_or_else(|| "[??:??:??]".into());
                            let logger = event
                                .logger_name
                                .as_deref()
                                .filter(|l| !l.is_empty())
                                .map(|l| format!("{l}/"))
                                .unwrap_or_default();
                            out.push(format!(
                                "{time} [{}] [{logger}{}]: {}",
                                event.thread_name.as_deref().unwrap_or(""),
                                event.level.as_deref().unwrap_or(""),
                                message.trim()
                            ));
                        }
                        if let Some(throwable) = &event.throwable {
                            out.extend(throwable.lines().filter(|l| !l.is_empty()).map(str::to_string));
                        }
                        out
                    }
                    LogEvent::Legacy { message } => message.lines().map(str::to_string).collect(),
                };
                this.append_live(&lines.join("\n"), cx);
            }
            AppEvent::Process(payload) if payload.instance_id == listen_id => {
                if matches!(payload.event, ProcessPayloadType::Launched) {
                    this.live.clear();
                    cx.notify();
                }
                this.load_files(cx);
            }
            _ => {}
        });
        let mut tab = Self {
            id,
            files: Vec::new(),
            selected: 0,
            live: Vec::new(),
            historical: Vec::new(),
            loading: true,
            search,
            filters: HashSet::new(),
            scroll: UniformListScrollHandle::new(),
            fullscreen: false,
            focus: cx.focus_handle(),
        };
        tab.hydrate_live(cx);
        tab.load_files(cx);
        tab
    }

    fn running(&self, cx: &App) -> bool {
        crate::shell::store(cx).read(cx).is_running(&self.id)
    }

    fn hydrate_live(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move { theseus::logs::get_live_log_buffer(&id).await.map(censored) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.loading = false;
                if let Ok(text) = result {
                    let mut lines = Vec::new();
                    push_lines(&mut lines, &text);
                    this.live = lines;
                    this.scroll.scroll_to_bottom();
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn load_files(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move { theseus::logs::get_logs(&id, Some(true)).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(logs) => {
                        let selected = this.selected_file().map(|f| f.filename.clone());
                        this.files = logs
                            .into_iter()
                            .filter(|log| {
                                let name = log.filename.as_str();
                                name != "latest_stdout.log"
                                    && name != "latest_stdout"
                                    && name != "launcher_log.txt"
                                    && (name.contains(".log") || name.ends_with(".txt"))
                            })
                            .map(|log| LogFile { log_type: log.log_type, filename: log.filename })
                            .collect();
                        // Keep the same file selected after the list changes.
                        if let Some(name) = selected {
                            this.selected = this
                                .shown_files(cx)
                                .iter()
                                .position(|f| f.filename == name)
                                .map(|i| i + 1)
                                .unwrap_or(0);
                        }
                    }
                    Err(error) => super::show_error(&fl!("monolith-instance-logs-couldnt-load-logs"), &error, cx),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Files shown in the source picker; `latest.log` is hidden while the game runs.
    fn shown_files(&self, cx: &App) -> Vec<LogFile> {
        let running = self.running(cx);
        self.files.iter().filter(|f| !(running && f.filename == "latest.log")).cloned().collect()
    }

    fn selected_file(&self) -> Option<&LogFile> {
        if self.selected == 0 { None } else { self.files.get(self.selected - 1) }
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        self.historical.clear();
        if index == 0 {
            self.scroll.scroll_to_bottom();
            cx.notify();
            return;
        }
        let Some(file) = self.shown_files(cx).get(index - 1).cloned() else { return };
        self.loading = true;
        cx.notify();
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            theseus::logs::get_output_by_filename(&id, file.log_type, &file.filename).await.map(censored)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(text) => {
                        let mut lines = Vec::new();
                        push_lines(&mut lines, &text);
                        this.historical = lines;
                        this.scroll.scroll_to_bottom();
                    }
                    Err(error) => super::show_error(&fl!("monolith-instance-logs-couldnt-read-the-log-file"), &error, cx),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn append_live(&mut self, text: &str, cx: &mut Context<Self>) {
        // Follow new output only while the view is already at the bottom, like xterm.
        let at_bottom = self.scroll.is_scrolled_to_end().unwrap_or(true);
        push_lines(&mut self.live, text);
        if self.selected == 0 && at_bottom {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn lines(&self) -> &[Line] {
        if self.selected == 0 { &self.live } else { &self.historical }
    }

    fn visible_lines(&self, cx: &App) -> Vec<Line> {
        let query = self.search.read(cx).text().to_lowercase();
        self.lines()
            .iter()
            .filter(|l| self.filters.is_empty() || l.level.is_some_and(|lv| self.filters.contains(&lv)))
            .filter(|l| query.is_empty() || l.text.to_lowercase().contains(&query))
            .cloned()
            .collect()
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.shown_files(cx).get(self.selected.wrapping_sub(1)).cloned() else { return };
        let weak = cx.weak_entity();
        let view = cx.new(|_| DeleteLogModal { file, tab: weak });
        open_modal(view, cx);
    }

    fn set_fullscreen(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.fullscreen = on;
        if on {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn console(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let running = self.running(cx);
        let live = self.selected == 0;
        let has_logs = !self.lines().is_empty();
        let shown = self.shown_files(cx);

        let mut options: Vec<SharedString> = vec![fl!("monolith-instance-logs-live-log").into()];
        options.extend(shown.iter().map(|f| SharedString::from(f.filename.clone())));
        let weak = cx.weak_entity();
        let source = Dropdown::new("log-source", options, Some(self.selected)).width(px(220.)).on_select(move |i, _, cx| {
            let _ = weak.update(cx, |this, cx| this.select(i, cx));
        });

        let present: HashSet<Level> = self.lines().iter().filter_map(|l| l.level).collect();
        let mut levels = vec![Level::Error, Level::Warn, Level::Info];
        for extra in [Level::Debug, Level::Trace] {
            if present.contains(&extra) {
                levels.push(extra);
            }
        }
        let pills: Vec<AnyElement> = levels
            .into_iter()
            .map(|level| {
                let on = self.filters.contains(&level);
                super::quick_filter(SharedString::from(format!("level-{}", level.label())), &level.label(), None, on, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.filters.remove(&level) {
                            this.filters.insert(level);
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();

        let delete_blocked = self.selected_file().is_some_and(|f| f.filename == "latest.log") && running;
        let fullscreen = self.fullscreen;
        let actions = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .when(live && has_logs, |el| {
                el.child(
                    Button::new("log-clear")
                        .label(fl!("button-clear"))
                        .icon("x")
                        .kind(ButtonKind::Quiet(None))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| {
                            theseus::logs::clear_live_log_buffer(&this.id);
                            this.live.clear();
                            cx.notify();
                        })),
                )
            })
            .when(!live, |el| {
                let mut b = Button::new("log-delete")
                    .label(fl!("label-delete"))
                    .icon("trash")
                    .kind(ButtonKind::QuietFilled(ButtonColor::Red))
                    .size(ButtonSize::Lg)
                    .disabled(delete_blocked)
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_delete(cx)));
                if delete_blocked {
                    b = b.tooltip(fl!("monolith-instance-logs-cannot-delete-latest-log-while-the"));
                }
                el.child(b)
            })
            .when(has_logs, |el| {
                el.child(
                    Button::new("log-copy")
                        .label(fl!("monolith-instance-logs-copy"))
                        .icon("copy")
                        .kind(ButtonKind::Quiet(None))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let text: Vec<String> = this.visible_lines(cx).iter().map(|l| l.text.to_string()).collect();
                            cx.write_to_clipboard(ClipboardItem::new_string(text.join("\n")));
                        })),
                )
            })
            .child(
                Button::new("log-expand")
                    .label(if fullscreen { fl!("console-actions-collapse") } else { fl!("console-actions-expand") })
                    .icon(if fullscreen { "contract" } else { "expand" })
                    .kind(ButtonKind::Quiet(None))
                    .size(ButtonSize::Lg)
                    .on_click(cx.listener(move |this, _, window, cx| this.set_fullscreen(!fullscreen, window, cx))),
            );

        let lines = self.visible_lines(cx);
        let count = lines.len();
        let colors = (t.red, t.orange, t.surface_5, t.base, blend(t.surface_2, t.red, 0.15), blend(t.surface_2, t.orange, 0.15));
        let list = uniform_list("log-lines", count, move |range, _, _| {
            range
                .map(|i| {
                    let line = &lines[i];
                    let (fg, bg) = match line.level {
                        Some(Level::Error) => (colors.0, Some(colors.4)),
                        Some(Level::Warn) => (colors.1, Some(colors.5)),
                        Some(Level::Debug | Level::Trace) => (colors.2, None),
                        _ => (colors.3, None),
                    };
                    div()
                        .h(px(21.))
                        .px(px(12.))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_color(fg)
                        .when_some(bg, |el, bg| el.bg(bg))
                        .child(line.text.clone())
                })
                .collect()
        })
        .track_scroll(&self.scroll)
        .size_full()
        // xterm's `monospace`; GPUI doesn't resolve fontconfig aliases, so name common monospace fonts.
        .font(gpui::Font {
            family: "Noto Sans Mono".into(),
            features: Default::default(),
            fallbacks: Some(gpui::FontFallbacks::from_fonts(vec![
                "DejaVu Sans Mono".into(),
                "Liberation Mono".into(),
                "monospace".into(),
            ])),
            weight: FontWeight::NORMAL,
            style: gpui::FontStyle::Normal,
        })
        .text_size(px(14.))
        .line_height(px(21.));

        let at_bottom = self.scroll.is_scrolled_to_end().unwrap_or(true);
        let terminal = div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h(if fullscreen { px(0.) } else { px(550.) })
            .rounded(px(20.))
            .bg(t.surface_2)
            .border_1()
            .border_color(t.surface_4)
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .mt(px(4.))
                    .mb(px(8.))
                    .overflow_hidden()
                    .child(if self.loading {
                        div().absolute().inset_0().bg(t.surface_3).into_any_element()
                    } else {
                        div().absolute().inset_0().child(list).into_any_element()
                    })
                    .when(!at_bottom && count > 0, |el| {
                        el.child(
                            div().absolute().bottom(px(16.)).right(px(16.)).child(
                                Button::icon_button("log-bottom", "chevron-down", fl!("monolith-instance-logs-scroll-to-bottom"))
                                    .size(ButtonSize::Xl)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scroll.scroll_to_bottom();
                                        cx.notify();
                                    })),
                            ),
                        )
                    }),
            )
            // Highlighted lines scrolled under the corners stay inside the curve.
            .child(crate::ui::corner_mask(gpui::Corners::all(px(20.)), Some((px(1.), t.surface_4)), t.surface_1));

        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().child(InputFrame::new(&self.search).icon("search").medium()))
                            .child(source),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().flex().flex_wrap().items_center().gap(px(8.)).children(pills))
                            .child(actions),
                    ),
            )
            .child(terminal);

        if fullscreen {
            let size = window.viewport_size();
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("log-fullscreen")
                        .track_focus(&self.focus)
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                            if event.keystroke.key == "escape" {
                                this.set_fullscreen(false, window, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .occlude()
                        .w(size.width)
                        .h(size.height)
                        .bg(t.surface_1)
                        .p(px(24.))
                        .pt(px(48.))
                        .pb(px(32.))
                        .flex()
                        .flex_col()
                        .text_color(t.base)
                        .font_family(crate::assets::FONT_FAMILY)
                        .child(body),
                ),
            )
            .with_priority(1)
            .into_any_element()
        } else {
            body.into_any_element()
        }
    }
}

fn blend(base: Hsla, over: Hsla, alpha: f32) -> Hsla {
    let (b, o): (gpui::Rgba, gpui::Rgba) = (base.into(), over.into());
    gpui::Rgba {
        r: b.r + (o.r - b.r) * alpha,
        g: b.g + (o.g - b.g) * alpha,
        b: b.b + (o.b - b.b) * alpha,
        a: 1.,
    }
    .into()
}

impl Focusable for LogsTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for LogsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        if self.loading && self.lines().is_empty() && self.selected == 0 && self.files.is_empty() {
            return div().flex().justify_center().py(px(48.)).child(spinner("logs-loading", px(32.), t.secondary)).into_any_element();
        }
        div().flex().flex_col().flex_1().gap(px(16.)).child(self.console(window, cx)).into_any_element()
    }
}

/// "Delete log file" confirmation.
struct DeleteLogModal {
    file: LogFile,
    tab: gpui::WeakEntity<LogsTab>,
}

impl Render for DeleteLogModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        ModalFrame::new(fl!("monolith-instance-logs-delete-log-file"))
            .width(px(500.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .p(px(16.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(t.red)
                    .bg(crate::theme::with_alpha(t.red, 0.1))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.red)
                            .child(icon_sized("circle-alert", px(20.), t.red))
                            .child(fl!("monolith-instance-logs-this-is-irreversible")),
                    )
                    .child(
                        div()
                            .text_color(t.contrast)
                            .child(fl!("monolith-instance-logs-deleting-this-log-file-cannot-be")),
                    ),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .p(px(8.))
                    .child(
                        Button::new("log-delete-cancel")
                            .label(fl!("button-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("log-delete-confirm")
                            .label(fl!("label-delete"))
                            .icon("trash")
                            .kind(ButtonKind::Colored(ButtonColor::Red))
                            .on_click(cx.listener(|this, _, _, cx| {
                                close_modal(cx);
                                let file = this.file.clone();
                                let _ = this.tab.update(cx, |tab, cx| {
                                    let id = tab.id.clone();
                                    let task = crate::backend::run(async move {
                                        theseus::logs::delete_logs_by_filename(&id, file.log_type, &file.filename).await
                                    });
                                    cx.spawn(async move |this, cx| {
                                        let result = task.await;
                                        this.update(cx, |this, cx| {
                                            if let Err(error) = result {
                                                super::show_error(&fl!("monolith-instance-logs-couldnt-delete-the-log-file"), &error, cx);
                                            }
                                            this.selected = 0;
                                            this.historical.clear();
                                            this.load_files(cx);
                                        })
                                    })
                                    .detach();
                                });
                            })),
                    ),
            )
    }
}
