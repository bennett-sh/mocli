#!/bin/sh
# Installs mocli for the current user: the program, its launcher entry and icon.
# `install.sh --remove` takes them out again; settings and history stay.
#
# Run from the unpacked release, or from the repository after a release build.
set -eu

id=io.github.bennett_sh.mocli
here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
config=${XDG_CONFIG_HOME:-$HOME/.config}
binary=$HOME/.local/bin/mocli
entry=$data/applications/$id.desktop
icon=$data/icons/hicolor/256x256/apps/$id.png

if [ "${1:-}" = --remove ]; then
    rm -f "$binary" "$entry" "$icon" "$config/autostart/$id.desktop"
    echo "mocli removed."
    exit 0
fi

if [ -x "$here/mocli" ]; then
    source=$here/mocli
    picture=$here/icon.png
else
    source=$here/../../target/release/mocli
    picture=$here/../../assets/icon.png
fi

install -Dm755 "$source" "$binary"
install -Dm644 "$picture" "$icon"
mkdir -p "$data/applications"
# The full path, so the entry works where ~/.local/bin is not on PATH.
sed "s|^Exec=.*|Exec=\"$binary\"|" "$here/$id.desktop" >"$entry"
echo "mocli installed. Start it from the launcher, or run $binary"
