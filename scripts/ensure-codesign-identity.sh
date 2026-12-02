#!/usr/bin/env bash
# Resolve a stable codesigning identity for Sherpa.app dogfood builds.
#
# Preference:
#   1. $SHERPA_CODESIGN_IDENTITY if it names a *valid* identity
#   2. First valid "Apple Development: …" identity on the default keychain search list
#   3. Local self-signed "Sherpa Local" in ~/Library/Keychains/sherpa-signing.keychain-db
#
# Ad-hoc (`codesign --sign -`) pins TCC to the binary cdhash → every rebuild looks
# like a new app (CGPreflightScreenCaptureAccess false while Settings still shows
# Sherpa). A stable cert leaf keeps the designated requirement constant.
#
# Prints machine-readable lines for package-app.sh:
#   IDENTITY=<hash_or_name>
#   KEYCHAIN=<path or empty>
#   LABEL=<human label>
set -euo pipefail

LOCAL_NAME="${SHERPA_LOCAL_IDENTITY_NAME:-Sherpa Local}"
KC="${SHERPA_CODESIGN_KEYCHAIN:-$HOME/Library/Keychains/sherpa-signing.keychain-db}"
KC_PASS="${SHERPA_CODESIGN_KEYCHAIN_PASS:-sherpa-signing}"
P12_PASS="${SHERPA_CODESIGN_P12_PASS:-sherpa-local-dev}"

valid_identities() {
  # Optional keychain path arg; empty → search list.
  if [[ $# -gt 0 && -n "${1:-}" ]]; then
    security find-identity -v -p codesigning "$1" 2>/dev/null || true
  else
    security find-identity -v -p codesigning 2>/dev/null || true
  fi
}

pick_named() {
  local want="$1" keychain="${2:-}"
  valid_identities "$keychain" | sed -n "s/^ *[0-9]*) \\([A-F0-9]*\\) \"${want}\".*/\\1/p" | head -n 1
}

pick_apple_development() {
  valid_identities | sed -n 's/^ *[0-9]*) \([A-F0-9]*\) "\(Apple Development: .*\)"/\1|\2/p' | head -n 1
}

emit() {
  local identity="$1" keychain="$2" label="$3"
  printf 'IDENTITY=%s\n' "$identity"
  printf 'KEYCHAIN=%s\n' "$keychain"
  printf 'LABEL=%s\n' "$label"
}

# Explicit override.
if [[ -n "${SHERPA_CODESIGN_IDENTITY:-}" ]]; then
  hash="$(pick_named "$SHERPA_CODESIGN_IDENTITY" "")"
  if [[ -z "$hash" ]]; then
    # May already be a hash.
    if valid_identities | grep -q "$SHERPA_CODESIGN_IDENTITY"; then
      emit "$SHERPA_CODESIGN_IDENTITY" "" "$SHERPA_CODESIGN_IDENTITY"
      exit 0
    fi
    echo "error: SHERPA_CODESIGN_IDENTITY='$SHERPA_CODESIGN_IDENTITY' is not a valid codesigning identity" >&2
    exit 1
  fi
  emit "$hash" "" "$SHERPA_CODESIGN_IDENTITY"
  exit 0
fi

# Prefer a valid Apple Development cert when present (expired ones are skipped by -v).
apple="$(pick_apple_development)"
if [[ -n "$apple" ]]; then
  hash="${apple%%|*}"
  label="${apple#*|}"
  echo "→ using Apple Development identity: $label" >&2
  emit "$hash" "" "$label"
  exit 0
fi

ensure_local_keychain() {
  if [[ ! -f "$KC" ]]; then
    echo "→ creating dogfood signing keychain: $KC" >&2
    security create-keychain -p "$KC_PASS" "$KC" >/dev/null
  fi
  security set-keychain-settings -lut 21600 "$KC" >/dev/null || true
  security unlock-keychain -p "$KC_PASS" "$KC" >/dev/null

  # Keep login default; put sherpa-signing on the search list for codesign.
  local login="$HOME/Library/Keychains/login.keychain-db"
  if [[ -f "$login" ]]; then
    security list-keychains -d user -s "$KC" "$login" >/dev/null
  else
    security list-keychains -d user -s "$KC" >/dev/null
  fi
}

ensure_local_identity() {
  ensure_local_keychain
  local hash
  hash="$(pick_named "$LOCAL_NAME" "$KC")"
  if [[ -n "$hash" ]]; then
    # Refresh ACL so codesign stays non-interactive.
    security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$KC_PASS" "$KC" >/dev/null 2>&1 || true
    echo "→ codesign identity ok: $LOCAL_NAME ($hash)" >&2
    emit "$hash" "$KC" "$LOCAL_NAME"
    return 0
  fi

  echo "→ creating self-signed identity '$LOCAL_NAME' in $KC" >&2
  local tmp crt key p12
  tmp="$(mktemp -d "${TMPDIR:-/tmp}/sherpa-codesign.XXXXXX")"
  crt="$tmp/sherpa-local.crt"
  key="$tmp/sherpa-local.key"
  p12="$tmp/sherpa-local.p12"

  openssl req -x509 -newkey rsa:2048 -days 3650 \
    -keyout "$key" -out "$crt" -nodes \
    -subj "/CN=${LOCAL_NAME}" \
    -addext "keyUsage=critical,digitalSignature" \
    -addext "extendedKeyUsage=codeSigning" >/dev/null

  openssl pkcs12 -export -legacy \
    -in "$crt" -inkey "$key" \
    -out "$p12" -password "pass:${P12_PASS}" >/dev/null

  security import "$p12" -k "$KC" -P "$P12_PASS" \
    -A -T /usr/bin/codesign -T /usr/bin/security >/dev/null

  security add-trusted-cert -r trustRoot -p codeSign "$crt" >/dev/null 2>&1 \
    || security add-trusted-cert -p codeSign "$crt" >/dev/null 2>&1 \
    || true

  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$KC_PASS" "$KC" >/dev/null 2>&1 || true
  rm -rf "$tmp"

  hash="$(pick_named "$LOCAL_NAME" "$KC")"
  if [[ -z "$hash" ]]; then
    echo "error: failed to create valid identity '$LOCAL_NAME'" >&2
    exit 1
  fi
  echo "→ codesign identity ready: $LOCAL_NAME ($hash)" >&2
  emit "$hash" "$KC" "$LOCAL_NAME"
}

ensure_local_identity
