{
  description = "Labrys: a native Minecraft launcher for Modrinth content, built with GPUI";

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
          # LABRYS_MSA_CLIENT_ID and build with `--impure`.
          envClientId = builtins.getEnv "LABRYS_MSA_CLIENT_ID";

          mkLabrys = lib.makeOverridable (
            {
              msaClientId ? if envClientId == "" then null else envClientId,
            }:
            rustPlatform.buildRustPackage {
              pname = "labrys";
              version = (lib.importTOML ./crates/labrys/Cargo.toml).package.version;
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
                LABRYS_THESEUS_JAR = "${helperJars.theseus}";
                LABRYS_SANDBOX_AGENT_JAR = "${helperJars.sandboxAgent}";
              }
              // lib.optionalAttrs (msaClientId != null) {
                LABRYS_MSA_CLIENT_ID = msaClientId;
              };
              cargoBuildFlags = [
                "-p"
                "labrys"
              ];
              doCheck = false;
              postInstall = ''
                wrapProgram $out/bin/labrys \
                  --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath runtimeLibs}
                install -Dm644 assets/labrys.desktop $out/share/applications/labrys.desktop
                install -Dm644 assets/brand/labrys.svg $out/share/icons/hicolor/scalable/apps/labrys.svg
              '';
              meta = {
                description = "Native Minecraft launcher for Modrinth content";
                license = lib.licenses.gpl3Only;
                mainProgram = "labrys";
                platforms = lib.platforms.linux;
              };
            }
          );

          labrys = mkLabrys { };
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
            RUSTFLAGS="$flags" cargo zigbuild -p labrys --release --target "$target.2.35" "$@"
            mkdir -p dist
            cp "target/$target/release/labrys" "dist/labrys-$(uname -m)"
            echo "dist/labrys-$(uname -m)"
          '';
        in
        {
          packages = {
            default = labrys;
            inherit labrys;
            theseus-jar = helperJars.theseus;
            sandbox-agent-jar = helperJars.sandboxAgent;
          };

          apps.default = {
            type = "app";
            program = lib.getExe labrys;
          };

          devShells.default = pkgs.mkShell {
            packages = [
              toolchain
              pkgs.sqlx-cli
              pkgs.cargo-nextest
              pkgs.cargo-zigbuild
              pkgs.zig
              # Cargo may fetch git dependencies with the git CLI (GitHub's runners turn it
              # on); the host's git can't load with LD_LIBRARY_PATH pointing at Nix's glibc.
              pkgs.git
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
