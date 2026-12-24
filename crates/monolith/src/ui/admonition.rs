//! Port of `Admonition.vue`: a tinted, bordered banner with a severity icon.

use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement,
    IntoElement, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px, relative,
};

use super::icon_sized;
use crate::theme::{ActiveTheme as _, with_alpha};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AdmonitionKind {
    Info,
    Warning,
    Critical,
    Success,
}

type DismissHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Admonition {
    kind: AdmonitionKind,
    header: Option<SharedString>,
    body: Vec<AnyElement>,
    actions: Option<AnyElement>,
    inline_actions: bool,
    dismiss: Option<(ElementId, DismissHandler)>,
    progress: Option<f32>,
    waiting: bool,
}

impl Admonition {
    pub fn new(kind: AdmonitionKind) -> Self {
        Self {
            kind,
            header: None,
            body: Vec::new(),
            actions: None,
            inline_actions: false,
            dismiss: None,
            progress: None,
            waiting: false,
        }
    }

    pub fn header(mut self, header: impl Into<SharedString>) -> Self {
        self.header = Some(header.into());
        self
    }

    /// The `#actions` slot: shown under the body, or beside it with [`Self::inline_actions`].
    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }

    /// `inline-actions`: actions sit to the right of the text and wrap below it when narrow.
    pub fn inline_actions(mut self) -> Self {
        self.inline_actions = true;
        self
    }

    /// `dismissible`: a quiet X button in the top-right corner.
    pub fn dismissible(
        mut self,
        id: impl Into<ElementId>,
        on_dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.dismiss = Some((id.into(), Box::new(on_dismiss)));
        self
    }

    /// `progress` (0..1): a 4px bar along the bottom edge.
    pub fn progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }

    /// `waiting`: the progress bar becomes a sliding indeterminate segment.
    pub fn waiting(mut self, waiting: bool) -> Self {
        self.waiting = waiting;
        self
    }
}

impl ParentElement for Admonition {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Admonition {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let (color, bg, highlight, icon) = match self.kind {
            AdmonitionKind::Info => (t.blue, t.blue_bg, t.blue_highlight, "info"),
            AdmonitionKind::Warning => (t.orange, t.orange_bg, t.orange_highlight, "triangle-alert"),
            AdmonitionKind::Critical => (t.red, t.red_bg, t.red_highlight, "circle-alert"),
            AdmonitionKind::Success => (t.green, t.green_bg, t.green_highlight, "check-circle"),
        };
        let has_body = !self.body.is_empty();
        let inline = self.inline_actions && self.actions.is_some();
        let text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .when(inline, |el| el.min_w(px(256.)))
            .when_some(self.header, |el, header| {
                el.child(
                    div()
                        .text_size(px(18.))
                        .line_height(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(header),
                )
            })
            .when(has_body, |el| {
                el.child(div().line_height(relative(1.25)).text_color(with_alpha(t.contrast, 0.85)).children(self.body))
            });
        let content = match (self.actions, inline) {
            (Some(actions), true) => div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap_x(px(16.))
                .gap_y(px(12.))
                .flex_1()
                .min_w_0()
                .child(text)
                .child(div().ml_auto().flex_none().flex().items_center().justify_end().self_center().child(actions)),
            (actions, _) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(8.))
                .child(text)
                .when_some(actions, |el, actions| el.child(div().mt(px(8.)).child(actions))),
        };
        let progress = self.progress.map(|p| p.clamp(0., 1.));
        let waiting = self.waiting;
        div()
            .relative()
            .flex()
            .items_start()
            .gap(px(8.))
            .p(px(16.))
            .when(progress.is_some(), |el| el.pb(px(20.)).overflow_hidden())
            .w_full()
            .rounded(px(16.))
            .border_1()
            .border_color(color)
            .bg(bg)
            .text_color(t.contrast)
            .child(icon_sized(icon, px(24.), color))
            .child(content)
            .when_some(self.dismiss, |el, (id, on_dismiss)| {
                el.child(
                    div()
                        .id(id)
                        .flex_none()
                        .size(px(36.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(highlight))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |event, window, cx| {
                            cx.stop_propagation();
                            on_dismiss(event, window, cx)
                        })
                        .child(icon_sized("x", px(20.), color)),
                )
            })
            .when_some(progress, |el, progress| {
                // GPUI clips children to rectangles only, so the track and fill are 16px shapes with the
                // card's inner radius at the bottom, of which a 4px clip shows the bottom edge.
                let fill = div().absolute().bottom_0().h(px(16.)).rounded_br(px(2.)).bg(color);
                let fill = if waiting {
                    fill.w(relative(0.2))
                        .with_animation(
                            "admonition-progress-waiting",
                            Animation::new(Duration::from_secs(1)).repeat(),
                            |el, delta| el.left(relative(-0.2 + 1.2 * delta)),
                        )
                        .into_any_element()
                } else {
                    fill.left_0().w(relative(progress)).rounded_bl(px(15.)).into_any_element()
                };
                el.child(
                    div().absolute().left_0().right_0().bottom_0().h(px(4.)).overflow_hidden().child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(16.))
                            .rounded_b(px(15.))
                            .bg(with_alpha(color, 0.2))
                            .child(fill),
                    ),
                )
            })
    }
}

/// Port of `CollapsibleAdmonition.vue` with a custom body (no `items`, not dismissible): a tinted
/// header row that toggles the body open and closed. The body brings its own
/// background, rounded to the card's inner radius (15px) at the bottom.
#[derive(IntoElement)]
pub struct CollapsibleAdmonition {
    id: ElementId,
    kind: AdmonitionKind,
    header: SharedString,
    body: Vec<AnyElement>,
    expanded: bool,
    on_toggle: Option<DismissHandler>,
}

impl CollapsibleAdmonition {
    /// `expanded` is the `v-model`, owned by the caller so it outlives this element.
    pub fn new(id: impl Into<ElementId>, kind: AdmonitionKind, header: impl Into<SharedString>, expanded: bool) -> Self {
        Self { id: id.into(), kind, header: header.into(), body: Vec::new(), expanded, on_toggle: None }
    }

    /// Called when the header or the chevron is clicked.
    pub fn on_toggle(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Box::new(f));
        self
    }
}

impl ParentElement for CollapsibleAdmonition {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for CollapsibleAdmonition {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let (color, bg, highlight) = match self.kind {
            AdmonitionKind::Info => (t.blue, t.blue_bg, t.blue_highlight),
            AdmonitionKind::Warning => (t.orange, t.orange_bg, t.orange_highlight),
            AdmonitionKind::Critical => (t.red, t.red_bg, t.red_highlight),
            AdmonitionKind::Success => (t.green, t.green_bg, t.green_highlight),
        };
        let open = self.expanded;
        let has_body = !self.body.is_empty();
        let on_toggle = std::rc::Rc::new(self.on_toggle);
        let toggle = move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
            if let Some(f) = on_toggle.as_ref() {
                f(event, window, cx);
            }
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(16.))
            .border_1()
            .border_color(with_alpha(color, 0.6))
            .text_color(t.contrast)
            .child(
                div()
                    .id((self.id.clone(), "header"))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(24.))
                    .p(px(16.))
                    .when(open && has_body, |el| el.pb(px(8.)))
                    .rounded_t(px(15.))
                    .when(!open || !has_body, |el| el.rounded_b(px(15.)))
                    .bg(bg)
                    .cursor_pointer()
                    .on_click(toggle.clone())
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(icon_sized("triangle-alert", px(20.), color))
                            .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(self.header)),
                    )
                    .child(
                        div().my(px(-8.)).flex().items_center().gap(px(8.)).child(
                            div()
                                .id((self.id.clone(), "toggle"))
                                .size(px(36.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(move |s| s.bg(highlight))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(move |event, window, cx| {
                                    cx.stop_propagation();
                                    toggle(event, window, cx)
                                })
                                .child(icon_sized(if open { "chevron-up" } else { "chevron-down" }, px(16.), color)),
                        ),
                    ),
            )
            .when(open, |el| el.children(self.body))
    }
}
