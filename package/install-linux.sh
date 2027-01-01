#!/bin/sh
# Puts Sözle into your home folder; no administrator needed. "./install-linux.sh remove" takes it out again
# (your texts and languages stay in ~/.local/share/sozle).
set -e
cd "$(dirname "$0")"
bin="$HOME/.local/bin" apps="$HOME/.local/share/applications" icons="$HOME/.local/share/icons/hicolor/scalable/apps"
if [ "$1" = remove ]; then
    rm -f "$bin/sozle" "$apps/sozle.desktop" "$icons/sozle.svg" "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/sozle.desktop"
    echo "Sözle is removed."
    exit
fi
for lib in libasound.so.2 libxkbcommon-x11.so.0 libXcursor.so.1 libXi.so.6 libX11-xcb.so.1; do
    PATH="$PATH:/sbin:/usr/sbin" ldconfig -p | grep -q "$lib" || missing="$missing $lib"
done
if [ "$missing" ]; then
    echo "Please install these first:$missing"
    echo "Ubuntu, Debian:  sudo apt install libasound2 libxkbcommon-x11-0 libxcursor1 libxi6 libx11-xcb1"
    echo "Fedora:          sudo dnf install alsa-lib libxkbcommon-x11 libXcursor libXi libX11-xcb"
    echo "Arch:            sudo pacman -S alsa-lib libxkbcommon-x11 libxcursor libxi libx11"
    exit 1
fi
mkdir -p "$bin" "$apps" "$icons"
install -m 755 sozle "$bin/sozle"
install -m 644 sozle.svg "$icons/sozle.svg"
sed "s|^Exec=.*|Exec=\"$bin/sozle\"|" sozle.desktop > "$apps/sozle.desktop"
echo "Sözle is installed: find it among your apps, or run $bin/sozle"
