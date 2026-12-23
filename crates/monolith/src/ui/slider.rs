//! Port of `Slider.vue`: min label, rail with a pill thumb and optional snap points, max label,
//! and a numeric field that mirrors the value.

use gpui::{
    App, AppContext as _, Bounds, Context, CursorStyle, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Render, SharedString, Styled, Subscription, Window, canvas, div, prelude::FluentBuilder as _, px,
    relative,
};

use super::{InputEvent, InputFrame, TextInput};
use crate::theme::ActiveTheme as _;

pub enum SliderEvent {
    Changed(i64),
}

pub struct Slider {
    min: i64,
    max: i64,
    step: i64,
    snap_points: Vec<i64>,
    snap_range: i64,
    min_label: Option<SharedString>,
    max_label: Option<SharedString>,
    unit: Option<SharedString>,
    value: i64,
    previous_raw: Option<i64>,
    dragging: bool,
    hovered: bool,
    input: Entity<TextInput>,
    _subscription: Subscription,
}

impl EventEmitter<SliderEvent> for Slider {}

impl Slider {
    pub fn new(min: i64, max: i64, step: i64, value: i64, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("", cx).with_filter(|c| c.is_ascii_digit()));
        let subscription = cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            let parsed = input.read(cx).text().parse::<i64>().ok();
            match event {
                InputEvent::Changed => {
                    if let Some(value) = parsed.filter(|v| *v >= this.min && *v <= this.max) {
                        let value = this.normalize(value);
                        if value != this.value {
                            this.value = value;
                            cx.emit(SliderEvent::Changed(value));
                            cx.notify();
                        }
                    }
                }
                InputEvent::Submit => {
                    let value = this.normalize(parsed.unwrap_or(this.value));
                    this.set_value_and_emit(value, cx);
                }
            }
        });
        let mut slider = Self {
            min,
            max: max.max(min),
            step: step.max(1),
            snap_points: Vec::new(),
            snap_range: 100,
            min_label: None,
            max_label: None,
            unit: None,
            value: min,
            previous_raw: None,
            dragging: false,
            hovered: false,
            input,
            _subscription: subscription,
        };
        slider.value = slider.normalize(value);
        slider.sync_input(cx);
        slider
    }

    pub fn snap_points(mut self, points: Vec<i64>, range: i64) -> Self {
        self.snap_points = points;
        self.snap_range = range;
        self
    }

    pub fn labels(mut self, min: impl Into<SharedString>, max: impl Into<SharedString>) -> Self {
        self.min_label = Some(min.into());
        self.max_label = Some(max.into());
        self
    }

    pub fn unit(mut self, unit: impl Into<SharedString>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    pub fn value(&self) -> i64 {
        self.value
    }

    /// Updates the value from outside without emitting `Changed`.
    pub fn set_value(&mut self, value: i64, cx: &mut Context<Self>) {
        self.value = self.normalize(value);
        self.sync_input(cx);
        cx.notify();
    }

    pub fn set_range(&mut self, min: i64, max: i64, cx: &mut Context<Self>) {
        self.min = min;
        self.max = max.max(min);
        self.value = self.normalize(self.value);
        self.sync_input(cx);
        cx.notify();
    }

    fn normalize(&self, value: i64) -> i64 {
        let stepped = self.min + ((value - self.min) as f64 / self.step as f64).round() as i64 * self.step;
        stepped.clamp(self.min, self.max)
    }

    fn sync_input(&mut self, cx: &mut Context<Self>) {
        let text = self.value.to_string();
        self.input.update(cx, |input, cx| {
            if input.text() != text {
                input.set_text(text, cx);
            }
        });
    }

    fn set_value_and_emit(&mut self, value: i64, cx: &mut Context<Self>) {
        let changed = value != self.value;
        self.value = value;
        self.sync_input(cx);
        if changed {
            cx.emit(SliderEvent::Changed(value));
        }
        cx.notify();
    }

    fn percentage(&self, value: i64) -> f32 {
        let range = self.max - self.min;
        if range <= 0 {
            return 0.;
        }
        (((value - self.min) as f32 / range as f32).clamp(0., 1.)) * 100.
    }

    /// Mirrors `onInputWithSnap`: only pulls toward a snap point while approaching it.
    fn set_from_position(&mut self, x: Pixels, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        // The native range input extends 10px past each end of the rail.
        let left = bounds.left() - px(10.);
        let width = bounds.size.width + px(20.);
        let fraction = ((x - left) / width).clamp(0., 1.) as f64;
        let raw = self.min + (fraction * (self.max - self.min) as f64).round() as i64;
        let raw = self.normalize(raw);
        let previous = self.previous_raw.unwrap_or(self.value);
        let mut snapped = raw;
        let mut closest = self.snap_range;
        for &point in &self.snap_points {
            let distance = (point - raw).abs();
            if distance < closest && distance < (point - previous).abs() {
                closest = distance;
                snapped = point;
            }
        }
        self.previous_raw = Some(raw);
        let value = snapped.clamp(self.min, self.max);
        self.set_value_and_emit(value, cx);
    }
}

impl Render for Slider {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let percent = self.percentage(self.value);
        let fill = if self.hovered || self.dragging { t.hover(t.brand) } else { t.brand };
        let entity = cx.entity();
        let format = |v: i64, unit: &Option<SharedString>| match unit {
            Some(unit) => format!("{v} {unit}"),
            None => v.to_string(),
        };
        let min_label = self.min_label.clone().unwrap_or_else(|| self.min.to_string().into());
        let max_label = self.max_label.clone().unwrap_or_else(|| format(self.max, &self.unit).into());
        let chars = self.min.to_string().len().max(self.max.to_string().len()).max(2) as f32;
        let snaps: Vec<f32> = self
            .snap_points
            .iter()
            .filter(|p| **p > self.min && **p < self.max)
            .map(|p| self.percentage(*p))
            .collect();
        let label = |text: SharedString| {
            div().flex_none().whitespace_nowrap().py(px(8.)).text_size(px(16.)).line_height(px(20.)).text_color(t.secondary).child(text)
        };
        let cursor = if self.value == self.min {
            CursorStyle::ResizeRight
        } else if self.value == self.max {
            CursorStyle::ResizeLeft
        } else {
            CursorStyle::ResizeLeftRight
        };

        let track = div()
            .relative()
            .flex_1()
            .min_w_0()
            .mx(px(8.))
            .h(px(40.))
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        let hit = Bounds::from_corners(
                            gpui::point(bounds.left() - px(10.), bounds.top()),
                            gpui::point(bounds.right() + px(10.), bounds.bottom()),
                        );
                        let down = entity.clone();
                        window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                            if phase.bubble() && e.button == MouseButton::Left && hit.contains(&e.position) {
                                down.update(cx, |this, cx| {
                                    this.dragging = true;
                                    this.previous_raw = None;
                                    this.set_from_position(e.position.x, bounds, cx);
                                });
                            }
                        });
                        let moved = entity.clone();
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                            if !phase.bubble() {
                                return;
                            }
                            moved.update(cx, |this, cx| {
                                let hovered = hit.contains(&e.position);
                                if hovered != this.hovered {
                                    this.hovered = hovered;
                                    cx.notify();
                                }
                                if this.dragging {
                                    this.set_from_position(e.position.x, bounds, cx);
                                }
                            });
                        });
                        let up = entity.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase.bubble() {
                                up.update(cx, |this, cx| {
                                    if this.dragging {
                                        this.dragging = false;
                                        cx.notify();
                                    }
                                });
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .children(snaps.iter().map(|p| {
                let filled = *p <= percent;
                div()
                    .absolute()
                    .top(px(11.))
                    .left(relative(*p / 100.))
                    .ml(px(-3.))
                    .h(px(18.))
                    .w(px(6.))
                    .rounded_full()
                    .bg(if filled { fill } else { t.surface_5 })
            }))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(17.))
                    .h(px(6.))
                    .rounded_full()
                    .bg(t.surface_5)
                    .child(
                        div()
                            .relative()
                            .h_full()
                            .w(relative(percent / 100.))
                            .rounded_full()
                            .bg(fill)
                            .child(
                                div()
                                    .absolute()
                                    .top(px(-13.))
                                    .right(px(-5.))
                                    .h(px(32.))
                                    .w(px(10.))
                                    .rounded_full()
                                    .bg(fill),
                            ),
                    ),
            )
            .child(div().id("slider-hit").absolute().top_0().bottom_0().left(px(-10.)).right(px(-10.)).cursor(cursor));

        div()
            .flex()
            .w_full()
            .items_center()
            .gap(px(16.))
            .child(label(min_label))
            .child(track)
            .child(label(max_label))
            .child(
                div()
                    .flex_none()
                    .w(px(chars * 9.) + px(34.))
                    .child(InputFrame::new(&self.input).medium().clearable(false)),
            )
    }
}
