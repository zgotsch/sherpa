#!/usr/bin/env bash
# Assert packaging stamp stability (and optionally the live .app designated
# requirement). Features: packaging / signing (7f80c84).
#
# Headless-safe:
#   - Always recomputes the input stamp twice and requires identical output.
#   - If dist/Sherpa.app exists and is signed, also asserts codesign -d -r-
#     designated requirement is non-empty and stable across two reads.
#
# Does NOT rebuild the app (that belongs to `mise run app` on a Mac with a
# codesign identity). Exit 0 on success.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

OUT_DIR="${SHERPA_APP_OUT:-$ROOT/dist}"
APP="$OUT_DIR/Sherpa.app"
EVIDENCE_DIR="${SHERPA_VERIFY_EVIDENCE:-$ROOT/dist/verify/signing}"
mkdir -p "$EVIDENCE_DIR"

sha_file() {
  if [[ -f "$1" ]]; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    printf 'missing\n'
  fi
}

# Mirror of scripts/package-app.sh input_stamp (identity argument ignored for
# equality — we only need the hash half to be deterministic).
input_stamp_hash() {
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
  if [[ -z "$list" ]]; then
    printf 'empty\n'
    return
  fi
  printf '%s\n' "$list" | while IFS= read -r rel; do
    [[ -n "$rel" ]] || continue
    sha_file "$ROOT/$rel"
    printf '%s\n' "$rel"
  done | shasum -a 256 | awk '{print $1}'
}

echo "→ signing stability: input stamp determinism"
stamp1="$(input_stamp_hash)"
stamp2="$(input_stamp_hash)"
printf '%s\n' "$stamp1" >"$EVIDENCE_DIR/stamp1.txt"
printf '%s\n' "$stamp2" >"$EVIDENCE_DIR/stamp2.txt"
if [[ "$stamp1" != "$stamp2" ]]; then
  echo "error: input stamp not stable across two reads" >&2
  echo "  first:  $stamp1" >&2
  echo "  second: $stamp2" >&2
  exit 1
fi
echo "  stamp: $stamp1"

if [[ -d "$APP" ]]; then
  echo "→ signing stability: designated requirement on $APP"
  if ! codesign --verify "$APP" >/dev/null 2>&1; then
    echo "  warn: app present but codesign --verify failed; skipping DR check"
  else
    dr1="$(codesign -d -r- "$APP" 2>&1 || true)"
    dr2="$(codesign -d -r- "$APP" 2>&1 || true)"
    printf '%s\n' "$dr1" >"$EVIDENCE_DIR/designated-requirement-1.txt"
    printf '%s\n' "$dr2" >"$EVIDENCE_DIR/designated-requirement-2.txt"
    if [[ -z "$dr1" || "$dr1" != "$dr2" ]]; then
      echo "error: designated requirement unstable or empty" >&2
      exit 1
    fi
    if printf '%s\n' "$dr1" | grep -q 'Signature=adhoc'; then
      echo "error: app is ad-hoc signed (unstable TCC); use mise run app" >&2
      exit 1
    fi
    echo "  designated requirement stable ($(wc -c <"$EVIDENCE_DIR/designated-requirement-1.txt" | tr -d ' ') bytes)"
  fi
else
  echo "  note: $APP missing — stamp check only (run mise run app on a Mac for DR proof)"
fi

echo "signing stability: OK"
echo "  evidence: $EVIDENCE_DIR"
