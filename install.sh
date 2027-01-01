#!/bin/sh
# Install WGit for the current user only (nothing outside $HOME):
#   ~/.local/bin/wgit, its .desktop file and icon.
# Usage: ./install.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$here"
cargo build --release
bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$bin" "$data/applications" "$data/icons/hicolor/scalable/apps" "$data/icons/hicolor/16x16/apps"
install -m 755 target/release/wgit "$bin/wgit"
# absolute Exec path: works even when ~/.local/bin is not in the PATH of Plasma
sed -e "s|^Exec=wgit|Exec=$bin/wgit|" -e "s|^X-W11-Tile=wgit|X-W11-Tile=$bin/wgit|" "$here/assets/wgit.desktop" > "$data/applications/wgit.desktop"
chmod 644 "$data/applications/wgit.desktop"
install -m 644 "$here/assets/wgit.svg" "$data/icons/hicolor/scalable/apps/wgit.svg"
# the 16 px drawing of the same icon (flat glyph, for the panel and small lists)
install -m 644 "$here/assets/wgit-16.svg" "$data/icons/hicolor/16x16/apps/wgit.svg"
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$data/icons/hicolor" 2>/dev/null || true
command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" || true
# refresh KDE's app cache so the launcher sees it at once
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true
echo "Installed: $bin/wgit"
