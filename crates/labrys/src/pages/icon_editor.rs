//! Generated instance icons: the background/symbol catalog (`editor-catalog.ts`), "Randomize"
//! (`surpriseMe`), and the "Customize" `IconEditorModal`.

use std::rc::Rc;

use anyhow::{Context as _, Result};
use std::time::Duration;

use gpui::{
    App, Background, Context, CursorStyle, DispatchPhase, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, img, linear_color_stop, linear_gradient, point,
    prelude::FluentBuilder as _, px, rgb,
};
use theseus::prelude::{IconBackground, IconConfig};

use crate::assets::Assets;
use crate::theme::ActiveTheme as _;
use crate::ui::{Button, ButtonColor, ButtonKind, ModalFrame, close_modal, icon_sized};

/// `backgroundOptions`: id, top color, bottom color.
pub const BACKGROUNDS: [(&str, &str, &str); 12] = [
    ("rose", "#D62E63", "#F95C62"),
    ("orange", "#FF8D29", "#FFB452"),
    ("yellow", "#FFC629", "#FFEE53"),
    ("lime", "#6FDA1D", "#CBFF50"),
    ("green", "#0B9F21", "#4FD24B"),
    ("purple", "#4739FF", "#6670FF"),
    ("blue", "#227EFF", "#5EC1FF"),
    ("lavender", "#C056FD", "#B889FF"),
    ("pink", "#F640C0", "#FF7BF1"),
    ("light_gray", "#AEAEAE", "#D9D9D9"),
    ("gray", "#373C4C", "#4C4F58"),
    ("dark_gray", "#1B1D29", "#252731"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Loader,
    Modded,
    Vanilla,
}

/// `symbolOptions`: id, asset file, category. Loader symbols are excluded from randomization.
const SYMBOLS: [(&str, &str, Category); 49] = [
    ("fabric", "fabric", Category::Loader),
    ("forge", "forge", Category::Loader),
    ("neoforge", "neoforge", Category::Loader),
    ("quilt", "quilt", Category::Loader),
    ("poke_ball", "poke-ball", Category::Modded),
    ("orb", "orb", Category::Modded),
    ("cooking_pot", "cooking-pot", Category::Modded),
    ("skillet", "skillet", Category::Modded),
    ("globe", "globe", Category::Modded),
    ("pancakes", "pancakes", Category::Modded),
    ("backpack", "backpack", Category::Modded),
    ("couch", "couch", Category::Modded),
    ("tiny_potato", "tiny-potato", Category::Modded),
    ("blue_shark", "blue-shark", Category::Modded),
    ("brown_bear", "brown-bear", Category::Modded),
    ("moobloom", "moobloom", Category::Modded),
    ("create_wrench", "wrench", Category::Modded),
    ("cogwheel", "cogwheel", Category::Modded),
    ("engine", "engine", Category::Modded),
    ("tire", "tire", Category::Modded),
    ("oxygen_distributor", "oxygen-distributor", Category::Modded),
    ("space_helmet", "space-helmet", Category::Modded),
    ("gizmo", "gizmo", Category::Modded),
    ("terminal", "terminal", Category::Modded),
    ("wrenth_rinth", "wrench-rinth", Category::Modded),
    ("mr_pack", "mr-pack", Category::Modded),
    ("grass_block", "grass-block", Category::Vanilla),
    ("crafting_table", "crafting-table", Category::Vanilla),
    ("furnace", "furnace", Category::Vanilla),
    ("chest", "chest", Category::Vanilla),
    ("bookshelf", "bookshelf", Category::Vanilla),
    ("redstone_block", "redstone-block", Category::Vanilla),
    ("sticky_piston", "sticky-piston", Category::Vanilla),
    ("slime_block", "slime-block", Category::Vanilla),
    ("cake", "cake", Category::Vanilla),
    ("campfire", "campfire", Category::Vanilla),
    ("pickaxe", "pickaxe", Category::Vanilla),
    ("sword", "sword", Category::Vanilla),
    ("zombie", "zombie", Category::Vanilla),
    ("creeper", "creeper", Category::Vanilla),
    ("skeleton", "skeleton", Category::Vanilla),
    ("ender_dragon", "ender-dragon", Category::Vanilla),
    ("ender_chest", "ender-chest", Category::Vanilla),
    ("sculk_sensor", "sculk-sensor", Category::Vanilla),
    ("beacon", "beacon", Category::Vanilla),
    ("enchanting_table", "enchanting-table", Category::Vanilla),
    ("lantern", "lantern", Category::Vanilla),
    ("tnt", "tnt", Category::Vanilla),
    ("command_block", "command-block", Category::Vanilla),
];

/// `RANDOM_CONFIG_BLACKLIST`: combinations that look bad together.
const BLACKLIST: [(&str, &str); 16] = [
    ("purple", "globe"),
    ("blue", "globe"),
    ("gray", "cogwheel"),
    ("dark_gray", "cogwheel"),
    ("rose", "poke_ball"),
    ("lime", "slime_block"),
    ("green", "slime_block"),
    ("rose", "redstone_block"),
    ("rose", "couch"),
    ("orange", "space_helmet"),
    ("rose", "tnt"),
    ("yellow", "moobloom"),
    ("green", "wrenth_rinth"),
    ("lime", "mr_pack"),
    ("light_gray", "skillet"),
    ("light_gray", "cooking_pot"),
];

const DEFAULT_BACKGROUND: &str = "purple";
const DEFAULT_SYMBOL: &str = "grass_block";

fn random_index(len: usize) -> usize {
    (uuid::Uuid::new_v4().as_u128() % len as u128) as usize
}

fn hex(color: &str) -> Hsla {
    rgb(u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0)).into()
}

pub fn background_fill(top: &str, bottom: &str) -> Background {
    linear_gradient(180., linear_color_stop(hex(top), 0.), linear_color_stop(hex(bottom), 1.))
}

fn symbol_asset(symbol: &str) -> Option<&'static str> {
    SYMBOLS.iter().find(|(id, ..)| *id == symbol).map(|(_, file, _)| *file)
}

fn symbol_path(file: &str) -> SharedString {
    format!("instance-icons/{file}.png").into()
}

fn config_for(background: &str, symbol: &str) -> IconConfig {
    let (_, top, bottom) =
        BACKGROUNDS.iter().find(|(id, ..)| *id == background).copied().unwrap_or(BACKGROUNDS[5]);
    IconConfig {
        background: IconBackground::LinearTopDownGradient {
            top_color: top.to_string(),
            bottom_color: bottom.to_string(),
        },
        symbol: symbol.to_string(),
    }
}

fn background_id(config: &IconConfig) -> Option<&'static str> {
    match &config.background {
        IconBackground::LinearTopDownGradient { top_color, bottom_color } => BACKGROUNDS
            .iter()
            .find(|(_, t, b)| t.eq_ignore_ascii_case(top_color) && b.eq_ignore_ascii_case(bottom_color))
            .map(|(id, ..)| *id),
        IconBackground::Color { .. } => None,
    }
}

/// `surpriseMe`: a random background and symbol, both different from `current`.
pub fn random_config(current: Option<&IconConfig>) -> IconConfig {
    let current_bg = current.and_then(background_id);
    let current_symbol = current.map(|c| c.symbol.as_str());
    let options: Vec<(&str, &str)> = BACKGROUNDS
        .iter()
        .flat_map(|(bg, ..)| {
            SYMBOLS
                .iter()
                .filter(move |(symbol, _, category)| {
                    *category != Category::Loader
                        && Some(*bg) != current_bg
                        && Some(*symbol) != current_symbol
                        && !BLACKLIST.contains(&(*bg, *symbol))
                })
                .map(move |(symbol, ..)| (*bg, *symbol))
        })
        .collect();
    let (bg, symbol) = options[random_index(options.len())];
    config_for(bg, symbol)
}

/// Renders `config` through theseus and returns the cached icon path.
pub async fn generate(config: IconConfig, add_to_recents: bool) -> Result<String> {
    let file = symbol_asset(&config.symbol).context("unknown icon symbol")?;
    let bytes = Assets::get(&format!("instance-icons/{file}.png")).context("missing icon symbol")?.data.to_vec();
    crate::backend::run(async move {
        theseus::instance::cache_generated_icon(config, bytes, add_to_recents).await
    })
    .await
}

/// Renders `config` and sets it as `instance_id`'s icon (`instance_edit_generated_icon`).
pub async fn apply_to_instance(instance_id: String, config: IconConfig) -> Result<String> {
    let file = symbol_asset(&config.symbol).context("unknown icon symbol")?;
    let bytes = Assets::get(&format!("instance-icons/{file}.png")).context("missing icon symbol")?.data.to_vec();
    crate::backend::run(async move { theseus::instance::edit_generated_icon(&instance_id, config, bytes).await }).await
}

type OnSaved = Rc<dyn Fn(String, IconConfig, &mut Window, &mut App)>;

/// The "Icon editor" modal opened by "Customize".
pub struct IconEditorModal {
    background: &'static str,
    symbol: &'static str,
    recents: Vec<IconConfig>,
    saving: bool,
    on_saved: OnSaved,
    bg_scroll: gpui::ScrollHandle,
    /// `onBackgroundPointerDown`: pointer x and scroll offset x when the press started, and
    /// whether it has moved the 4px that turns it into a drag.
    bg_drag: Option<(Pixels, Pixels, bool)>,
    /// `suppressBackgroundClick`: the release that ends a drag doesn't pick a background.
    bg_suppress_click: bool,
}

/// `.background-scroll-shadow-*`: `transition-opacity duration-200`.
const BG_FADE: std::time::Duration = std::time::Duration::from_millis(200);

impl IconEditorModal {
    pub fn new(
        config: Option<&IconConfig>,
        on_saved: impl Fn(String, IconConfig, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let background = config.and_then(background_id).unwrap_or(DEFAULT_BACKGROUND);
        let symbol = config
            .and_then(|c| SYMBOLS.iter().find(|(id, ..)| *id == c.symbol).map(|(id, ..)| *id))
            .unwrap_or(DEFAULT_SYMBOL);
        let task = crate::backend::run(theseus::instance::get_recent_icon_configs());
        cx.spawn(async move |this, cx| {
            if let Ok(recents) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.recents = recents;
                    cx.notify();
                });
            }
        })
        .detach();
        Self { background, symbol, recents: Vec::new(), saving: false, on_saved: Rc::new(on_saved), bg_scroll: gpui::ScrollHandle::new(), bg_drag: None, bg_suppress_click: false }
    }

    fn config(&self) -> IconConfig {
        config_for(self.background, self.symbol)
    }

    fn apply(&mut self, config: &IconConfig) {
        if let Some(bg) = background_id(config) {
            self.background = bg;
        }
        if let Some((id, ..)) = SYMBOLS.iter().find(|(id, ..)| *id == config.symbol) {
            self.symbol = id;
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        cx.notify();
        let config = self.config();
        let on_saved = self.on_saved.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = generate(config.clone(), true).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                cx.notify();
                match result {
                    Ok(path) => {
                        close_modal(cx);
                        on_saved(path, config, window, cx);
                    }
                    Err(error) => tracing::error!("Could not save the icon: {error:#}"),
                }
            });
        })
        .detach();
    }
}

fn preview(background: &str, symbol: &str, size: f32, radius: f32) -> gpui::Div {
    let (_, top, bottom) =
        BACKGROUNDS.iter().find(|(id, ..)| *id == background).copied().unwrap_or(BACKGROUNDS[5]);
    let file = symbol_asset(symbol).unwrap_or("grass-block");
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(radius))
        .overflow_hidden()
        .bg(background_fill(top, bottom))
        .child(img(symbol_path(file)).size_full().rounded(px(radius)))
}

fn check_badge() -> gpui::Div {
    div()
        .absolute()
        .top(px(6.))
        .right(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded_full()
        .bg(gpui::hsla(0., 0., 1., 0.8))
        .child(icon_sized("check", px(16.), gpui::black()))
}

impl Render for IconEditorModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let outline = |selected: bool| if selected { t.brand } else { gpui::hsla(0., 0., 1., 0.1) };
        let grid_cell = px(((928.0_f32 - 244. - 32. - 50.) / 6.).floor());
        let body_h = px(552.).min(window.viewport_size().height - px(272.));

        let recents: Vec<_> = self
            .recents
            .iter()
            .filter_map(|config| Some((background_id(config)?, config.symbol.clone(), config.clone())))
            .filter(|(_, symbol, _)| symbol_asset(symbol).is_some())
            .take(8)
            .enumerate()
            .map(|(i, (bg, symbol, config))| {
                preview(bg, &symbol, 40., 12.)
                    .id(("recent-icon", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply(&config);
                        cx.notify();
                    }))
            })
            .collect();

        let aside = div()
            .id("icon-editor-aside")
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(16.))
            .w(px(244.))
            .p(px(24.))
            .border_r_1()
            .border_color(t.surface_5)
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(14.))
                    .w_full()
                    .p(px(20.))
                    .rounded(px(20.))
                    .border_1()
                    .border_color(t.surface_4)
                    .bg(t.surface_2)
                    .child(preview(self.background, self.symbol, 132., 24.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(preview(self.background, self.symbol, 40., 10.))
                            .child(preview(self.background, self.symbol, 30., 8.))
                            .child(preview(self.background, self.symbol, 20., 6.)),
                    ),
            )
            .child(
                Button::new("surprise-me").label(fl!("instance-icon-editor-surprise-me")).icon("refresh-cw").full_width().on_click(
                    cx.listener(|this, _, _, cx| {
                        let config = random_config(Some(&this.config()));
                        this.apply(&config);
                        cx.notify();
                    }),
                ),
            )
            .when(!recents.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("instance-icon-editor-recents")))
                        .child(div().flex().flex_wrap().gap(px(12.)).children(recents)),
                )
            });

        let backgrounds = BACKGROUNDS.iter().enumerate().map(|(i, (id, top, bottom))| {
            let selected = self.background == *id;
            let id = *id;
            div()
                .id(("icon-bg", i))
                .relative()
                .flex_none()
                .size(grid_cell)
                .rounded(px(20.))
                .border_2()
                .border_color(outline(selected))
                .bg(background_fill(top, bottom))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.bg_suppress_click {
                        return;
                    }
                    this.background = id;
                    cx.notify();
                }))
                .when(selected, |el| el.child(check_badge()))
        }).collect::<Vec<_>>();

        let mut symbol_cells = Vec::new();
        let mut last_category = Category::Loader;
        for (i, (id, file, category)) in SYMBOLS.iter().enumerate() {
            if *category == Category::Vanilla && last_category != Category::Vanilla {
                symbol_cells.push(div().w_full().my(px(10.)).mx(px(4.)).h(px(1.)).bg(t.surface_5).into_any_element());
            }
            last_category = *category;
            let selected = self.symbol == *id;
            let id = *id;
            symbol_cells.push(
                div()
                    .id(("icon-symbol", i))
                    .relative()
                    .flex_none()
                    .size(grid_cell)
                    .rounded(px(20.))
                    .overflow_hidden()
                    .border_2()
                    .border_color(outline(selected))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.symbol = id;
                        cx.notify();
                    }))
                    .child(img(symbol_path(file)).size_full().rounded(px(18.)))
                    .when(selected, |el| el.child(check_badge()))
                    .into_any_element(),
            );
        }

        let bg_scroll = self.bg_scroll.clone();
        let wheel_scroll = bg_scroll.clone();
        let wheel_last = Rc::new(std::cell::Cell::new(bg_scroll.offset().x));
        // `updateBackgroundScrollShadows`.
        let (offset, max) = (bg_scroll.offset().x, bg_scroll.max_offset().x);
        let shadows = (offset < px(0.), offset > -max + px(1.));
        let left_fade = crate::ui::anim::track("icon-bg-fade-left", shadows.0, BG_FADE, window, cx);
        let right_fade = crate::ui::anim::track("icon-bg-fade-right", shadows.1, BG_FADE, window, cx);
        for fade in [left_fade, right_fade] {
            fade.tick(BG_FADE, Duration::ZERO, window);
        }
        let fade = |presence: crate::ui::anim::Presence, angle: f32, side: fn(gpui::Div) -> gpui::Div| {
            side(div().absolute().top_0().bottom_0().w(px(32.)))
                .opacity(presence.eased(BG_FADE, Duration::ZERO, crate::ui::anim::tw_ease))
                .bg(linear_gradient(
                    angle,
                    linear_color_stop(t.surface_2, 0.),
                    linear_color_stop(crate::theme::with_alpha(t.surface_2, 0.), 1.),
                ))
        };
        let left_shadow = fade(left_fade, 90., |el| el.left(px(-2.)));
        let right_shadow = fade(right_fade, 270., |el| el.right_0());
        let dragging = self.bg_drag.is_some_and(|(.., dragging)| dragging);
        let this = cx.entity();
        let watch_scroll = bg_scroll.clone();
        let drag_watch = canvas(
            move |_, window, _| {
                // The row is measured after this render, so redraw when that changes the shadows.
                let (offset, max) = (watch_scroll.offset().x, watch_scroll.max_offset().x);
                if (offset < px(0.), offset > -max + px(1.)) != shadows {
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            move |_, _, window, cx| {
                if this.read(cx).bg_drag.is_none() {
                    return;
                }
                if dragging {
                    window.set_window_cursor_style(CursorStyle::ClosedHand);
                }
                let move_this = this.clone();
                // Pointer capture: the drag follows the pointer anywhere until release.
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    move_this.update(cx, |this, cx| {
                        let Some((start_x, start_offset, dragging)) = this.bg_drag else { return };
                        if event.pressed_button != Some(MouseButton::Left) {
                            this.bg_drag = None;
                            cx.notify();
                            return;
                        }
                        let distance = event.position.x - start_x;
                        if !dragging && distance.abs() < px(4.) {
                            return;
                        }
                        this.bg_drag = Some((start_x, start_offset, true));
                        this.bg_suppress_click = true;
                        let max = this.bg_scroll.max_offset().x;
                        let y = this.bg_scroll.offset().y;
                        this.bg_scroll.set_offset(point((start_offset + distance).clamp(-max, px(0.)), y));
                        cx.notify();
                    });
                });
                let up_this = this.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    up_this.update(cx, |this, cx| {
                        this.bg_drag = None;
                        cx.notify();
                    });
                    // The click this release fires is suppressed, then clicks work again.
                    let this = up_this.downgrade();
                    window.on_next_frame(move |_, cx| {
                        let _ = this.update(cx, |this, _| this.bg_suppress_click = false);
                    });
                });
            },
        )
        .absolute()
        .size_0();
        let content = div()
            .id("icon-editor-content")
            .flex_1()
            .min_w_0()
            .bg(t.surface_2)
            .overflow_y_scroll()
            .child(
                div()
                    .p(px(16.))
                    .border_b_1()
                    .border_color(t.surface_5)
                    .child(
                        div()
                            .mb(px(12.))
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .child(fl!("instance-icon-editor-background")),
                    )
                    .child(
                        // `onBackgroundWheel`: the row turns the wheel into horizontal scrolling
                        // and keeps it from also scrolling the editor while it can still move.
                        div()
                            .id("icon-bg-wheel")
                            .on_scroll(move |_, _, cx| {
                                let now = wheel_scroll.offset().x;
                                if wheel_last.replace(now) != now {
                                    cx.stop_propagation();
                                }
                            })
                            .relative()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event: &MouseDownEvent, _, _| {
                                    this.bg_suppress_click = false;
                                    this.bg_drag = Some((event.position.x, this.bg_scroll.offset().x, false));
                                }),
                            )
                            .child(
                                div()
                                    .id("icon-bg-scroll")
                                    .flex()
                                    .gap(px(10.))
                                    .pb(px(8.))
                                    .pr(px(24.))
                                    .overflow_x_scroll()
                                    .track_scroll(&bg_scroll)
                                    .children(backgrounds),
                            )
                            .child(left_shadow)
                            .child(right_shadow)
                            .child(drag_watch),
                    ),
            )
            .child(
                div()
                    .p(px(16.))
                    .child(
                        div()
                            .mb(px(12.))
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .child(fl!("instance-icon-editor-symbol")),
                    )
                    .child(div().flex().flex_wrap().gap(px(10.)).children(symbol_cells)),
            );

        let saving = self.saving;
        ModalFrame::new(fl!("instance-icon-editor-title"))
            .width(px(928.))
            .flush()
            .actions(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(t.surface_5)
                    .child(div().text_color(t.secondary).child(fl!("instance-icon-editor-description")))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(Button::new("icon-cancel").label(fl!("app-instance-add-server-cancel")).icon("x").on_click(|_, _, cx| close_modal(cx)))
                            .child(
                                Button::new("icon-save")
                                    .label(fl!("instance-icon-editor-save"))
                                    .icon("save")
                                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                                    .disabled(saving)
                                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .w_full()
                    .h(body_h)
                    .child(crate::ui::with_scrollbar(aside, "icon-editor-aside-scrollbar", None, crate::ui::ScrollbarStyle::Native, window, cx))
                    .child(crate::ui::with_scrollbar(content, "icon-editor-content-scrollbar", None, crate::ui::ScrollbarStyle::Native, window, cx)),
            )
    }
}
