{
  description = "Monolith: a native Minecraft launcher for Modrinth content, built with GPUI";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-parts.url = "github:hercules-ci/flake-parts";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    inputs@{ flake-parts, ... }:
    flake-parts.lib.mkFlake { inherit inputs; } {
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];

      perSystem =
        {
          pkgs,
          lib,
          inputs',
          self',
          ...
        }:
        let
          toolchain = inputs'.fenix.packages.complete.withComponents [
            "cargo"
            "clippy"
            "rust-src"
            "rustc"
            "rustfmt"
            "rust-analyzer"
          ];

          rustPlatform = pkgs.makeRustPlatform {
            cargo = toolchain;
            rustc = toolchain;
          };

          # Libraries GPUI and the launcher backend load at build or run time.
          runtimeLibs = with pkgs; [
            wayland
            libxkbcommon
            libxcb
            libx11
            libxcursor
            libxrandr
            libxi
            vulkan-loader
            libGL
            fontconfig
            freetype
            dbus
            openssl
            libseccomp
          ];

          nativeBuildInputs = with pkgs; [
            pkg-config
            cmake
            perl
            clang
            mold
            makeWrapper
            jdk21_headless
          ];

          # Java runtimes Minecraft needs; offered to the launcher on PATH-less systems.
          jdk = pkgs.jdk21_headless;

          helperJars = pkgs.callPackage ./nix/java-helpers.nix { };

          # The Microsoft Entra client ID is compiled in, not kept in the source.
          # Pass it with `.override { msaClientId = "..."; }`, or export
          # MONOLITH_MSA_CLIENT_ID and build with `--impure`.
          envClientId = builtins.getEnv "MONOLITH_MSA_CLIENT_ID";

          mkMonolith = lib.makeOverridable (
            {
              msaClientId ? if envClientId == "" then null else envClientId,
            }:
            rustPlatform.buildRustPackage {
              pname = "monolith";
              version = (lib.importTOML ./crates/monolith/Cargo.toml).package.version;
              src = lib.cleanSource ./.;
              cargoLock = {
                lockFile = ./Cargo.lock;
                allowBuiltinFetchGit = true;
              };
              inherit nativeBuildInputs;
              buildInputs = runtimeLibs ++ [
                pkgs.zstd
                pkgs.sqlite
              ];
              env = {
                SQLX_OFFLINE = "true";
                MONOLITH_THESEUS_JAR = "${helperJars.theseus}";
                MONOLITH_SANDBOX_AGENT_JAR = "${helperJars.sandboxAgent}";
              }
              // lib.optionalAttrs (msaClientId != null) {
                MONOLITH_MSA_CLIENT_ID = msaClientId;
              };
              cargoBuildFlags = [
                "-p"
                "monolith"
              ];
              doCheck = false;
              postInstall = ''
                wrapProgram $out/bin/monolith \
                  --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath runtimeLibs}
                install -Dm644 assets/monolith.desktop $out/share/applications/monolith.desktop
                install -Dm644 assets/brand/monolith.svg $out/share/icons/hicolor/scalable/apps/monolith.svg
              '';
              meta = {
                description = "Native Minecraft launcher for Modrinth content";
                license = lib.licenses.gpl3Only;
                mainProgram = "monolith";
                platforms = lib.platforms.linux;
              };
            }
          );

          monolith = mkMonolith { };
          # Builds a binary that runs on any Linux with glibc 2.35 or newer,
          # without Nix: it uses the system loader and the host's Wayland,
          # X11 and GPU libraries. Nix's libraries are only linked against.
          buildPortable = pkgs.writeShellScriptBin "build-portable" ''
            set -euo pipefail
            target="$(uname -m)-unknown-linux-gnu"
            flags="-C link-arg=-Wl,--allow-shlib-undefined"
            for dir in ${lib.concatMapStringsSep " " (p: "${lib.getLib p}/lib") runtimeLibs}; do
              flags="$flags -L native=$dir"
            done
            RUSTFLAGS="$flags" cargo zigbuild -p monolith --release --target "$target.2.35" "$@"
            mkdir -p dist
            cp "target/$target/release/monolith" "dist/monolith-$(uname -m)"
            echo "dist/monolith-$(uname -m)"
          '';
        in
        {
          packages = {
            default = monolith;
            inherit monolith;
            theseus-jar = helperJars.theseus;
            sandbox-agent-jar = helperJars.sandboxAgent;
          };

          apps.default = {
            type = "app";
            program = lib.getExe monolith;
          };

          devShells.default = pkgs.mkShell {
            packages = [
              toolchain
              pkgs.sqlx-cli
              pkgs.cargo-nextest
              pkgs.cargo-zigbuild
              pkgs.zig
              buildPortable
            ]
            ++ nativeBuildInputs;
            buildInputs = runtimeLibs;
            LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;
            SQLX_OFFLINE = "true";
            RUSTFLAGS = "-C link-arg=-fuse-ld=mold";
            JAVA_HOME = "${jdk}";
          };

          formatter = pkgs.nixfmt-rfc-style;
        };
    };
}
