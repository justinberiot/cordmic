#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
SOURCE="$ROOT/target/release/Cordmic.app"
DEST=${1:-"$HOME/Applications/Cordmic.app"}

"$ROOT/scripts/build-app.sh"
if [ -e "$DEST" ]; then
    IDENTIFIER=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$DEST/Contents/Info.plist" 2>/dev/null || true)
    if [ "$IDENTIFIER" != "local.cordmic" ] || [ ! -x "$DEST/Contents/MacOS/cordmic" ]; then
        printf 'Error: refusing to replace non-cordmic app at %s.\n' "$DEST" >&2
        exit 1
    fi
    if [ -f "$HOME/Library/LaunchAgents/local.cordmic.daemon.plist" ] || \
       [ -f "$HOME/Library/LaunchAgents/local.cordmic.menubar.plist" ]; then
        "$DEST/Contents/MacOS/cordmic" launch uninstall
    fi
    rm -rf "$DEST"
fi
mkdir -p "$(dirname -- "$DEST")"
ditto "$SOURCE" "$DEST"
if ! "$DEST/Contents/MacOS/cordmic" launch install; then
    rm -rf "$DEST"
    exit 1
fi
printf 'Installed %s\n' "$DEST"
