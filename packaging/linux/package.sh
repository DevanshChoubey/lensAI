#!/usr/bin/env bash
# Builds the Linux .deb from the release binaries. The release workflow makes the tar.gz itself.
#
# Usage: packaging/linux/package.sh <version> <target> <release-dir> <out-dir>
#   <version>      e.g. 0.1.2 (a leading v is removed)
#   <target>       x86_64-unknown-linux-gnu or aarch64-unknown-linux-gnu
#   <release-dir>  the directory that holds kubecortex and kubecortex-mcp-bridge
#   <out-dir>      where the .deb is written
#
# Needs: dpkg-deb (preinstalled on Ubuntu runners). Nothing is downloaded.
set -euo pipefail

version="${1#v}"
target="$2"
release="$3"
out="$4"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
epoch="${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct)}"

case "$target" in
  x86_64-unknown-linux-gnu) arch=amd64 ;;
  aarch64-unknown-linux-gnu) arch=arm64 ;;
  *) echo "package: no Debian architecture for $target" >&2; exit 2 ;;
esac
for bin in kubecortex kubecortex-mcp-bridge; do
  [[ -x "$release/$bin" ]] || { echo "package: missing $release/$bin" >&2; exit 2; }
done
mkdir -p "$out"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

deb_root="$work/deb"
doc="$deb_root/usr/share/doc/kubecortex"
mkdir -p "$deb_root/DEBIAN" "$deb_root/usr/bin" "$deb_root/usr/share/applications" \
  "$deb_root/usr/share/icons" "$doc"
cp "$release/kubecortex" "$release/kubecortex-mcp-bridge" "$deb_root/usr/bin/"
cp "$here/kubecortex.desktop" "$deb_root/usr/share/applications/kubecortex.desktop"
cp -r "$root/design/icon/final/hicolor" "$deb_root/usr/share/icons/"
cp "$root/LICENSING.md" "$doc/copyright"
cp "$root/LICENSE-AGPL" "$root/LICENSE-APACHE" "$root/LICENSE-MIT" "$root/NOTICE" "$doc/"
cp "$root/crates/kubecortex-app/assets/fonts/OFL.txt" "$doc/FONTS-OFL.txt"
size_kb="$(du -sk "$deb_root" | cut -f1)"
sed -e "s/@VERSION@/$version/" -e "s/@ARCH@/$arch/" -e "s/@SIZE_KB@/$size_kb/" \
  "$here/control.in" > "$deb_root/DEBIAN/control"
find "$deb_root" -type d -exec chmod 0755 {} +
find "$deb_root" -type f -exec chmod 0644 {} +
chmod 0755 "$deb_root/usr/bin/kubecortex" "$deb_root/usr/bin/kubecortex-mcp-bridge"
deb="$out/kubecortex_${version}_${arch}.deb"
SOURCE_DATE_EPOCH="$epoch" dpkg-deb --root-owner-group --build "$deb_root" "$deb" >/dev/null
dpkg-deb --info "$deb" >/dev/null

echo "package: wrote $deb"
