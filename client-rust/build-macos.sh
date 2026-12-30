#!/bin/sh
# Build a local app bundle so Finder and the Dock use the MusicX+ name and icon.
set -eu
cd "$(dirname "$0")"
cargo build --locked --target-dir target
app="target/debug/MusicX+.app"
contents="$app/Contents"
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml)
mkdir -p "$contents/MacOS" "$contents/Resources"
cp target/debug/musicxplus "$contents/MacOS/MusicX+"
sips -s format png -z 256 256 musicx.ico --out target/debug/musicx.png >/dev/null
sips -s format icns target/debug/musicx.png --out "$contents/Resources/musicx.icns" >/dev/null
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
