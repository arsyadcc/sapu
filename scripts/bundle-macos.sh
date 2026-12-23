#!/bin/bash
# Builds build/Sapu.app for Apple silicon and Intel Macs.
# Usage: scripts/bundle-macos.sh [--debug]   (--debug: this Mac's architecture only, much faster)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH:/opt/homebrew/bin:/usr/local/bin"

APP="$ROOT/build/Sapu.app"
MACOS="$(sed -n 's/^MACOSX_DEPLOYMENT_TARGET = "\(.*\)"/\1/p' .cargo/config.toml)"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/engine/bin"

if [[ "${1:-}" == "--debug" ]]; then
    cargo build -p sapu --locked
    cp target/debug/sapu "$APP/Contents/MacOS/Sapu"
    ARCHS=("$(go env GOARCH)")
else
    cargo build -p sapu --locked --release --target aarch64-apple-darwin --target x86_64-apple-darwin
    lipo -create -output "$APP/Contents/MacOS/Sapu" \
        target/aarch64-apple-darwin/release/sapu target/x86_64-apple-darwin/release/sapu
    ARCHS=(arm64 amd64)
fi

# The engine's scripts, and its Go helpers built for the same architectures. The helpers are built
# outside engine/, which mirrors the upstream project.
rsync -a --exclude='*-go' --exclude='*-darwin-*' engine/bin engine/lib engine/mole engine/mo engine/LICENSE \
    "$APP/Contents/Resources/engine/"
for helper in analyze status; do
    slices=()
    for arch in "${ARCHS[@]}"; do
        out="$ROOT/build/helpers/$helper-$arch"
        (cd engine && CGO_ENABLED=0 GOOS=darwin GOARCH="$arch" go build -ldflags="-s -w" -o "$out" "./cmd/$helper")
        slices+=("$out")
    done
    lipo -create -output "$APP/Contents/Resources/engine/bin/$helper-go" "${slices[@]}"
done
cp LICENSE "$APP/Contents/Resources/LICENSE"

cat > "$APP/Contents/Info.plist" << PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key><string>en</string>
	<key>CFBundleDisplayName</key><string>Sapu</string>
	<key>CFBundleExecutable</key><string>Sapu</string>
	<key>CFBundleIdentifier</key><string>cc.arsyad.sapu</string>
	<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
	<key>CFBundleName</key><string>Sapu</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>CFBundleShortVersionString</key><string>$VERSION</string>
	<key>CFBundleVersion</key><string>1</string>
	<key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
	<key>LSMinimumSystemVersion</key><string>$MACOS</string>
	<key>NSHighResolutionCapable</key><true/>
	<key>NSHumanReadableCopyright</key><string>Free software licensed under GPL-3.0. Cleanup engine based on Mole (github.com/tw93/Mole).</string>
</dict>
</plist>
PLIST

codesign --force --sign - "$APP"
echo "Built $APP ($(lipo -archs "$APP/Contents/MacOS/Sapu"))"
