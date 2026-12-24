//! The app's floating tooltip panel (`floating/Tooltip.vue`): opens 300ms after hovering its
//! trigger, centered above it with an 8px gap, shifted to stay 8px inside the window, with the
//! rotated-square arrow pointing at the trigger. Use it for rich `#popper` content; plain text
//! tooltips use `TooltipExt::tooltip_text`.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnimationExt as _, AnyElement, Anchor, App, Bounds, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    PathBuilder, Pixels, RenderOnce, StatefulInteractiveElement, Styled, Window, anchored, canvas, deferred, div,
    point, px,
};

use crate::theme::{ActiveTheme as _, Theme};

const SHOW_DELAY: Duration = Duration::from_millis(300);
const OFFSET: Pixels = px(8.);
const PADDING: Pixels = px(8.);

#[derive(Default)]
struct PopperState {
    hovered: bool,
    open: bool,
    generation: u64,
    trigger: Option<Bounds<Pixels>>,
    panel_width: Option<Pixels>,
}

type Content = Rc<dyn Fn(&Theme) -> AnyElement>;

#[derive(IntoElement)]
pub struct Popper {
    id: ElementId,
    trigger: AnyElement,
    content: Content,
}

impl Popper {
    /// `trigger` is wrapped in a hover target; `content` builds the panel's children.
    pub fn new(id: impl Into<ElementId>, trigger: impl IntoElement, content: impl Fn(&Theme) -> AnyElement + 'static) -> Self {
        Self { id: id.into(), trigger: trigger.into_any_element(), content: Rc::new(content) }
    }
}

impl RenderOnce for Popper {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| PopperState::default());
        let (open, trigger, panel_width) = {
            let s = state.read(cx);
            (s.open, s.trigger, s.panel_width)
        };
        let hover_state = state.clone();
        let bounds_state = state.clone();
        let t = cx.theme().clone();

        let panel = open.then_some(trigger).flatten().map(|trigger| {
            let viewport = window.viewport_size();
            let width = panel_width.unwrap_or(px(0.));
            let center = trigger.center().x;
            let left = (center - width / 2.).min(viewport.width - PADDING - width).max(PADDING);
            let arrow_x = (center - left).clamp(px(12.), (width - px(12.)).max(px(12.)));
            let width_state = state.clone();
            deferred(
                anchored().position(point(left, trigger.top() - OFFSET)).anchor(Anchor::BottomLeft).child(
                    fade_in(panel_width.is_some(), div()
                        .relative()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.surface_5)
                        .bg(t.surface_3)
                        .px(px(12.))
                        .py(px(6.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.contrast)
                        .shadow(vec![
                            gpui::BoxShadow::new(px(0.), px(2.), gpui::hsla(0., 0., 0., 0.25)).blur_radius(px(4.)),
                        ])
                        .child((self.content)(&t))
                        .child(arrow(arrow_x, &t))
                        .child(
                            canvas(
                                move |bounds, window, cx| {
                                    let changed = width_state.update(cx, |s, _| {
                                        let changed = s.panel_width != Some(bounds.size.width);
                                        s.panel_width = Some(bounds.size.width);
                                        changed
                                    });
                                    if changed {
                                        window.refresh();
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )),
                ),
            )
            .with_priority(2)
        });

        div()
            .id(self.id)
            .relative()
            .on_hover(move |hovered, _, cx| {
                let hovered = *hovered;
                let generation = hover_state.update(cx, |s, cx| {
                    s.hovered = hovered;
                    s.generation += 1;
                    if !hovered {
                        s.open = false;
                        cx.notify();
                    }
                    s.generation
                });
                if hovered {
                    let state = hover_state.clone();
                    cx
                        .spawn(async move |cx| {
                            cx.background_executor().timer(SHOW_DELAY).await;
                            let _ = state.update(cx, |s, cx| {
                                if s.hovered && s.generation == generation {
                                    s.open = true;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                }
            })
            .child(self.trigger)
            .child(
                canvas(
                    move |bounds, _, cx| bounds_state.update(cx, |s, _| s.trigger = Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .children(panel)
    }
}

/// `.tooltip-enter-active`: opacity 0.1s ease-out, once the panel has been measured and placed.
fn fade_in(ready: bool, panel: gpui::Div) -> gpui::AnyElement {
    if ready {
        panel
            .with_animation(
                "popper-enter",
                gpui::Animation::new(Duration::from_millis(100)).with_easing(super::anim::ease_out),
                |el, d| el.opacity(d),
            )
            .into_any_element()
    } else {
        panel.opacity(0.).into_any_element()
    }
}

/// The 8px square rotated 45° whose bottom-right borders form the arrow under the panel.
fn arrow(x: Pixels, t: &Theme) -> impl IntoElement {
    let (fill, stroke) = (t.surface_3, t.surface_5);
    let half = px(8. * std::f32::consts::FRAC_1_SQRT_2);
    canvas(|_, _, _| {}, move |bounds, _, window, _| {
        let c = bounds.center();
        let (a, apex, b) = (point(c.x - half, c.y), point(c.x, c.y + half), point(c.x + half, c.y));
        let mut body = PathBuilder::fill();
        body.move_to(a - point(px(0.), px(1.)));
        body.line_to(apex);
        body.line_to(b - point(px(0.), px(1.)));
        body.close();
        if let Ok(path) = body.build() {
            window.paint_path(path, fill);
        }
        let mut edge = PathBuilder::stroke(px(1.));
        edge.move_to(a);
        edge.line_to(apex);
        edge.line_to(b);
        if let Ok(path) = edge.build() {
            window.paint_path(path, stroke);
        }
    })
    .absolute()
    .size(px(16.))
    .bottom(px(-8.))
    .left(x - px(8.))
}
