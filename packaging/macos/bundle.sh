#!/usr/bin/env bash
# Builds Labrys.app and a disk image from a compiled binary. Run on macOS.
# Usage: packaging/macos/bundle.sh <labrys binary> <version> <output dir>
# Signs with $MACOS_SIGNING_IDENTITY (a "Developer ID Application" identity in the keychain)
# when it is set, and ad hoc otherwise.
set -euo pipefail

binary=$1
version=$2
out=$3
root=$(cd "$(dirname "$0")/../.." && pwd)

mkdir -p "$out"
app="$out/Labrys.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/labrys"
cp "$root/assets/brand/labrys.icns" "$app/Contents/Resources/labrys.icns"
sed "s/@VERSION@/$version/g" "$root/packaging/macos/Info.plist" > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

if [ -n "${MACOS_SIGNING_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --sign "$MACOS_SIGNING_IDENTITY" "$app"
else
  codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
cp -R "$app" "$staging/"
ln -s /Applications "$staging/Applications"
hdiutil create -volname Labrys -srcfolder "$staging" -ov -format UDZO "$out/Labrys-macos.dmg"
echo "$out/Labrys-macos.dmg"
