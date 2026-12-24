//! Port of `StackedAdmonitions.vue`: several admonitions shown as one card with the others peeking
//! out underneath. With two or more, an "N alerts" bar toggles the stack open into a list.
//! Clicking the collapsed stack opens it; clicking an open card (outside its buttons) closes it.
//! The original's spring animations are not reproduced: the stack switches between its two states.

use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder as _, px,
};

use super::{AdmonitionKind, Button, ButtonKind};
use crate::theme::ActiveTheme as _;

/// `peek`, `hoverPeek`, `expandedGap`, `scaleStep`, `hoverScaleStep`, `maxVisibleBehind`.
const PEEK: f32 = 8.;
const HOVER_PEEK: f32 = 16.;
const EXPANDED_GAP: f32 = 12.;
const SCALE_STEP: f32 = 0.04;
const HOVER_SCALE_STEP: f32 = 0.025;
const MAX_VISIBLE_BEHIND: usize = 2;

#[derive(Default, Clone, Copy)]
struct StackState {
    expanded: bool,
    hovered: bool,
    /// The front card's last laid-out bounds, which size the cards peeking out behind it.
    front: Option<Bounds<Pixels>>,
}

#[derive(IntoElement)]
pub struct StackedAdmonitions {
    id: ElementId,
    items: Vec<(AdmonitionKind, AnyElement)>,
}

impl StackedAdmonitions {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), items: Vec::new() }
    }

    /// Adds a card; `kind` colors its placeholder while it is stacked behind the front card.
    pub fn item(mut self, kind: AdmonitionKind, card: impl IntoElement) -> Self {
        self.items.push((kind, card.into_any_element()));
        self
    }
}

impl RenderOnce for StackedAdmonitions {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let count = self.items.len();
        if count == 0 {
            return div().into_any_element();
        }
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| StackState::default());
        if count <= 1 && state.read(cx).expanded {
            state.update(cx, |s, _| s.expanded = false);
        }
        let StackState { expanded, hovered, front } = *state.read(cx);
        let expanded = expanded && count > 1;

        let card = |card: AnyElement| {
            div().w_full().rounded(px(16.)).bg(t.surface_1).shadow(crate::pages::home::card_shadow()).child(card)
        };

        let action_bar = (count >= 2).then(|| {
            let toggle = state.clone();
            div()
                .flex()
                .items_center()
                .justify_between()
                .pb(px(8.))
                .child(
                    Button::new((self.id.clone(), "toggle"))
                        .kind(ButtonKind::Quiet(None))
                        .icon(if expanded { "chevron-down" } else { "chevron-right" })
                        .icon_size(px(16.))
                        .label(if count == 1 { "1 alert".to_string() } else { format!("{count} alerts") })
                        .on_click(move |_, _, cx| toggle.update(cx, |s, cx| {
                            s.expanded = !s.expanded;
                            cx.notify();
                        })),
                )
                // `dismissAllEnabled` defaults to true, but the instance page never handles `@dismiss-all`.
                .child(
                    Button::new((self.id.clone(), "dismiss-all"))
                        .kind(ButtonKind::Quiet(None))
                        .icon("x")
                        .icon_size(px(16.))
                        .label("Dismiss all"),
                )
        });

        let stack = if expanded {
            let mut list = div().flex().flex_col().gap(px(EXPANDED_GAP));
            for (index, (_, item)) in self.items.into_iter().enumerate() {
                let collapse = state.clone();
                list = list.child(
                    card(item).id(ElementId::NamedInteger(format!("{:?}-card", self.id).into(), index as u64)).on_click(move |_, _, cx| {
                        collapse.update(cx, |s, cx| {
                            s.expanded = false;
                            cx.notify();
                        })
                    }),
                );
            }
            list.into_any_element()
        } else {
            let peek = if hovered { HOVER_PEEK } else { PEEK };
            let step = if hovered { HOVER_SCALE_STEP } else { SCALE_STEP };
            let behind = (count - 1).min(MAX_VISIBLE_BEHIND);
            let pad = if hovered && behind > 0 { 6. } else { 0. };
            let mut items = self.items.into_iter();
            let (_, front_item) = items.next().expect("at least one item");
            let kinds: Vec<AdmonitionKind> = items.map(|(kind, _)| kind).collect();
            let (width, height) = front.map(|b| (b.size.width, b.size.height)).unwrap_or_default();
            let hover = state.clone();
            let open = state.clone();
            let measure = state.clone();
            let mut stack = div()
                .id((self.id.clone(), "stack"))
                .relative()
                .pb(px(peek * behind as f32 + pad))
                .on_hover(move |hovered, _, cx| {
                    hover.update(cx, |s, cx| {
                        if s.hovered != *hovered {
                            s.hovered = *hovered;
                            cx.notify();
                        }
                    })
                })
                .when(count > 1, |el| {
                    el.cursor_pointer().on_click(move |_, _, cx| {
                        open.update(cx, |s, cx| {
                            s.expanded = true;
                            cx.notify();
                        })
                    })
                });
            for (i, kind) in kinds.iter().enumerate().take(behind).rev() {
                let index = i + 1;
                let scale = (1. - index as f32 * step).max(0.8);
                let (border, bg) = match kind {
                    AdmonitionKind::Info => (t.blue, t.blue_bg),
                    AdmonitionKind::Warning => (t.orange, t.orange_bg),
                    AdmonitionKind::Critical => (t.red, t.red_bg),
                    AdmonitionKind::Success => (t.green, t.green_bg),
                };
                stack = stack.child(
                    div()
                        .absolute()
                        .top(px(index as f32 * peek))
                        .left(width * (1. - scale) / 2.)
                        .w(width * scale)
                        .h(height * scale)
                        .rounded(px(16.))
                        .bg(t.surface_1)
                        .child(div().size_full().rounded(px(16.)).border_1().border_color(border).bg(bg)),
                );
            }
            stack
                .child(
                    card(front_item).relative().child(
                        canvas(
                            move |bounds, _, cx| {
                                measure.update(cx, |s, cx| {
                                    if s.front != Some(bounds) {
                                        s.front = Some(bounds);
                                        cx.notify();
                                    }
                                })
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    ),
                )
                .into_any_element()
        };

        div().w_full().flex().flex_col().children(action_bar).child(stack).into_any_element()
    }
}
