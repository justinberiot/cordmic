#!/bin/sh
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
APP="$ROOT/target/release/Cordmic.app"
CONTENTS="$APP/Contents"
MACOS="$CONTENTS/MacOS"

cd "$ROOT"
# The app's version is the package version in Cargo.toml.
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
case "$VERSION" in
    [0-9]*.[0-9]*.[0-9]*) ;;
    *) printf 'Error: no version found in Cargo.toml.\n' >&2; exit 1 ;;
esac
cargo build --release --bins
rm -rf "$APP"
mkdir -p "$MACOS"
cp target/release/cordmic "$MACOS/cordmic"
cp target/release/cordmic-menubar "$MACOS/cordmic-menubar"

# App icon: every size macOS asks for, from the one 1024 px master.
RESOURCES="$CONTENTS/Resources"
ICONSET=$(mktemp -d)/AppIcon.iconset
mkdir -p "$RESOURCES" "$ICONSET"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" assets/AppIcon.png --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" assets/AppIcon.png --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$RESOURCES/AppIcon.icns"
rm -rf "$(dirname "$ICONSET")"
cat >"$CONTENTS/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "https://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundleExecutable</key><string>cordmic-menubar</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundleIdentifier</key><string>local.cordmic</string>
    <key>CFBundleName</key><string>Cordmic</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$CONTENTS/Info.plist" >/dev/null

# Sign with the stable self-signed identity when it exists
# (scripts/create-signing-identity.sh), so macOS keeps "Always Allow" for
# Cordmic's Keychain items across builds; otherwise ad-hoc. Homebrew builds
# with a temporary HOME, so find the login Keychain from the account itself.
IDENTITY=${CORDMIC_SIGNING_IDENTITY:-Cordmic Self-Signed}
USER_HOME=$(dscl . -read "/Users/$(id -un)" NFSHomeDirectory 2>/dev/null | awk '{print $2}')
KEYCHAIN="${USER_HOME:-$HOME}/Library/Keychains/login.keychain-db"
SIGNED="ad-hoc"
if security find-identity -p codesigning "$KEYCHAIN" 2>/dev/null | grep -Fq "\"$IDENTITY\""; then
    if codesign --force --deep --keychain "$KEYCHAIN" --sign "$IDENTITY" "$APP" >/dev/null 2>&1; then
        SIGNED="$IDENTITY"
    else
        printf 'Warning: could not sign with "%s"; signing ad-hoc.\n' "$IDENTITY" >&2
    fi
fi
if [ "$SIGNED" = "ad-hoc" ]; then
    codesign --force --deep --sign - "$APP" >/dev/null
fi
printf 'Built %s (signed: %s)\n' "$APP" "$SIGNED"
