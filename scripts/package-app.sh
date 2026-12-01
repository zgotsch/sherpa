#!/usr/bin/env bash
# Build a release Sherpa.app so Screen Recording TCC attaches to com.zgotsch.sherpa.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

APP_NAME="Sherpa"
EXEC_NAME="sherpa"
OUT_DIR="${SHERPA_APP_OUT:-$ROOT/dist}"
APP="$OUT_DIR/${APP_NAME}.app"
BIN="$ROOT/target/release/${EXEC_NAME}"

echo "→ cargo build --release"
cargo build --release --manifest-path "$ROOT/Cargo.toml"

if [[ ! -x "$BIN" ]]; then
  echo "error: missing release binary at $BIN" >&2
  exit 1
fi

echo "→ assembling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/macos/Info.plist" "$APP/Contents/Info.plist"
# PkgInfo marks this as an application bundle (creator code unused).
printf 'APPL????' > "$APP/Contents/PkgInfo"
cp "$BIN" "$APP/Contents/MacOS/${EXEC_NAME}"
chmod 755 "$APP/Contents/MacOS/${EXEC_NAME}"

if [[ -f "$ROOT/macos/Sherpa.entitlements" ]]; then
  echo "→ ad-hoc codesign (with entitlements)"
  codesign --force --deep --sign - \
    --entitlements "$ROOT/macos/Sherpa.entitlements" \
    "$APP"
else
  echo "→ ad-hoc codesign"
  codesign --force --deep --sign - "$APP"
fi

echo "→ verify"
codesign --verify --verbose=2 "$APP"
plutil -lint "$APP/Contents/Info.plist" >/dev/null
BUNDLE_ID="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist")"
echo
echo "Sherpa.app ready"
echo "  path:      $APP"
echo "  bundle id: $BUNDLE_ID"
echo "  launch:    open \"$APP\""
echo "  or:        open -a \"$APP\""
echo
echo "First launch: grant Screen Recording to Sherpa in"
echo "  System Settings → Privacy & Security → Screen Recording"
echo "Then relaunch (TCC attaches to $BUNDLE_ID, not Terminal)."
