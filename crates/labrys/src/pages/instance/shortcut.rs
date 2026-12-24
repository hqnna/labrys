//! `apps/app/src/api/shortcuts`: a desktop shortcut that opens an instance's launch link, as a
//! `.desktop` entry on Linux, an `.app` bundle on macOS and a `.lnk` on Windows.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
use linux::{EXTENSION, create};
#[cfg(target_os = "macos")]
use macos::{EXTENSION, create};
#[cfg(target_os = "windows")]
use self::windows::{EXTENSION, create};

/// Writes the shortcut for instance `id` to `path`, adding the platform's extension, and
/// returns where it went.
pub async fn write(
    name: String,
    id: String,
    server: Option<String>,
    world: Option<String>,
    path: PathBuf,
) -> anyhow::Result<PathBuf> {
    if server.is_some() && world.is_some() {
        anyhow::bail!("shortcut cannot launch both a server and a singleplayer world");
    }
    let path = with_extension(path);
    let existed = tokio::fs::try_exists(&path).await.unwrap_or(false);
    if let Err(error) = create(&name, &launch_url(&id, server, world), &path).await {
        // `cleanup_shortcut_artifact`: don't leave a half-written new shortcut behind.
        if !existed {
            let _ = tokio::fs::remove_file(&path).await;
            let _ = tokio::fs::remove_dir_all(&path).await;
        }
        return Err(error);
    }
    Ok(path)
}

/// `instance_launch_url`.
fn launch_url(id: &str, server: Option<String>, world: Option<String>) -> url::Url {
    let mut url = url::Url::parse("modrinth://launch/instance").expect("static launch URL should parse");
    url.path_segments_mut().expect("launch URL should support path segments").push(id);
    if let Some(server) = server {
        url.query_pairs_mut().append_pair("server", &server);
    } else if let Some(world) = world {
        url.query_pairs_mut().append_pair("singleplayer_world", &world);
    }
    url
}

/// `shortcut_path_with_extension`.
fn with_extension(mut path: PathBuf) -> PathBuf {
    if path.extension().is_none_or(|ext| ext != EXTENSION)
        && let Some(file_name) = path.file_name()
    {
        let mut file_name = OsString::from(file_name);
        file_name.push(".");
        file_name.push(EXTENSION);
        path.set_file_name(file_name);
    }
    path
}

#[cfg(unix)]
async fn make_executable(path: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let mut permissions = tokio::fs::metadata(path).await?.permissions();
    permissions.set_mode(0o755);
    tokio::fs::set_permissions(path, permissions).await?;
    Ok(())
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;

    pub const EXTENSION: &str = "desktop";

    pub async fn create(name: &str, launch_url: &url::Url, path: &Path) -> anyhow::Result<()> {
        let escape = |s: &str| s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "");
        let quote = |s: &str| {
            format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$").replace('`', "\\`"))
        };
        // The original runs `current_exe()`. Inside an AppImage that's a temporary mount, and
        // inside a Flatpak a path the host can't see, so those run the package instead.
        let (exec, icon) = match (std::env::var("FLATPAK_ID"), std::env::var("APPIMAGE")) {
            (Ok(app_id), _) => (format!("flatpak run {} ", quote(&app_id)), app_id),
            (_, Ok(appimage)) => (format!("{} ", quote(&appimage)), "labrys".to_string()),
            _ => (format!("{} ", quote(&std::env::current_exe()?.to_string_lossy())), "labrys".to_string()),
        };
        let contents = format!(
            "[Desktop Entry]\nType=Application\nName={}\nExec={exec}{}\nIcon={icon}\nTerminal=false\nCategories=Game;\n",
            escape(&format!("Launch {name}")),
            quote(launch_url.as_str()),
        );
        tokio::fs::write(path, contents).await?;
        make_executable(path).await
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};

    use super::*;

    pub const EXTENSION: &str = "app";
    /// The app bundle's identifier, as in `packaging/macos/Info.plist`.
    const BUNDLE_IDENTIFIER: &str = "io.github.hqnna.Labrys";

    /// A small bundle whose executable `open`s the launch link.
    pub async fn create(name: &str, launch_url: &url::Url, path: &Path) -> anyhow::Result<()> {
        let contents = path.join("Contents");
        let executable = contents.join("MacOS").join("launch");
        tokio::fs::create_dir_all(contents.join("MacOS")).await?;
        tokio::fs::create_dir_all(contents.join("Resources")).await?;
        let quoted = format!("'{}'", launch_url.as_str().replace('\'', "'\\''"));
        tokio::fs::write(&executable, format!("#!/bin/sh\nexec /usr/bin/open {quoted}\n")).await?;
        tokio::fs::write(
            contents.join("Resources").join("icon.icns"),
            include_bytes!("../../../../../assets/brand/labrys.icns"),
        )
        .await?;
        let mut hasher = DefaultHasher::new();
        launch_url.as_str().hash(&mut hasher);
        let escape = |s: &str| {
            s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
        };
        tokio::fs::write(
            contents.join("Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleExecutable</key>
	<string>launch</string>
	<key>CFBundleIdentifier</key>
	<string>{}.instance-shortcut.{:x}</string>
	<key>CFBundleIconFile</key>
	<string>icon.icns</string>
	<key>CFBundleName</key>
	<string>{}</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
</dict>
</plist>
"#,
                BUNDLE_IDENTIFIER,
                hasher.finish(),
                escape(&format!("Launch {name}")),
            ),
        )
        .await?;
        make_executable(&executable).await
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::os::windows::ffi::OsStrExt as _;

    use ::windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile,
    };
    use ::windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use ::windows::core::{Interface as _, PCWSTR};

    use super::*;

    pub const EXTENSION: &str = "lnk";

    /// A shell link that runs this executable with the launch link.
    pub async fn create(_name: &str, launch_url: &url::Url, path: &Path) -> anyhow::Result<()> {
        let target = std::env::current_exe()?;
        let working_dir = target.parent().map(Path::to_path_buf).unwrap_or_default();
        let (path, url) = (path.to_path_buf(), launch_url.to_string());
        tokio::task::spawn_blocking(move || save_link(&path, &target, &working_dir, &url)).await??;
        Ok(())
    }

    struct ComGuard;

    impl Drop for ComGuard {
        fn drop(&mut self) {
            // SAFETY: paired with the successful `CoInitializeEx` that created this guard.
            unsafe { CoUninitialize() };
        }
    }

    fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn save_link(path: &Path, target: &Path, working_dir: &Path, url: &str) -> anyhow::Result<()> {
        let (path, target, working_dir) = (wide(path.as_os_str()), wide(target.as_os_str()), wide(working_dir.as_os_str()));
        let url = wide(std::ffi::OsStr::new(url));
        let pcwstr = |value: &[u16]| PCWSTR::from_raw(value.as_ptr());
        // SAFETY: COM is initialized on this blocking thread before any COM object is created,
        // `_com` drops after the interfaces, and every PCWSTR points to a NUL-terminated buffer
        // that outlives the call using it.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
            let _com = ComGuard;
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(pcwstr(&target))?;
            link.SetArguments(pcwstr(&url))?;
            link.SetWorkingDirectory(pcwstr(&working_dir))?;
            link.SetIconLocation(pcwstr(&target), 0)?;
            link.cast::<IPersistFile>()?.Save(pcwstr(&path), true)?;
        }
        Ok(())
    }
}
