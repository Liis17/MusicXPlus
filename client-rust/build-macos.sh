#!/bin/sh
# Build an app bundle so Finder and the Dock use the MusicX+ name and icon.
# "./build-macos.sh release" makes the universal bundle that gets published.
set -eu
cd "$(dirname "$0")"
if [ "${1:-}" = release ]; then
    out=target/release
    for arch in aarch64 x86_64; do
        cargo build --locked --release --target "$arch-apple-darwin" --target-dir target
    done
    mkdir -p "$out"
    lipo -create target/*-apple-darwin/release/musicxplus -output "$out/musicxplus"
else
    out=target/debug
    cargo build --locked --target-dir target
fi
app="$out/MusicX+.app"
contents="$app/Contents"
version=${MUSICX_VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml)}
mkdir -p "$contents/MacOS" "$contents/Resources"
cp "$out/musicxplus" "$contents/MacOS/MusicX+"
sips -s format png -z 256 256 musicx.ico --out "$out/musicx.png" >/dev/null
sips -s format icns "$out/musicx.png" --out "$contents/Resources/musicx.icns" >/dev/null
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>Liis17.MusicXPlus</string>
    <key>CFBundleName</key><string>MusicX+</string>
    <key>CFBundleExecutable</key><string>MusicX+</string>
    <key>CFBundleIconFile</key><string>musicx.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app"
