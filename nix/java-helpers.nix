# The Java helper jars the launcher embeds, built ahead of the Rust build
# because Gradle needs Maven Central, which the Nix sandbox blocks. Gradle's
# dependencies are pinned in the *-deps.json files; regenerate one with
#   nix build .#theseus-jar.mitmCache.updateScript && ./result
# (or .#sandbox-agent-jar)
{
  lib,
  stdenv,
  gradle_9,
  jdk17_headless,
}:
let
  gradle = gradle_9.override { java = jdk17_headless; };

  mkJar =
    {
      pname,
      dir,
      task,
      jar,
      deps,
    }:
    stdenv.mkDerivation (finalAttrs: {
      inherit pname;
      version = "0";
      src = lib.cleanSource (../crates + "/${dir}");

      nativeBuildInputs = [ gradle ];

      mitmCache = gradle.fetchDeps {
        pkg = finalAttrs.finalPackage;
        data = deps;
      };

      __darwinAllowLocalNetworking = true;
      gradleBuildTask = task;
      # The default nixDownloadDeps task breaks on Gradle 9; recording the real
      # build captures the same dependencies.
      gradleUpdateTask = task;
      # The toolchain is the JDK Gradle runs on; don't let foojay download one.
      gradleFlags = [
        "-Dorg.gradle.java.installations.auto-download=false"
        "-Dorg.gradle.java.installations.paths=${jdk17_headless}"
      ];

      installPhase = ''
        runHook preInstall
        install -Dm644 build/libs/${jar} $out
        runHook postInstall
      '';
    });
in
{
  theseus = mkJar {
    pname = "theseus-jar";
    dir = "theseus/java";
    task = "shadowJar";
    jar = "theseus.jar";
    deps = ./theseus-deps.json;
  };
  sandboxAgent = mkJar {
    pname = "sandbox-agent-jar";
    dir = "modrinth-sandbox/agent";
    task = "shadowJar";
    jar = "SandboxAgent.jar";
    deps = ./sandbox-agent-deps.json;
  };
}
