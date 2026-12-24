#![recursion_limit = "512"]

#[macro_use]
mod i18n;
mod assets;
mod backend;
mod deep_link;
mod oauth;
mod router;
mod shell;
mod pages;
mod store;
mod theme;
mod ui;
mod window_state;

use gpui::{
    App, AppContext, QuitMode, TitlebarOptions, WindowBackgroundAppearance,
    WindowDecorations, WindowKind, WindowOptions, px, size,
};

/// The directory name under the platform data dir, e.g. `~/.local/share/monolith`.
pub const APP_IDENTIFIER: &str = "monolith";
pub const USER_AGENT: &str = concat!("monolith/", env!("CARGO_PKG_VERSION"));

fn main() -> anyhow::Result<()> {
    // The sandbox re-executes this binary as its helper; handle that before anything else.
    if modrinth_sandbox::helper::run_default()? {
        return Ok(());
    }
    theseus::install_crypto_provider();
    if deep_link::forward_or_serve() {
        return Ok(());
    }

    let runtime = backend::init_runtime();
    let _ = theseus::start_logger(APP_IDENTIFIER);
    runtime.block_on(theseus::EventState::init())?;
    let events = theseus::EventState::get().subscribe();
    let init = backend::run(async { theseus::State::init(APP_IDENTIFIER.to_string()).await });

    let platform = gpui_platform::current_platform(false);
    ui::set_platform(platform.clone());
    gpui::Application::with_platform(platform)
        .with_assets(assets::Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            if let Err(error) = assets::load_fonts(cx) {
                tracing::error!("Failed to load fonts: {error:#}");
            }
            cx.set_http_client(backend::ReqwestHttpClient::new());
            cx.set_global(theme::Theme::dark());
            ui::init(cx);
            let store = store::Store::init(init, events, cx);
            // Apply the saved color theme once settings first load.
            let mut theme_applied = false;
            cx.observe(&store, move |store, cx| {
                if theme_applied {
                    return;
                }
                if let Some((theme, locale)) = store.read(cx).settings.as_ref().map(|s| (s.theme, s.locale.clone())) {
                    theme_applied = true;
                    pages::settings::apply_theme(&theme, cx);
                    i18n::set_locale(&locale, cx);
                }
            })
            .detach();

            let window_bounds = window_state::initial(size(px(1280.), px(800.)), cx);
            let window = cx.open_window(
                WindowOptions {
                    window_bounds: Some(window_bounds),
                    window_min_size: Some(size(px(1100.), px(700.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Monolith".into()),
                        ..Default::default()
                    }),
                    app_id: Some(APP_IDENTIFIER.into()),
                    window_background: WindowBackgroundAppearance::Opaque,
                    window_decorations: Some(WindowDecorations::Client),
                    kind: WindowKind::Normal,
                    ..Default::default()
                },
                move |window, cx| {
                    cx.new(|cx| {
                        cx.observe_window_bounds(window, |_, window, _| window_state::save(window)).detach();
                        shell::Shell::new(store, window, cx)
                    })
                },
            );
            cx.spawn(async move |cx| {
                if let Err(error) = window.await {
                    tracing::error!("Failed to open the window: {error:#}. Check that a Vulkan driver is installed.");
                    let _ = cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.activate(true);
        });
    Ok(())
}
