#!/usr/bin/env bash
# Wraps a portable Labrys binary (from `nix develop -c build-portable`) in an AppImage.
# Usage: packaging/appimage/build.sh dist/labrys-x86_64 dist/Labrys-x86_64.AppImage
# Needs network access the first time, to fetch appimagetool and the AppImage runtime.
set -euo pipefail

binary=$(realpath "$1")
output=$(realpath -m "$2")
root=$(cd "$(dirname "$0")/../.." && pwd)
arch=${ARCH:-$(uname -m)}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
appdir=$work/Labrys.AppDir

install -Dm755 "$binary" "$appdir/usr/bin/labrys"
install -Dm644 "$root/assets/labrys.desktop" "$appdir/usr/share/applications/labrys.desktop"
install -Dm644 "$root/assets/brand/labrys.svg" "$appdir/usr/share/icons/hicolor/scalable/apps/labrys.svg"
install -Dm644 "$root/assets/brand/labrys.png" "$appdir/usr/share/icons/hicolor/256x256/apps/labrys.png"
cp "$appdir/usr/share/applications/labrys.desktop" "$appdir/labrys.desktop"
# .DirIcon must be a PNG: file managers and thumbnailers aren't expected to read SVG.
cp "$root/assets/brand/labrys.png" "$appdir/labrys.png"
ln -s labrys.png "$appdir/.DirIcon"
ln -s usr/bin/labrys "$appdir/AppRun"

tool=${APPIMAGETOOL:-$work/appimagetool}
if [ ! -x "$tool" ]; then
  curl -fsSL -o "$tool" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$arch.AppImage"
  chmod +x "$tool"
fi
# Runs without FUSE, which CI runners and containers often lack.
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=$arch "$tool" --no-appstream "$appdir" "$output"
echo "$output"
