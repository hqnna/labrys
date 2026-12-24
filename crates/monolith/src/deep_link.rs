//! `modrinth://` links and `.mrpack` files passed on the command line, and forwarding them to an
//! already running launcher (the original's `tauri-plugin-single-instance` and `get_opening_command`).

use std::sync::OnceLock;

static OPENING_COMMAND: OnceLock<String> = OnceLock::new();

/// The command this process was started with: the first argument that isn't a flag.
fn command_from_args() -> Option<String> {
    let arg = std::env::args().nth(1).filter(|arg| !arg.starts_with('-'))?;
    if arg.starts_with("modrinth://") {
        return Some(arg);
    }
    // The running instance has a different working directory, so send an absolute path.
    Some(std::fs::canonicalize(&arg).map(|p| p.to_string_lossy().into_owned()).unwrap_or(arg))
}

/// Hands this launch's command to a running launcher and returns `true`, or, when none is
/// running, starts accepting commands from later launches and returns `false`.
pub fn forward_or_serve() -> bool {
    let command = command_from_args();
    #[cfg(unix)]
    if unix::forward_or_serve(command.as_deref().unwrap_or("")) {
        return true;
    }
    if let Some(command) = command {
        let _ = OPENING_COMMAND.set(command);
    }
    false
}

/// Parses `command` and emits it as an app event, which the shell then runs.
pub fn handle(command: String) {
    crate::backend::runtime().spawn(async move {
        if let Err(error) = theseus::handler::parse_and_emit_command(&command).await {
            tracing::warn!("Couldn't handle command {command}: {error:#}");
        }
    });
}

/// Handles the command the launcher was started with, once the backend is ready.
pub fn handle_opening_command() {
    if let Some(command) = OPENING_COMMAND.get() {
        handle(command.clone());
    }
}

#[cfg(unix)]
mod unix {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;

    fn socket_path() -> PathBuf {
        match dirs::runtime_dir() {
            Some(dir) => dir.join(format!("{}.sock", crate::APP_IDENTIFIER)),
            None => {
                let user = std::env::var("USER").unwrap_or_default();
                std::env::temp_dir().join(format!("{}-{user}.sock", crate::APP_IDENTIFIER))
            }
        }
    }

    pub fn forward_or_serve(command: &str) -> bool {
        let path = socket_path();
        if let Ok(mut stream) = UnixStream::connect(&path) {
            if writeln!(stream, "{command}").is_ok() {
                tracing::info!("Sent the command to the running launcher");
                return true;
            }
        }
        let _ = std::fs::remove_file(&path);
        let listener = match UnixListener::bind(&path) {
            Ok(listener) => listener,
            Err(error) => {
                tracing::warn!("Couldn't listen for commands on {}: {error}", path.display());
                return false;
            }
        };
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(stream).read_line(&mut line).is_err() {
                    continue;
                }
                let line = line.trim().to_string();
                if line.is_empty() {
                    let _ = theseus::EventState::get().send(theseus::event::AppEvent::FocusWindow);
                } else {
                    super::handle(line);
                }
            }
        });
        false
    }
}

/// Runs a command the way the original's `handleCommand` does.
pub fn run(command: &theseus::event::CommandPayload, window: &mut gpui::Window, cx: &mut gpui::App) {
    use theseus::event::CommandPayload;
    use theseus::instance::QuickPlayType;

    match command.clone() {
        CommandPayload::RunMRPack { path } => {
            if path.ends_with(".mrpack") {
                let warn = crate::shell::store(cx).read(cx).settings.as_ref().is_none_or(|s| s.warn_on_unknown_modpacks);
                crate::pages::create_instance::open_pack_file(path.into(), warn, cx).detach();
            }
        }
        CommandPayload::LaunchInstance { id, server, singleplayer_world } => {
            let quick = match (server, singleplayer_world) {
                (Some(address), _) => {
                    QuickPlayType::Server(theseus::server_address::ServerAddress::Unresolved(address))
                }
                (None, Some(world)) => QuickPlayType::Singleplayer(world),
                (None, None) => QuickPlayType::None,
            };
            // `LaunchInstance`: locked instances aren't launched; errors are toasted (`handleError`).
            if crate::shell::store(cx).read(cx).instance(&id).is_some_and(|m| m.launch_blocked) {
                return;
            }
            let task = crate::backend::run(async move { theseus::instance::run(&id, quick).await });
            cx.spawn(async move |cx| {
                if let Err(error) = task.await {
                    cx.update(|cx| crate::ui::notify_error(cx, &error));
                }
            })
            .detach();
        }
        CommandPayload::InstallServer { id } => {
            crate::shell::navigate(
                crate::router::Route::Project { id: id.into(), tab: Default::default(), instance: None },
                cx,
            );
        }
        CommandPayload::InstallMod { id } | CommandPayload::InstallModpack { id } => {
            install(id, None, window, cx)
        }
        CommandPayload::InstallVersion { id } => {
            let task = crate::backend::run(async move {
                theseus::cache::get_version(&id, Some(theseus::prelude::CacheBehaviour::MustRevalidate))
                    .await?
                    .ok_or_else(|| anyhow::anyhow!("version {id} not found"))
            });
            window
                .spawn(cx, async move |cx| match task.await {
                    Ok(version) => {
                        let _ = cx.update(|window, cx| install(version.project_id, Some(version.id), window, cx));
                    }
                    Err(error) => { let _ = cx.update(|_, cx| crate::ui::notify_error(cx, &error)); }
                })
                .detach();
        }
        CommandPayload::InstallSharedInstanceInvite { invite_id } => {
            crate::pages::shared::install::install_from_invite_id(invite_id, cx)
        }
        // Modrinth Hosting is left out of Monolith.
        command @ CommandPayload::PlayHostingServer { .. } => {
            tracing::warn!(
                "Unsupported command: {}",
                serde_json::to_string(&command).unwrap_or_default()
            );
        }
    }
}

/// `contentInstall.install(id, version)` from a link: modpacks install right away, other
/// projects open the "Install project" modal.
fn install(project_id: String, version_id: Option<String>, window: &mut gpui::Window, cx: &mut gpui::App) {
    let task = crate::backend::run(async move {
        theseus::cache::get_project(&project_id, Some(theseus::prelude::CacheBehaviour::MustRevalidate))
            .await?
            .ok_or_else(|| anyhow::anyhow!("Project not found: '{project_id}'"))
    });
    window
        .spawn(cx, async move |cx| match task.await {
            Ok(project) => {
                let _ = cx.update(|window, cx| {
                    crate::pages::project::install::install_from_link(project, version_id, window, cx)
                });
            }
            Err(error) => { let _ = cx.update(|_, cx| crate::ui::notify_error(cx, &error)); }
        })
        .detach();
}
