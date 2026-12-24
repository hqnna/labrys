# Labrys

A native Minecraft launcher for Modrinth content. It is a rewrite of the Modrinth App in Rust with
[GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) instead of a webview, and it keeps
the same pages and behavior. Ads, analytics, telemetry, and promotion of Modrinth+ and Modrinth Hosting
are removed. Modrinth accounts, friends, and shared instances still work.

The launcher core in `crates/theseus` comes from the Modrinth App's `app-lib`. Labrys is not
affiliated with or endorsed by Modrinth.

## Microsoft sign-in needs a client ID

Minecraft accounts sign in through a Microsoft Entra application. Its client ID is compiled into the
binary from the `LABRYS_MSA_CLIENT_ID` environment variable and is not stored in this repository.
A build without it runs, but signing in to Minecraft shows an error.

The application must be a public client for personal Microsoft accounts, with an `http://localhost`
redirect URI, and Mojang must approve it for the Minecraft services API. If you fork Labrys, register
and get approval for your own application; don't reuse someone else's ID.

## Building

With Nix, a development shell provides the nightly toolchain and every library:

```sh
nix develop
LABRYS_MSA_CLIENT_ID=<client id> cargo run -p labrys
```

Inside the shell, Nix's Vulkan loader usually can't find the host's GPU driver. On a non-NixOS system,
run the result through [nixGL](https://github.com/nix-community/nixGL) or use the portable build below.

To build the Nix package:

```sh
LABRYS_MSA_CLIENT_ID=<client id> nix build --impure .#labrys
```

## Running without Nix

`build-portable` builds a binary that runs on any x86_64 Linux with glibc 2.35 or newer,
using the system's own libraries:

```sh
LABRYS_MSA_CLIENT_ID=<client id> nix develop -c build-portable
./dist/labrys-x86_64
```

The binary needs these system packages: libxcb, libxkbcommon (with its X11 part), libseccomp, a Vulkan
loader with a driver for your GPU, and libwayland-client on Wayland or libX11, libXcursor, libXrandr and
libXi on X11. Most desktop distributions install all of them by default.

To make `modrinth://` links and `.mrpack` files open in Labrys, install `assets/labrys.desktop`
to `~/.local/share/applications/` with `Exec` pointing at the binary, then run
`update-desktop-database ~/.local/share/applications`.

## Packages

The [Build workflow](.github/workflows/build.yml) builds every package on each push to `main` and on
pull requests, and keeps them as workflow artifacts. Pushing a `v*` tag also drafts a GitHub release
with all of them attached. Bump `version` in `crates/labrys/Cargo.toml` first, because the macOS bundle
and the Windows installer take their version from it.

| Platform | Packages |
| --- | --- |
| Linux x86_64 and aarch64 | `Labrys-<arch>.AppImage`, `Labrys-<arch>.flatpak`, and `labrys-linux-<arch>.tar.gz` with the portable binary |
| macOS 11 or newer | `Labrys-macos.dmg` and `Labrys-macos.zip`, one universal app for Apple silicon and Intel |
| Windows 10 or newer, x86_64 | `Labrys-windows-x86_64-setup.exe` and the portable `labrys-windows-x86_64.zip` |

Set the repository secret `LABRYS_MSA_CLIENT_ID` to the client ID. Builds without it, such as pull
requests from forks, can't sign in to Minecraft.

Some packages need more setup to avoid security warnings:

- **macOS** builds are signed ad hoc, so macOS refuses to open the downloaded app until you allow it
  under System Settings → Privacy & Security, or run `xattr -dr com.apple.quarantine /Applications/Labrys.app`.
  To sign and notarize, add a Developer ID Application certificate as the secrets `MACOS_CERTIFICATE`
  (base64 `.p12`) and `MACOS_CERTIFICATE_PASSWORD`, and `APPLE_ID`, `APPLE_TEAM_ID` and
  `APPLE_APP_PASSWORD` (an app-specific password).
- **Windows** builds aren't code-signed, so SmartScreen warns on the first run.
- The **Flatpak** packages the portable binary instead of building from source, so it can be installed
  from the file (`flatpak install --user Labrys-x86_64.flatpak`) but isn't ready for Flathub. Its data
  lives in `~/.var/app/io.github.hanna.Labrys/data/labrys`, separate from the other Linux builds, and
  the Sandboxing setting doesn't work inside it, because the Flatpak runtime has no `bwrap`.

The packaging files are in `packaging/`. `rust-toolchain.toml` pins the same nightly as the flake for
builds outside Nix; keep the two in step when updating the flake.

## Data

Instances, settings, and accounts are stored in `~/.local/share/labrys`. The window size is stored
in `~/.config/labrys/window-state.json`.

## License

GPL-3.0-only, the same license as the Modrinth App code it builds on.
