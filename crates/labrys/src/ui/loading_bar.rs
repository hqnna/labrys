//! Port of `LoadingBar.vue` and the loading-state tokens (`createLoadingStateCore`) that drive it.

use std::collections::HashSet;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, AppContext as _, Context, Entity, Global, IntoElement, ParentElement as _,
    Styled, div, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, relative, rgb,
};

use crate::theme::{ActiveTheme as _, ThemeKind};

/// A pending load; pass it to [`end_loading`] when the load finishes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LoadingToken(u64);

#[derive(Default)]
pub struct LoadingState {
    tokens: HashSet<LoadingToken>,
    next: u64,
    /// 0..=100, like the original's `progress`.
    progress: f32,
    visible: bool,
    /// Counts starts and finishes, so stale timers do nothing.
    generation: u64,
}

struct LoadingGlobal(Entity<LoadingState>);

impl Global for LoadingGlobal {}

pub(super) fn init(cx: &mut App) {
    let entity = cx.new(|_| LoadingState::default());
    cx.set_global(LoadingGlobal(entity));
}

pub fn loading_state(cx: &App) -> Entity<LoadingState> {
    cx.global::<LoadingGlobal>().0.clone()
}

/// Starts a tracked load; the bar shows while any load is pending.
pub fn begin_loading(cx: &mut App) -> LoadingToken {
    loading_state(cx).update(cx, |state, cx| {
        state.next += 1;
        let token = LoadingToken(state.next);
        let was_idle = state.tokens.is_empty();
        state.tokens.insert(token);
        if was_idle {
            state.start(cx);
        }
        token
    })
}

pub fn end_loading(token: LoadingToken, cx: &mut App) {
    loading_state(cx).update(cx, |state, cx| {
        if state.tokens.remove(&token) && state.tokens.is_empty() {
            state.finish(cx);
        }
    });
}

/// `beginManual`: a load that ends by itself after `duration`.
pub fn begin_loading_for(duration: Duration, cx: &mut App) {
    let token = begin_loading(cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(duration).await;
        let _ = cx.update(|cx| end_loading(token, cx));
    })
    .detach();
}

/// Fill duration of the original (`duration: 1000`): 10% every 100ms.
const STEP: f32 = 10.;

impl LoadingState {
    fn start(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.progress = 0.;
        self.visible = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let running = this
                    .update(cx, |state, cx| {
                        if state.generation != generation {
                            return false;
                        }
                        state.progress = (state.progress + STEP).min(100.);
                        cx.notify();
                        state.progress < 100.
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.progress = 100.;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let _ = this.update(cx, |state, cx| {
                if state.generation == generation {
                    state.visible = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// The 2px gradient bar along the top of the content frame. It fades out over 0.4s after
/// the last load ends.
pub fn loading_bar(cx: &App) -> impl IntoElement {
    let t = cx.theme();
    let state = loading_state(cx).read(cx);
    let end = if t.kind == ThemeKind::Light { rgb(0x00af5c) } else { rgb(0x1ffa9a) };
    let bar = || div()
        .absolute()
        .top_0()
        .left_0()
        .h(px(2.))
        .w(relative(state.progress / 100.))
        .rounded(px(2.))
        .bg(linear_gradient(90., linear_color_stop(t.brand, 0.), linear_color_stop(end, 1.)));
    let generation = state.generation;
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(32.))
        .rounded_tl(px(20.))
        .overflow_hidden()
        .when(state.visible, |el| el.child(bar()))
        .when(!state.visible && state.progress > 0., |el| {
            el.child(bar().with_animation(
                ("loading-bar-fade", generation as usize),
                Animation::new(Duration::from_millis(400)),
                |bar, delta| bar.opacity(1. - delta),
            ))
        })
}
