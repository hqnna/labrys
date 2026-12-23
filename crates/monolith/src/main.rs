use gpui::{App, AppContext, Bounds, Context, IntoElement, ParentElement, QuitMode, Render, Styled, TaskExt, Window, WindowBounds, WindowOptions, div, px, rgb, size};

struct Root;

impl Render for Root {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().bg(rgb(0x16181c)).text_color(rgb(0xffffff)).child("monolith")
    }
}

fn main() {
    gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed).run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        cx.open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |_, cx| cx.new(|_| Root)).detach_and_log_err(cx);
    });
}
