#!/bin/sh
# Installs Brewlog for the current user (no root needed):
#   binary  -> ~/.local/bin/brewlog
#   icon    -> ~/.local/share/icons/hicolor/256x256/apps/brewlog.png
#   menu    -> ~/.local/share/applications/brewlog.desktop
# Run it from the unpacked release folder, or from the source folder after
# `cargo build --release`.
set -eu
here=$(cd "$(dirname "$0")" && pwd)

if [ -x "$here/brewlog" ] && [ ! -d "$here/brewlog" ]; then
    bin="$here/brewlog"
elif [ -x "$here/target/release/brewlog" ]; then
    bin="$here/target/release/brewlog"
else
    echo "Can't find the brewlog binary. Build it first with: cargo build --release" >&2
    exit 1
fi
icon="$here/brewlog.png"
[ -f "$icon" ] || icon="$here/assets/icon-256.png"
desktop="$here/brewlog.desktop"
[ -f "$desktop" ] || desktop="$here/packaging/brewlog.desktop"

data="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$HOME/.local/bin" "$data/icons/hicolor/256x256/apps" "$data/applications"
install -m 755 "$bin" "$HOME/.local/bin/brewlog"
install -m 644 "$icon" "$data/icons/hicolor/256x256/apps/brewlog.png"
sed "s|^Exec=.*|Exec=$HOME/.local/bin/brewlog|" "$desktop" > "$data/applications/brewlog.desktop"
chmod 644 "$data/applications/brewlog.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$data/applications" >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q "$data/icons/hicolor" >/dev/null 2>&1 || true

echo "Installed. Find Brewlog in your applications menu, or run: $HOME/.local/bin/brewlog"
case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) echo "(Add ~/.local/bin to your PATH to run 'brewlog' from a terminal.)";; esac
