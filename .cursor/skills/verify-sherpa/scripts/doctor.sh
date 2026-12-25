#!/usr/bin/env bash
# Read-only: is this checkout worth driving?
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
cd "$ROOT"

PORT="${SHERPA_PI_DURABLE_PORT:-8787}"
ERR=0

echo "sherpa doctor: root=$ROOT"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "error: Sherpa verification requires macOS" >&2
  exit 1
fi

if ! command -v cargo >/dev/null; then
  echo "error: cargo missing" >&2
  ERR=1
fi

if ! command -v node >/dev/null; then
  echo "error: node missing (need ≥22)" >&2
  ERR=1
else
  NODE_MAJOR="$(node -p "process.versions.node.split('.')[0]")"
  if [[ "$NODE_MAJOR" -lt 22 ]]; then
    echo "error: node ≥22 required (found $(node -v))" >&2
    ERR=1
  else
    echo "  node: $(node -v)"
  fi
fi

if [[ ! -d harness/pi-durable/node_modules/@earendil-works/pi-durable ]]; then
  echo "error: sidecar deps missing — run: cd harness/pi-durable && npm ci" >&2
  ERR=1
else
  echo "  sidecar deps: ok"
fi

if lsof -nP -iTCP:"$PORT" -sTCP:LISTEN >/dev/null 2>&1; then
  if [[ -n "${SHERPA_PI_DURABLE_URL:-}" || "${SHERPA_TEST_MODE:-}" == "1" ]]; then
    echo "  warn: port $PORT already listening — ensure it is YOUR sidecar (SHERPA_PI_DURABLE_URL=$(printenv SHERPA_PI_DURABLE_URL || true))"
  else
    echo "error: port $PORT already listening; refuse to double-drive a shared sidecar" >&2
    echo "  set SHERPA_TEST_MODE=1 and SHERPA_PI_DURABLE_PORT to an free port" >&2
    ERR=1
  fi
else
  echo "  port $PORT: free"
fi

if [[ "${SHERPA_TEST_MODE:-}" == "1" ]]; then
  echo "  test mode: on (disposable tray/Keychain; live hooks stay on in the real binary)"
else
  echo "  test mode: off (will use product tray id + Keychain service)"
fi

if [[ "$ERR" -ne 0 ]]; then
  exit 1
fi
echo "sherpa doctor: OK"
