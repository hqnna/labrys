//! Port of `StackedAdmonitions.vue`: several admonitions shown as one card with the others peeking
//! out underneath. With two or more, an "N alerts" bar toggles the stack open into a list.
//! Clicking the collapsed stack opens it; clicking an open card (outside its buttons) closes it.
//!
//! The cards move on the original's motion-v springs (stiffness 260, damping 32): every card is
//! absolutely placed, and its offset, width, height and fades follow one spring for expanding
//! and one for the hover spread. Motion's `scale` is emulated by narrowing a card around its top
//! center (GPUI can't scale elements); a scaled card's content is hidden then anyway.

use std::collections::HashMap;

use gpui::{
    AnimationExt as _, AnimationPhase, AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SpringAnimation, SpringConfig, StatefulInteractiveElement, Styled, Transformation, Window,
    canvas, div, prelude::FluentBuilder as _, px,
};

use super::anim::lerp;
use super::{AdmonitionKind, Button, ButtonKind, icon_sized};
use crate::theme::ActiveTheme as _;

/// `peek`, `hoverPeek`, `expandedGap`, `scaleStep`, `hoverScaleStep`, `maxVisibleBehind`.
const PEEK: f32 = 8.;
const HOVER_PEEK: f32 = 16.;
const EXPANDED_GAP: f32 = 12.;
const SCALE_STEP: f32 = 0.04;
const HOVER_SCALE_STEP: f32 = 0.025;
const MAX_VISIBLE_BEHIND: usize = 2;
/// `{ type: 'spring', stiffness: 260, damping: 32 }` (motion's default mass is 1).
const SPRING: SpringConfig = SpringConfig::new(260., 32., 1.);
/// The header chevron's `{ type: 'spring', stiffness: 350, damping: 30 }`.
const CHEVRON_SPRING: SpringConfig = SpringConfig::new(350., 30., 1.);

#[derive(Default, Clone)]
struct StackState {
    expanded: bool,
    hovered: bool,
    /// Each card's natural content height, and the stack's width.
    heights: HashMap<usize, Pixels>,
    width: Option<Pixels>,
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
        let StackState { expanded, hovered, heights, width } = state.read(cx).clone();
        let expanded = expanded && count > 1;
        // Until every card has been measured the springs would run from made-up sizes, so they
        // jump instead (`initialMeasurementSettled`).
        let measured = (0..count).all(|i| heights.contains_key(&i)) && width.is_some();
        let playback = if measured { gpui::SpringPlayback::Running } else { gpui::SpringPlayback::Completed };

        let action_bar = (count >= 2).then(|| {
            let toggle = state.clone();
            let chevron = icon_sized("chevron-down", px(16.), t.base).with_spring(
                (self.id.clone(), "chevron"),
                SpringAnimation::new(CHEVRON_SPRING).to(expanded),
                |svg, phase: AnimationPhase| {
                    svg.with_transformation(Transformation::rotate(gpui::radians(
                        lerp(-std::f32::consts::FRAC_PI_2, 0., phase.0),
                    )))
                },
            );
            div()
                .flex()
                .items_center()
                .justify_between()
                .pb(px(8.))
                .child(
                    Button::new((self.id.clone(), "toggle"))
                        .kind(ButtonKind::Quiet(None))
                        .custom(chevron)
                        .label(fl!("ui-stacked-admonitions-alert-count", count = count))
                        .on_click(move |_, _, cx| {
                            toggle.update(cx, |s, cx| {
                                s.expanded = !s.expanded;
                                cx.notify();
                            })
                        }),
                )
                // `dismissAllEnabled` defaults to true, but the instance page never handles `@dismiss-all`.
                .child(
                    Button::new((self.id.clone(), "dismiss-all"))
                        .kind(ButtonKind::Quiet(None))
                        .icon("x")
                        .icon_size(px(16.))
                        .label(fl!("ui-stacked-admonitions-dismiss-all")),
                )
        });

        let id = self.id.clone();
        let items = self.items;
        let stack_state = state.clone();
        let hover = state.clone();
        let open = state.clone();
        let stack = div()
            .id((id.clone(), "stack"))
            .relative()
            .on_hover(move |hovered, _, cx| {
                hover.update(cx, |s, cx| {
                    if s.hovered != *hovered {
                        s.hovered = *hovered;
                        cx.notify();
                    }
                })
            })
            .when(count > 1 && !expanded, |el| {
                el.cursor_pointer().on_click(move |_, _, cx| {
                    open.update(cx, |s, cx| {
                        s.expanded = true;
                        cx.notify();
                    })
                })
            })
            .with_spring(
                (id.clone(), "expand"),
                SpringAnimation::new(SPRING).to(expanded).playback(playback),
                move |el, expand: AnimationPhase| {
                    el.child(div().with_spring(
                        (id.clone(), "hover"),
                        SpringAnimation::new(SPRING).to(hovered).playback(playback),
                        move |el, hover: AnimationPhase| {
                            layout(el, &id, items, &stack_state, &heights, width, expand.0, hover.0, expanded, &t)
                        },
                    ))
                },
            );

        div().w_full().flex().flex_col().children(action_bar).child(stack).into_any_element()
    }
}

/// Places every card for the expand phase `e` and hover phase `h` (0 to 1, springs may
/// overshoot a little).
#[allow(clippy::too_many_arguments)]
fn layout(
    el: gpui::Div,
    id: &ElementId,
    items: Vec<(AdmonitionKind, AnyElement)>,
    state: &gpui::Entity<StackState>,
    heights: &HashMap<usize, Pixels>,
    width: Option<Pixels>,
    e: f32,
    h: f32,
    expanded: bool,
    t: &crate::theme::Theme,
) -> gpui::Div {
    let count = items.len();
    let height = |i: usize| heights.get(&i).copied().unwrap_or_default();
    let front = height(0);
    let peek = lerp(PEEK, HOVER_PEEK, h);
    let step = lerp(SCALE_STEP, HOVER_SCALE_STEP, h);
    let behind = (count - 1).min(MAX_VISIBLE_BEHIND);
    let pad = if behind > 0 { 6. * h } else { 0. };
    let collapsed_height = front + px(peek * behind as f32 + pad);
    let expanded_height = (0..count).map(height).fold(px(0.), |a, b| a + b) + px(EXPANDED_GAP * (count - 1) as f32);
    let stack_height = collapsed_height + (expanded_height - collapsed_height) * e;
    // The list may spill its shadows once it has settled open.
    let settled_open = expanded && (e - 1.).abs() < 0.001;

    let mut cards: Vec<AnyElement> = Vec::new();
    let mut expanded_y = px(0.);
    for (index, (kind, item)) in items.into_iter().enumerate() {
        let collapsed_y = px(index as f32 * peek);
        let y = collapsed_y + (expanded_y - collapsed_y) * e;
        expanded_y += height(index) + px(EXPANDED_GAP);
        let scale = lerp((1. - index as f32 * step).max(0.8), 1., e);
        let opacity = if index > MAX_VISIBLE_BEHIND { e.clamp(0., 1.) } else { 1. };
        let measure = state.clone();
        let content = div()
            .relative()
            .flex_none()
            .w(width.unwrap_or(px(0.)))
            .when(width.is_none(), |el| el.w_full())
            .child(item)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        measure.update(cx, |s, cx| {
                            let mut changed = s.heights.get(&index) != Some(&bounds.size.height);
                            s.heights.insert(index, bounds.size.height);
                            if index == 0 && s.width != Some(bounds.size.width) {
                                s.width = Some(bounds.size.width);
                                changed = true;
                            }
                            if changed {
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
            );
        let mut card = div()
            .id(ElementId::NamedInteger(format!("{id:?}-card").into(), index as u64))
            .absolute()
            .top(y)
            .rounded(px(16.))
            .bg(t.surface_1)
            .opacity(opacity)
            .shadow(crate::pages::home::card_shadow());
        card = match width {
            Some(w) => card.left(w * (1. - scale) / 2.).w(w * scale),
            None => card.left_0().right_0(),
        };
        if index == 0 {
            card = card.child(content);
        } else {
            // A behind card morphs between the front card's height with a tinted placeholder
            // and its own height with its content.
            let (border, bg) = match kind {
                AdmonitionKind::Info => (t.blue, t.blue_bg),
                AdmonitionKind::Warning => (t.orange, t.orange_bg),
                AdmonitionKind::Critical => (t.red, t.red_bg),
            };
            let own = heights.get(&index).copied().unwrap_or(front);
            let box_height = front + (own - front) * e;
            let shift = width.map_or(px(0.), |w| w * (1. - scale) / 2.);
            card = card
                .h(box_height.max(px(0.)))
                .overflow_hidden()
                .child(div().absolute().top_0().left(-shift).opacity(e.clamp(0., 1.)).child(content))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(16.))
                        .border_1()
                        .border_color(border)
                        .bg(bg)
                        .opacity((1. - e).clamp(0., 1.)),
                );
        }
        if expanded {
            let collapse = state.clone();
            card = card.on_click(move |_, _, cx| {
                cx.stop_propagation();
                collapse.update(cx, |s, cx| {
                    s.expanded = false;
                    cx.notify();
                })
            });
        }
        cards.push(card.into_any_element());
    }
    // The front card is drawn last, on top (`zIndex: items.length - index`).
    cards.reverse();
    el.relative()
        .w_full()
        .h(stack_height.max(px(0.)))
        .when(!settled_open, |el| el.overflow_hidden())
        .children(cards)
}
