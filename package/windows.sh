#!/bin/sh
# Packs the built sozle.exe into a setup file: package/windows.sh out/sozle-setup.exe (needs NSIS)
set -e
cd "$(dirname "$0")/.."
PATH="$PATH:/c/Program Files (x86)/NSIS"
icon=$(ls -t target/release/build/sozle*/out/sozle.ico target/release/build/sozle/*/out/sozle.ico 2>/dev/null | head -1)
mkdir -p "$(dirname "$1")"
full() { cygpath -aw "$1"; }
MSYS2_ARG_CONV_EXCL='*' makensis -V2 -WX -INPUTCHARSET UTF8 "-DEXE=$(full target/release/sozle.exe)" "-DICON=$(full "$icon")" "-DOUT=$(full "$1")" "$(full package/setup.nsi)"
ls -l "$1"
