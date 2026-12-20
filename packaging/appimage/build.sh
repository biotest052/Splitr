#!/bin/sh
# Builds SPLITR-x86_64.AppImage in the repository root. Needs cargo and appimagetool.
# FFmpeg, curl, sqlite3 and uv are expected on the host, as with the Arch package.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/SPLITR.AppDir"

cd "$root"
cargo build --locked --release -p splitr
install -Dm755 "${CARGO_TARGET_DIR:-target}/release/splitr" "$app/usr/bin/splitr"
install -Dm644 packaging/arch/splitr.desktop "$app/splitr.desktop"
# AppImage tools expect an icon named in the desktop entry.
echo 'Icon=splitr' >> "$app/splitr.desktop"
install -Dm644 packaging/appimage/splitr.svg "$app/splitr.svg"
install -Dm644 LICENSE "$app/usr/share/licenses/splitr/LICENSE"
install -Dm644 resources/fonts/ibm-plex-sans/license.txt "$app/usr/share/licenses/splitr/ibm-plex-sans.txt"
ln -s usr/bin/splitr "$app/AppRun"
ARCH=x86_64 appimagetool "$app" "$root/SPLITR-x86_64.AppImage"
