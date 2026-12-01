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

# Bundle the Pi Durable Node sidecar (default coach brain).
SIDE_SRC="$ROOT/harness/pi-durable"
SIDE_DST="$APP/Contents/Resources/pi-durable"
if [[ ! -f "$SIDE_SRC/src/server.mjs" ]]; then
  echo "error: missing pi-durable sidecar at $SIDE_SRC" >&2
  exit 1
fi
if [[ ! -d "$SIDE_SRC/node_modules/@earendil-works/pi-durable" ]]; then
  echo "→ npm install (harness/pi-durable)"
  (cd "$SIDE_SRC" && npm install)
fi
echo "→ bundling pi-durable sidecar into Resources"
rm -rf "$SIDE_DST"
mkdir -p "$SIDE_DST"
# Copy package without local SQLite data / junk.
tar -C "$SIDE_SRC" \
  --exclude='data' \
  --exclude='.DS_Store' \
  --exclude='smoke.mjs' \
  -cf - . | tar -C "$SIDE_DST" -xf -
if [[ ! -f "$SIDE_DST/src/server.mjs" ]]; then
  echo "error: failed to bundle pi-durable into $SIDE_DST" >&2
  exit 1
fi

# Stamp the git tip so dogfood can tell a stale bundle from current main.
# Must land before codesign so the signature covers Resources/GIT_SHA.
GIT_SHA="$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo unknown)"
printf '%s\n' "$GIT_SHA" > "$APP/Contents/Resources/GIT_SHA"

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
echo "  git sha:   $GIT_SHA"
echo "  sidecar:   $SIDE_DST"
echo "  launch:    open \"$APP\""
echo "  or:        mise run app && open dist/Sherpa.app"
echo
echo "First launch: grant Screen Recording to Sherpa in"
echo "  System Settings → Privacy & Security → Screen Recording"
echo "Then relaunch (TCC attaches to $BUNDLE_ID, not Terminal)."
echo
echo "Coach brain is always Pi Durable (sidecar auto-spawned; needs Node >=22)."
echo "API key: Keychain (preferred) or gitignored ~/projects/sherpa/.env for dogfood."
echo "If the portrait still shows Mute, you are on a stale build — re-run mise run app."
