#!/bin/sh
# Inside a fresh container: installs the package from out/, lets the app fetch a language and write a recording, and
# removes it again. check-linux.sh x64|arm64
set -e
p="$PWD/out/sozle-linux-$1" clip="$PWD/core/tests/clips/tk03.wav"
if command -v apt-get; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -q > /dev/null
    add="apt-get install -qy --no-install-recommends" del="apt-get purge -qy" file="$p.deb" screen=xvfb
elif command -v dnf; then
    add="dnf install -qy" del="dnf remove -qy" file="$p.rpm" screen=xorg-x11-server-Xvfb
elif command -v zypper; then
    add="zypper -nq --no-gpg-checks install --allow-unsigned-rpm" del="zypper -nq remove" file="$p.rpm" screen=xorg-x11-server-Xvfb
else
    add="pacman -Sy --noconfirm" del="pacman -Rs --noconfirm" file="$p.pkg.tar.zst" screen=xorg-server-xvfb
    pacman -Sy > /dev/null
fi
case $file in *.zst) pacman -U --noconfirm "$file" ;; *) $add "$file" ;; esac > log 2>&1 || { tail -n 30 log; exit 1; }
# before the screen, which would bring some of them along
for lib in asound.so.2 X11.so.6 X11-xcb.so.1 xcb.so.1 Xcursor.so.1 Xi.so.6 xkbcommon.so.0 xkbcommon-x11.so.0; do
    ls /usr/lib*/lib$lib /usr/lib/*/lib$lib /lib/*/lib$lib 2> /dev/null | grep -q . || { echo "missing: lib$lib"; exit 1; }
done
fc-match sans | grep . || { echo "no font"; exit 1; }
sozle help | head -n 1
$add $screen > log 2>&1 || { tail -n 30 log; exit 1; }
export SOZLE_DIR=/tmp/sozle DISPLAY=:9
mkdir $SOZLE_DIR && echo '{"langs":["tk"]}' > $SOZLE_DIR/settings.json
Xvfb :9 > /dev/null 2>&1 & sleep 2
sozle > app.log 2>&1 & app=$!
for i in $(seq 90); do [ -e $SOZLE_DIR/models/tk.tzf ] && break; sleep 1; done
sleep 2
kill -0 $app || { cat app.log; exit 1; } # the window is still open
text=$(sozle transcribe "$clip"); echo "$text"
[ "$text" = "Dilinden sypdyran mamam nädip ýetimhana düşenini gürrüň bermeli bolýar." ]
sozle quit; wait $app
$del sozle > log 2>&1 || { tail -n 30 log; exit 1; }
[ ! -e /usr/bin/sozle ] && [ ! -e /usr/share/applications/sozle.desktop ] && echo "all good"
