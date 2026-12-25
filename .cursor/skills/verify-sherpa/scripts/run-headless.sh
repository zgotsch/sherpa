#!/usr/bin/env bash
# One-shot headless verification suite (CI-equivalent + evidence copy).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
cd "$ROOT"

export SHERPA_TEST_MODE="${SHERPA_TEST_MODE:-1}"
export SHERPA_PI_DURABLE_PORT="${SHERPA_PI_DURABLE_PORT:-18787}"
export SHERPA_PI_DURABLE_DATA="${SHERPA_PI_DURABLE_DATA:-/tmp/sherpa-verify-$$/pi-data}"
export SHERPA_VERIFY_EVIDENCE="${SHERPA_VERIFY_EVIDENCE:-$ROOT/dist/verify/$(date +%Y%m%d-%H%M%S)}"
mkdir -p "$SHERPA_VERIFY_EVIDENCE" "$SHERPA_PI_DURABLE_DATA"

bash .cursor/skills/verify-sherpa/scripts/doctor.sh

echo "→ cargo test"
cargo test 2>&1 | tee "$SHERPA_VERIFY_EVIDENCE/cargo-test.txt"

echo "→ cargo clippy"
cargo clippy --all-targets -- -D warnings 2>&1 | tee "$SHERPA_VERIFY_EVIDENCE/clippy.txt"

echo "→ smoke-fake"
cargo run -- --smoke-fake 2>&1 | tee "$SHERPA_VERIFY_EVIDENCE/smoke-fake.txt"
cp -f dist/smoke/report.md "$SHERPA_VERIFY_EVIDENCE/smoke-report.md"

echo "→ sidecar decision contract"
(cd harness/pi-durable && npm test) 2>&1 | tee "$SHERPA_VERIFY_EVIDENCE/sidecar-test.txt"

echo "→ signing stability"
bash scripts/check-signing-stability.sh 2>&1 | tee "$SHERPA_VERIFY_EVIDENCE/signing.txt"

echo "→ e2e stub sidecar"
node --test harness/e2e/stub-sidecar.test.mjs 2>&1 | tee "$SHERPA_VERIFY_EVIDENCE/e2e-stub.txt"

echo "→ screen permission CLI (best-effort; exit codes recorded)"
set +e
cargo run -- --check-screen-permission >"$SHERPA_VERIFY_EVIDENCE/check-screen-permission.txt" 2>&1
echo "exit=$?" >>"$SHERPA_VERIFY_EVIDENCE/check-screen-permission.txt"
cargo run -- --diagnose-screen-permission >"$SHERPA_VERIFY_EVIDENCE/diagnose-screen-permission.txt" 2>&1
echo "exit=$?" >>"$SHERPA_VERIFY_EVIDENCE/diagnose-screen-permission.txt"
set -e

echo "headless verify: OK"
echo "  evidence: $SHERPA_VERIFY_EVIDENCE"
