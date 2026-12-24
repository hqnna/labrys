//! `modrinth://` links and `.mrpack` files passed on the command line, and forwarding them to an
//! already running launcher (the original's `tauri-plugin-single-instance` and `get_opening_command`).

use std::sync::Mutex;

/// Commands that arrived before the shell could run them: the launch's own, and on macOS the
/// URLs and files the system opened the app with.
static PENDING: Mutex<Option<Vec<String>>> = Mutex::new(Some(Vec::new()));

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
    #[cfg(windows)]
    if windows::forward_or_serve(command.as_deref().unwrap_or("")) {
        return true;
    }
    if let Some(command) = command {
        queue_or_handle(command);
    }
    false
}

/// The `modrinth://` links and `.mrpack` files macOS opens the app with, which arrive as
/// Apple events instead of arguments.
pub fn open_urls(urls: Vec<String>) {
    for url in urls {
        let command = match url::Url::parse(&url) {
            Ok(parsed) if parsed.scheme() == "file" => match parsed.to_file_path() {
                Ok(path) => path.to_string_lossy().into_owned(),
                Err(()) => continue,
            },
            _ => url,
        };
        queue_or_handle(command);
    }
}

fn queue_or_handle(command: String) {
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    match pending.as_mut() {
        Some(queue) => queue.push(command),
        None => {
            drop(pending);
            handle(command);
        }
    }
}

/// Parses `command` and emits it as an app event, which the shell then runs.
pub fn handle(command: String) {
    crate::backend::runtime().spawn(async move {
        if let Err(error) = theseus::handler::parse_and_emit_command(&command).await {
            tracing::warn!("Couldn't handle command {command}: {error:#}");
        }
    });
}

/// Handles the commands that arrived before the backend was ready; later ones run at once.
pub fn handle_opening_command() {
    let queued = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
    for command in queued.into_iter().flatten() {
        handle(command);
    }
}

/// A command a later launch forwarded: an empty one only brings the window forward.
fn receive(line: &str) {
    let line = line.trim();
    if line.is_empty() {
        let _ = theseus::EventState::get().send(theseus::event::AppEvent::FocusWindow);
    } else {
        queue_or_handle(line.to_string());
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
                super::receive(&line);
            }
        });
        false
    }
}

/// The same over a named pipe, like the original's single-instance plugin on Windows.
#[cfg(windows)]
mod windows {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::os::windows::io::FromRawHandle as _;

    use ::windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE};
    use ::windows::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
    use ::windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
        PIPE_WAIT,
    };
    use ::windows::core::HSTRING;

    fn pipe_name() -> String {
        let user = std::env::var("USERNAME").unwrap_or_default();
        format!(r"\\.\pipe\{}-{user}", crate::APP_IDENTIFIER)
    }

    pub fn forward_or_serve(command: &str) -> bool {
        let name = pipe_name();
        if let Ok(mut pipe) = std::fs::OpenOptions::new().write(true).open(&name) {
            if writeln!(pipe, "{command}").is_ok() {
                tracing::info!("Sent the command to the running launcher");
                return true;
            }
        }
        std::thread::spawn(move || {
            let wide = HSTRING::from(name.as_str());
            loop {
                // SAFETY: `wide` outlives the call; the handle is owned by the `File` below.
                let handle = unsafe {
                    CreateNamedPipeW(
                        &wide,
                        PIPE_ACCESS_INBOUND,
                        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                        PIPE_UNLIMITED_INSTANCES,
                        0,
                        4096,
                        0,
                        None,
                    )
                };
                if handle == INVALID_HANDLE_VALUE {
                    tracing::warn!("Couldn't listen for commands on {name}");
                    return;
                }
                // SAFETY: `handle` is a valid pipe handle created above.
                let connected = unsafe { ConnectNamedPipe(handle, None) }.is_ok()
                    || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
                // SAFETY: the pipe handle is not used elsewhere; the `File` closes it.
                let pipe = unsafe { std::fs::File::from_raw_handle(handle.0) };
                if !connected {
                    continue;
                }
                let mut line = String::new();
                if BufReader::new(pipe).read_line(&mut line).is_ok() {
                    super::receive(&line);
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
        // Modrinth Hosting is left out of Labrys.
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
