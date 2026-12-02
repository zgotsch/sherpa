#!/usr/bin/env bash
# Build dist/Sherpa.app with a *stable* codesign identity so Screen Recording TCC
# (com.zgotsch.sherpa) sticks across `mise run app` rebuilds.
#
# Skips re-assemble + resign when the release binary, plist, entitlements, sidecar
# lockfile, and signing identity are unchanged (avoids needless keychain/TCC churn).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

APP_NAME="Sherpa"
EXEC_NAME="sherpa"
OUT_DIR="${SHERPA_APP_OUT:-$ROOT/dist}"
APP="$OUT_DIR/${APP_NAME}.app"
BIN="$ROOT/target/release/${EXEC_NAME}"
SIDE_SRC="$ROOT/harness/pi-durable"
SIDE_DST="$APP/Contents/Resources/pi-durable"
ENTITLEMENTS="$ROOT/macos/Sherpa.entitlements"
INFO_PLIST="$ROOT/macos/Info.plist"

sha_file() {
  if [[ -f "$1" ]]; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    printf 'missing\n'
  fi
}

# Stamp *inputs* (not target/release/sherpa): cargo/mbx may rewrite the Mach-O
# on no-op builds, which would defeat a binary-hash skip and force resign/TCC churn.
input_stamp() {
  local identity="$1"
  local list
  list="$(
    {
      git -C "$ROOT" ls-files src macos Cargo.toml Cargo.lock \
        harness/pi-durable/package.json \
        harness/pi-durable/package-lock.json \
        harness/pi-durable/src \
        scripts/package-app.sh \
        scripts/ensure-codesign-identity.sh 2>/dev/null || true
    } | LC_ALL=C sort -u
  )"
  local files_sha
  if [[ -z "$list" ]]; then
    files_sha="empty"
  else
    files_sha="$(printf '%s\n' "$list" | while IFS= read -r rel; do
      [[ -n "$rel" ]] || continue
      sha_file "$ROOT/$rel"
      printf '%s\n' "$rel"
    done | shasum -a 256 | awk '{print $1}')"
  fi
  printf '%s:%s\n' "$identity" "$files_sha"
}

app_signed_with_label() {
  local app="$1" label="$2"
  codesign --verify "$app" >/dev/null 2>&1 || return 1
  local dv
  dv="$(codesign -dv --verbose=4 "$app" 2>&1 || true)"
  printf '%s\n' "$dv" | grep -q 'Signature=adhoc' && return 1
  printf '%s\n' "$dv" | grep -q "Authority=${label}" || return 1
  return 0
}

echo "→ resolve codesign identity"
IDENT_ENV="$(bash "$ROOT/scripts/ensure-codesign-identity.sh")"
IDENTITY="$(printf '%s\n' "$IDENT_ENV" | sed -n 's/^IDENTITY=//p' | head -n 1)"
KEYCHAIN="$(printf '%s\n' "$IDENT_ENV" | sed -n 's/^KEYCHAIN=//p' | head -n 1)"
LABEL="$(printf '%s\n' "$IDENT_ENV" | sed -n 's/^LABEL=//p' | head -n 1)"
if [[ -z "$IDENTITY" ]]; then
  echo "error: no codesign identity resolved" >&2
  exit 1
fi
echo "  identity: ${LABEL:-$IDENTITY}"

if [[ -n "$KEYCHAIN" ]]; then
  # Dedicated dogfood keychain — unlock so codesign never pops SecurityAgent.
  security unlock-keychain -p "${SHERPA_CODESIGN_KEYCHAIN_PASS:-sherpa-signing}" "$KEYCHAIN" >/dev/null
fi

GIT_SHA="$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo unknown)"
STAMP="$(input_stamp "$IDENTITY")"

if [[ -d "$APP" && -f "$APP/Contents/Resources/PACKAGE_STAMP" ]]; then
  old_stamp="$(tr -d '\n' < "$APP/Contents/Resources/PACKAGE_STAMP" || true)"
  if [[ "$old_stamp" == "$STAMP" ]] && app_signed_with_label "$APP" "$LABEL"; then
    BUNDLE_ID="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist")"
    echo
    echo "Sherpa.app unchanged — skipping cargo/assemble/codesign"
    echo "  path:      $APP"
    echo "  bundle id: $BUNDLE_ID"
    echo "  git sha:   $(tr -d '\n' < "$APP/Contents/Resources/GIT_SHA" 2>/dev/null || echo unknown)"
    echo "  signed as: $LABEL"
    echo "  stamp:     $STAMP"
    echo "  launch:    open \"$APP\""
    exit 0
  fi
fi

echo "→ cargo build --release"
cargo build --release --manifest-path "$ROOT/Cargo.toml"

if [[ ! -x "$BIN" ]]; then
  echo "error: missing release binary at $BIN" >&2
  exit 1
fi

if [[ ! -f "$SIDE_SRC/src/server.mjs" ]]; then
  echo "error: missing pi-durable sidecar at $SIDE_SRC" >&2
  exit 1
fi
if [[ ! -d "$SIDE_SRC/node_modules/@earendil-works/pi-durable" ]]; then
  echo "→ npm install (harness/pi-durable)"
  (cd "$SIDE_SRC" && npm install)
fi

echo "→ assembling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$INFO_PLIST" "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"
cp "$BIN" "$APP/Contents/MacOS/${EXEC_NAME}"
chmod 755 "$APP/Contents/MacOS/${EXEC_NAME}"

echo "→ bundling pi-durable sidecar into Resources"
mkdir -p "$SIDE_DST"
tar -C "$SIDE_SRC" \
  --exclude='data' \
  --exclude='.DS_Store' \
  --exclude='smoke.mjs' \
  -cf - . | tar -C "$SIDE_DST" -xf -
if [[ ! -f "$SIDE_DST/src/server.mjs" ]]; then
  echo "error: failed to bundle pi-durable into $SIDE_DST" >&2
  exit 1
fi

# Stamps must land before codesign so the signature covers them.
printf '%s\n' "$GIT_SHA" > "$APP/Contents/Resources/GIT_SHA"
printf '%s\n' "$STAMP" > "$APP/Contents/Resources/PACKAGE_STAMP"

sign_args=(--force --sign "$IDENTITY")
# No --deep: nested .so under node_modules would each prompt/hang keychain ACL
# checks. Sealed resources still cover them as data for the app signature.
if [[ -n "$KEYCHAIN" ]]; then
  sign_args+=(--keychain "$KEYCHAIN")
fi
if [[ -f "$ENTITLEMENTS" ]]; then
  echo "→ codesign \"$LABEL\" (stable identity, entitlements, no --deep)"
  sign_args+=(--entitlements "$ENTITLEMENTS")
else
  echo "→ codesign \"$LABEL\" (stable identity, no --deep)"
fi
codesign "${sign_args[@]}" "$APP"

echo "→ verify"
codesign --verify --verbose=2 "$APP"
plutil -lint "$APP/Contents/Info.plist" >/dev/null
BUNDLE_ID="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist")"
CODESIGN_DV="$(codesign -dv --verbose=4 "$APP" 2>&1 || true)"
AUTHORITY="$(printf '%s\n' "$CODESIGN_DV" | sed -n 's/^Authority=//p' | head -n 1)"
DR="$(codesign -d -r- "$APP" 2>&1 || true)"
DR="$(printf '%s\n' "$DR" | sed -n 's/^designated => //p' | head -n 1)"

echo
echo "Sherpa.app ready"
echo "  path:      $APP"
echo "  bundle id: $BUNDLE_ID"
echo "  git sha:   $GIT_SHA"
echo "  signed as: ${AUTHORITY:-$LABEL}"
echo "  designated requirement:"
echo "    ${DR:-unknown}"
echo "  sidecar:   $SIDE_DST"
echo "  launch:    open \"$APP\""
echo "  or:        mise run app && open dist/Sherpa.app"
echo
echo "Screen Recording TCC keys off the certificate leaf above (stable across rebuilds),"
echo "not an ad-hoc cdhash. Grant once in System Settings → Privacy & Security →"
echo "Screen Recording for Sherpa, then relaunch. If an old ad-hoc Sherpa row is stuck,"
echo "remove it / toggle off-on once after this signing change."
