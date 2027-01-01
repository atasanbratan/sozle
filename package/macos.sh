#!/bin/sh
# On a Mac: makes sözle.zip with the app, for Intel and Apple processors.
set -e
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=11.0
for t in aarch64-apple-darwin x86_64-apple-darwin; do cargo build --release -p sozle --target $t; done
app="target/sözle.app"
rm -rf "$app" target/sozle.iconset
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" target/sozle.iconset
lipo -create -output "$app/Contents/MacOS/sozle" target/aarch64-apple-darwin/release/sozle target/x86_64-apple-darwin/release/sozle
cp package/Info.plist "$app/Contents/"
cp license notice.md "$app/Contents/Resources/"
for s in 16 32 128 256; do
    sips -z $s $s assets/sozle.png --out target/sozle.iconset/icon_${s}x$s.png > /dev/null
    sips -z $((s * 2)) $((s * 2)) assets/sozle.png --out target/sozle.iconset/icon_${s}x$s@2x.png > /dev/null
done
iconutil -c icns target/sozle.iconset -o "$app/Contents/Resources/sozle.icns"
codesign --force --sign - "$app" # shortcut: signed for nobody, so macOS asks before the first start; an Apple developer account would stop that
ditto -c -k --keepParent "$app" target/sozle-macos.zip
