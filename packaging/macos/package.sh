#!/usr/bin/env bash
# Builds the macOS release artifact: KubeCortex.app inside a .dmg.
#
# Usage: packaging/macos/package.sh <version> <target> <release-dir> <out-dir>
#   <version>      e.g. 0.1.2 (a leading v is removed); the .dmg is named after the tag as given
#   <target>       x86_64-apple-darwin or aarch64-apple-darwin
#   <release-dir>  the directory that holds kubecortex and kubecortex-mcp-bridge
#   <out-dir>      where the .dmg is written
#
# Needs: hdiutil, iconutil and codesign, all on macOS runners. The icon comes from the PNGs in
# design/icon/final, so nothing is downloaded.
set -euo pipefail

tag="$1"
version="${tag#v}"
target="$2"
release="$3"
out="$4"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
png="$root/design/icon/final/png"
name="kubecortex-${tag}-${target}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

app="$work/KubeCortex.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$release/kubecortex" "$release/kubecortex-mcp-bridge" "$app/Contents/MacOS/"
sed "s/__VERSION__/$version/g" "$here/Info.plist" > "$app/Contents/Info.plist"

# Icon: the rendered PNGs, named as iconutil expects, packed into an .icns.
iconset="$work/kubecortex.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256; do
  cp "$png/kubecortex-${size}.png" "$iconset/icon_${size}x${size}.png"
done
cp "$png/kubecortex-32.png" "$iconset/icon_16x16@2x.png"
cp "$png/kubecortex-64.png" "$iconset/icon_32x32@2x.png"
cp "$png/kubecortex-256.png" "$iconset/icon_128x128@2x.png"
cp "$png/kubecortex-512.png" "$iconset/icon_256x256@2x.png"
cp "$png/kubecortex-512.png" "$iconset/icon_512x512.png"
iconutil -c icns "$iconset" -o "$app/Contents/Resources/kubecortex.icns"

# Ad hoc signature (no Apple Developer ID). With no bundle signature at all, macOS calls a
# downloaded app "damaged" and offers no way to open it; with an ad hoc one it says it cannot verify
# the developer, and System Settings > Privacy & Security > Open Anyway lets it run. Inner binaries
# first, then the bundle, so the seal covers Info.plist and the icon.
codesign --force --sign - "$app/Contents/MacOS/kubecortex-mcp-bridge"
codesign --force --sign - "$app/Contents/MacOS/kubecortex"
codesign --force --sign - "$app"
codesign --verify --strict --verbose=2 "$app"

mkdir -p "$out"
dmg_src="$work/dmg"
mkdir -p "$dmg_src"
cp -R "$app" "$dmg_src/"
cp "$root/LICENSE-AGPL" "$root/LICENSE-APACHE" "$root/LICENSE-MIT" "$root/NOTICE" \
  "$root/LICENSING.md" "$dmg_src/"
cp "$root/crates/kubecortex-app/assets/fonts/OFL.txt" "$dmg_src/FONTS-OFL.txt"
ln -s /Applications "$dmg_src/Applications"
# hdiutil guesses the image size from -srcfolder and on CI runners sometimes guesses too small
# ("No space left on device"), so give it the folder's size plus room, and try once more if it
# still fails.
size_mb=$(( $(du -sm "$dmg_src" | cut -f1) + 32 ))
make_dmg() {
  hdiutil create -volname "KubeCortex AI $version" -srcfolder "$dmg_src" -size "${size_mb}m" -ov \
    -format UDZO "$out/$name.dmg" >/dev/null
}
make_dmg || { echo "package: hdiutil failed, trying once more" >&2; sleep 5; make_dmg; }

echo "package: wrote $out/$name.dmg"
