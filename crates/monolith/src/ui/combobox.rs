//! Port of the searchable `Combobox.vue`: a trigger that turns into a search field while open,
//! a 300px-max option list that flips above the trigger when there is no room below, and an
//! optional footer (used for the snapshot toggle).

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, InteractiveElement, IntoElement, KeyBinding, MouseButton, ParentElement, Pixels,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Transformation, Window,
    actions, anchored, canvas, deferred, div, img, point, prelude::FluentBuilder as _, px,
};

use super::{InputEvent, TextInput, icon_sized, ring};
use crate::theme::{ActiveTheme as _, brightness};

actions!(combobox, [CloseList]);

pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", CloseList, Some("Combobox"))]);
}

#[derive(Clone)]
pub struct ComboOption {
    pub value: SharedString,
    pub label: SharedString,
    /// A remote image shown before the label (`h-5 w-5 rounded`).
    pub image: Option<SharedString>,
    /// Text and icon revealed at the end of the row on hover.
    pub hover_suffix: Option<(SharedString, SharedString)>,
}

impl ComboOption {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self { value: value.into(), label: label.into(), image: None, hover_suffix: None }
    }
}

pub enum ComboboxEvent {
    Selected(SharedString),
    /// The search text changed (only emitted when filtering is done by the owner).
    Query(String),
}

type Footer = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

pub struct Combobox {
    options: Vec<ComboOption>,
    selected: Option<SharedString>,
    placeholder: SharedString,
    no_options: SharedString,
    /// The field is always a search input with a leading search icon and no chevron.
    search_field: bool,
    /// The owner filters options itself from `ComboboxEvent::Query`.
    external_filter: bool,
    open: bool,
    /// The list's `floating-expand` and the chevron's rotation.
    presence: super::anim::Presence,
    search: Entity<TextInput>,
    focus: FocusHandle,
    bounds: Option<Bounds<Pixels>>,
    footer: Option<Footer>,
    scroll: gpui::ScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<ComboboxEvent> for Combobox {}

impl Focusable for Combobox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Combobox {
    pub fn new(placeholder: impl Into<SharedString>, search_placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(search_placeholder, cx));
        let subscription = cx.subscribe(&search, |this, input, event: &InputEvent, cx| match event {
            InputEvent::Changed => {
                if this.external_filter {
                    cx.emit(ComboboxEvent::Query(input.read(cx).text().to_string()));
                }
                if !this.open && !input.read(cx).text().is_empty() {
                    this.open = true;
                }
                cx.notify();
            }
            InputEvent::Submit => {
                if let Some(option) = this.visible_options(cx).first().cloned() {
                    this.choose(option.value, cx);
                }
            }
        });
        Self {
            options: Vec::new(),
            selected: None,
            placeholder: placeholder.into(),
            no_options: fl!("label-no-results-found").into(),
            search_field: false,
            external_filter: false,
            open: false,
            presence: super::anim::Presence::hidden(),
            search,
            focus: cx.focus_handle(),
            bounds: None,
            footer: None,
            scroll: gpui::ScrollHandle::new(),
            _subscription: subscription,
        }
    }

    /// Makes this the project search field (`show-search-icon`, no chevron, owner-filtered).
    pub fn search_field(mut self) -> Self {
        self.search_field = true;
        self.external_filter = true;
        self
    }

    pub fn set_options(&mut self, options: Vec<ComboOption>, cx: &mut Context<Self>) {
        self.options = options;
        cx.notify();
    }

    pub fn set_selected(&mut self, value: Option<SharedString>, cx: &mut Context<Self>) {
        self.selected = value;
        cx.notify();
    }

    pub fn set_no_options(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.no_options = text.into();
        cx.notify();
    }

    pub fn set_footer(&mut self, footer: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) {
        self.footer = Some(Rc::new(footer));
    }


    pub fn focus_search(&self, window: &mut Window, cx: &mut App) {
        let handle = self.search.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn visible_options(&self, cx: &App) -> Vec<ComboOption> {
        let query = self.search.read(cx).text().trim().to_lowercase();
        if self.external_filter || query.is_empty() {
            return self.options.clone();
        }
        self.options.iter().filter(|o| o.label.to_lowercase().contains(&query)).cloned().collect()
    }

    fn choose(&mut self, value: SharedString, cx: &mut Context<Self>) {
        self.open = false;
        if !self.search_field {
            self.selected = Some(value.clone());
            self.search.update(cx, |input, cx| input.set_text("", cx));
        }
        cx.emit(ComboboxEvent::Selected(value));
        cx.notify();
    }

    fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = open;
        if open {
            self.search.update(cx, |input, cx| input.set_text("", cx));
            self.focus_search(window, cx);
        }
        cx.notify();
    }

    fn close(&mut self, _: &CloseList, _: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    fn trigger(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let label = self
            .selected
            .as_ref()
            .and_then(|v| self.options.iter().find(|o| &o.value == v))
            .map(|o| o.label.clone());
        // `transition-transform duration-150`.
        let chevron_time = std::time::Duration::from_millis(150);
        self.presence.tick(chevron_time, std::time::Duration::ZERO, window);
        let turn = self.presence.eased(chevron_time, std::time::Duration::ZERO, super::anim::tw_ease);
        let chevron = icon_sized("chevron-left", px(20.), t.base).with_transformation(Transformation::rotate(
            gpui::radians(super::anim::lerp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2, turn)),
        ));
        let entity = cx.entity();
        let frame = div()
            .id("combobox-trigger")
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .w_full()
            .h(px(36.))
            .px(px(12.))
            .rounded(px(12.))
            .bg(t.surface_4)
            .child(
                canvas(
                    move |bounds, _, cx| entity.update(cx, |this, _| this.bounds = Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );

        if self.search_field || self.open {
            if let Some(label) = label.clone().filter(|_| !self.search_field) {
                self.search.update(cx, |input, _| input.set_placeholder(label));
            }
            let focused = self.search.read(cx).focus_handle(cx).is_focused(window);
            let input = self.search.clone();
            frame
                .border_1()
                .border_color(t.surface_5)
                .text_size(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if focused { t.contrast } else { t.base })
                .cursor(gpui::CursorStyle::IBeam)
                .when(self.search_field, |el| {
                    el.shadow(if focused {
                        vec![gpui::BoxShadow::new(px(0.), px(0.), t.brand_shadow).spread_radius(px(4.))]
                    } else {
                        vec![gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.12)).blur_radius(px(1.))]
                    })
                    .child(
                        icon_sized("search", px(20.), if focused { t.contrast } else { t.secondary })
                            .opacity(if focused { 1. } else { 0.6 }),
                    )
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    let handle = input.read(cx).focus_handle(cx);
                    window.focus(&handle, cx);
                    if !this.open && (!this.search_field || !this.options.is_empty()) {
                        this.open = true;
                        cx.notify();
                    }
                }))
                .child(div().flex_1().min_w_0().child(self.search.clone()))
                .when(!self.search_field, |el| el.child(chevron))
                .into_any_element()
        } else {
            frame
                .text_color(t.contrast)
                .shadow(vec![
                    ring(t.surface_5, true),
                    gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.12)).blur_radius(px(1.)),
                ])
                .cursor_pointer()
                .hover(|s| s.bg(t.hover(t.surface_4)))
                .on_click(cx.listener(|this, _, window, cx| this.set_open(true, window, cx)))
                .child(match label {
                    Some(label) => div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.base)
                        .child(label)
                        .into_any_element(),
                    None => div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.secondary)
                        .opacity(0.7)
                        .child(self.placeholder.clone())
                        .into_any_element(),
                })
                .child(chevron)
                .into_any_element()
        }
    }

    fn list(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bounds = self.bounds?;
        let live = self.open;
        if !live && self.presence.settled(super::anim::EXPAND, std::time::Duration::ZERO) {
            return None;
        }
        let expand = super::anim::floating_expand_progress(&self.presence, window);
        let t = cx.theme().clone();
        let options = self.visible_options(cx);
        let selected = self.selected.clone();
        let footer = self.footer.as_ref().map(|f| f(window, cx));
        // Rows take the list's inner radius (14 - 1px border); a footer squares the bottom.
        let count = options.len();
        let bottom_radius = if footer.is_some() { px(0.) } else { px(13.) };
        let scroll = self.scroll.clone();
        let rows: Vec<AnyElement> = options
            .into_iter()
            .enumerate()
            .map(|(i, option)| {
                let chosen = selected.as_ref() == Some(&option.value);
                let group: SharedString = format!("combo-option-{i}").into();
                let value = option.value.clone();
                div()
                    .id(("combo-option", i))
                    .group(group.clone())
                    .relative()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(16.))
                    .py(px(12.))
                    .text_size(px(16.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .text_color(if chosen { t.green } else { t.base })
                    .child({
                        let row_bg = super::list_row_bg(&scroll, i, count, px(13.), bottom_radius);
                        if chosen {
                            row_bg.bg(t.green_highlight)
                        } else {
                            row_bg.group_hover(group.clone(), |s| s.bg(brightness(t.surface_4, 1.15)))
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(value.clone(), cx)))
                    .when_some(option.image.clone(), |el, src| {
                        el.child(img(src).size(px(20.)).rounded(px(4.)).flex_none())
                    })
                    .child(div().flex_1().min_w_0().truncate().child(option.label.clone()))
                    .when_some(option.hover_suffix.clone(), |el, (text, icon)| {
                        el.child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(14.))
                                .text_color(t.secondary)
                                .opacity(0.)
                                .group_hover(group.clone(), |s| s.opacity(1.))
                                .child(text)
                                .child(icon_sized(&icon, px(20.), t.secondary)),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        let empty = rows.is_empty();
        let entity = cx.entity();
        let trigger_bounds = bounds;
        Some(
            deferred(
                anchored()
                    .attach(bounds, gpui::Anchor::BottomLeft)
                    .offset(point(px(0.), px(8.)))
                    .child(super::anim::expand(
                        div()
                            .id("combobox-list")
                            .when(live, |el| {
                                el.occlude()
                                    .on_mouse_down_out(move |event, _, cx| {
                                        if !trigger_bounds.contains(&event.position) {
                                            entity.update(cx, |this, cx| {
                                                this.open = false;
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            })
                            .w(bounds.size.width)
                            .flex()
                            .flex_col()
                            .rounded(px(14.))
                            .border_1()
                            .border_color(t.surface_5)
                            .bg(t.surface_4)
                            .overflow_hidden()
                            .shadow(vec![
                                gpui::BoxShadow::new(px(0.), px(25.), gpui::hsla(0., 0., 0., 0.25))
                                    .blur_radius(px(50.))
                                    .spread_radius(px(-12.)),
                            ])
                            .child(
                                crate::ui::with_scrollbar(div()
                                    .id("combobox-options")
                                    .max_h(px(300.))
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .when(empty, |el| {
                                        el.child(
                                            div()
                                                .px(px(16.))
                                                .py(px(12.))
                                                .text_color(t.secondary)
                                                .child(self.no_options.clone()),
                                        )
                                    })
                                    .children(rows), "combobox-options-scrollbar", Some(&self.scroll), crate::ui::ScrollbarStyle::List, window, cx),
                            )
                            .children(footer),
                        expand,
                        super::anim::Origin::Relative(0.5, 0.),
                        false,
                    )),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

impl Render for Combobox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.presence.set(self.open, super::anim::EXPAND, std::time::Duration::ZERO);
        let trigger = self.trigger(window, cx);
        let list = self.list(window, cx);
        div()
            .key_context("Combobox")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::close))
            .w_full()
            .child(trigger)
            .children(list)
    }
}

/// The `ComboboxSnapshotToggle` footer: "Show all versions" / "Hide snapshots".
pub fn snapshot_toggle(show_all: bool, on_toggle: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
    let t = cx.theme().clone();
    div()
        .id("snapshot-toggle")
        .group("snapshot-toggle")
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .w_full()
        .py(px(12.))
        .border_t_1()
        .border_color(t.surface_5)
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.secondary)
        .cursor_pointer()
        .hover(|s| s.text_color(t.contrast))
        .on_click(move |_, window, cx| on_toggle(window, cx))
        .child(
            icon_sized(if show_all { "eye-off" } else { "eye" }, px(16.), t.secondary)
                .group_hover("snapshot-toggle", |s| s.text_color(t.contrast)),
        )
        .child(if show_all { fl!("button-hide-snapshots") } else { fl!("button-show-all-versions") })
        .into_any_element()
}
