# Monolith

A native Minecraft launcher for Modrinth content. It is a rewrite of the Modrinth App in Rust with
[GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) instead of a webview, and it keeps
the same pages and behavior. Ads, analytics, telemetry, and promotion of Modrinth+ and Modrinth Hosting
are removed. Modrinth accounts, friends, and shared instances still work.

The launcher core in `crates/theseus` comes from the Modrinth App's `app-lib`. Monolith is not
affiliated with or endorsed by Modrinth.

## Microsoft sign-in needs a client ID

Minecraft accounts sign in through a Microsoft Entra application. Its client ID is compiled into the
binary from the `MONOLITH_MSA_CLIENT_ID` environment variable and is not stored in this repository.
A build without it runs, but signing in to Minecraft shows an error.

The application must be a public client for personal Microsoft accounts, with an `http://localhost`
redirect URI, and Mojang must approve it for the Minecraft services API. If you fork Monolith, register
and get approval for your own application; don't reuse someone else's ID.

## Building

With Nix, a development shell provides the nightly toolchain and every library:

```sh
nix develop
MONOLITH_MSA_CLIENT_ID=<client id> cargo run -p monolith
```

Inside the shell, Nix's Vulkan loader usually can't find the host's GPU driver. On a non-NixOS system,
run the result through [nixGL](https://github.com/nix-community/nixGL) or use the portable build below.

To build the Nix package:

```sh
MONOLITH_MSA_CLIENT_ID=<client id> nix build --impure .#monolith
```

## Running without Nix

`build-portable` builds a binary that runs on any x86_64 Linux with glibc 2.35 or newer,
using the system's own libraries:

```sh
MONOLITH_MSA_CLIENT_ID=<client id> nix develop -c build-portable
./dist/monolith-x86_64
```

The binary needs these system packages: libxcb, libxkbcommon (with its X11 part), libseccomp, a Vulkan
loader with a driver for your GPU, and libwayland-client on Wayland or libX11, libXcursor, libXrandr and
libXi on X11. Most desktop distributions install all of them by default.

To make `modrinth://` links and `.mrpack` files open in Monolith, install `assets/monolith.desktop`
to `~/.local/share/applications/` with `Exec` pointing at the binary, then run
`update-desktop-database ~/.local/share/applications`.

## Data

Instances, settings, and accounts are stored in `~/.local/share/monolith`. The window size is stored
in `~/.config/monolith/window-state.json`.

## License

GPL-3.0-only, the same license as the Modrinth App code it builds on.
