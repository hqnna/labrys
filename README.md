# Labrys

A fast, native Minecraft launcher for Modrinth, with no ads or telemetry.

![Labrys showing the Discover modpacks page](docs/screenshot.png)

# Building from source

Labrys signs in to Minecraft with a Microsoft Entra app, whose client ID is built into the binary.
Register your own app as a public client for personal Microsoft accounts with an `http://localhost`
redirect URI, and [apply to Mojang](https://aka.ms/mce-reviewappid) for Minecraft API access. Without
an ID, Labrys still builds and runs, but can't sign in to Minecraft.

The easiest way to build is with [Nix](https://nixos.org), which provides the toolchain and every library:

```sh
# A binary for any Linux with glibc 2.35 or newer, in dist/
LABRYS_MSA_CLIENT_ID=<client id> nix develop -c build-portable

# Or the Nix package
LABRYS_MSA_CLIENT_ID=<client id> nix build --impure .#labrys
```

On macOS and Windows, install [rustup](https://rustup.rs) and JDK 17, then run:

```sh
LABRYS_MSA_CLIENT_ID=<client id> cargo build -p labrys --release
```

`rust-toolchain.toml` picks the right nightly Rust. Each push to GitHub also builds an AppImage, Flatpak,
macOS app and Windows installer; see [the workflow](.github/workflows/build.yml) and `packaging/`.

# Compatibility

Labrys aims to look and work exactly like the official Modrinth App 0.25.1. It runs as a native app
instead of a web view, and it reuses the official app's launcher core, so instances, mods and settings
behave the same.

| | Modrinth App | Labrys |
| --- | --- | --- |
| Browse, install and update mods, modpacks, resource packs, data packs and shaders | ✅ | ✅ |
| Instances, worlds, servers, logs, files, screenshots, skins and capes | ✅ | ✅ |
| Modrinth account, friends and instance sharing | ✅ | ✅ |
| Settings syncing, Discord status and 32 languages | ✅ | ✅ |
| `modrinth://` links and `.mrpack` files | ✅ | ✅ |
| Ads, analytics and telemetry | Yes | **None** |
| Modrinth+, Modrinth Hosting and news promotion | Yes | **None** |
| Minecraft sign-in | In-app window | Your web browser |
| Automatic updates | ✅ | Not yet |
| Ears skin toggle, app zoom and background blur | ✅ | Not included |
| Data folder | `ModrinthApp` | `labrys` |

Labrys has only been tested on Linux so far. The macOS and Windows builds haven't been tried yet.

# Licensing

Labrys is licensed under the [GNU GPL 3.0](LICENSE). It contains code and assets from the
[Modrinth App](https://github.com/modrinth/code), which are under the same licence:

- the launcher core in `crates/theseus` and most other crates
- the icons, badges, instance icons and illustrations in `assets/`
- the Minecraft-style font and the translations in `locales/`

Some parts have their own licence:

- `crates/modrinth-sandbox` and `crates/async-minecraft-ping`: MIT or Apache 2.0, at your choice
- the [Inter](https://rsms.me/inter/) font in `assets/fonts/inter`: SIL Open Font License 1.1
- the Fabric mappings used by the game sandbox: see `crates/modrinth-sandbox/agent/obfuscation/licenses`
- the Windows logo on the Microsoft sign-in button belongs to Microsoft

The Labrys name and axe icon are original to this project. Labrys contains no Modrinth branding and is
not affiliated with or endorsed by Modrinth, Mojang or Microsoft. Minecraft is a trademark of Mojang AB.
