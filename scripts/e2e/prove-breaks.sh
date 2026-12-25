#!/usr/bin/env bash
# Prove privacy and shutdown checks fail when deliberately broken.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
# shellcheck source=scripts/e2e/lib.sh
source "$ROOT/scripts/e2e/lib.sh"

fail() { echo "PROVE_BREAKS FAIL  $*" >&2; exit 1; }
pass() { echo "PROVE_BREAKS PASS  $*"; }

# Check 3: a leaked off-allowlist row must trip the privacy content check.
LEAK='{"activity":[{"kind":"hid","summary":"secret notes","bundle_id":"com.zgotsch.sherpa.testing-other"}]}'
if activity_has_leak "$LEAK"; then
  pass "leaked secret-notes row is detected"
else
  fail "leaked secret-notes row was not detected"
fi

CLEAN='{"activity":[{"kind":"focus","summary":"focus com.zgotsch.sherpa.testing-editor · main.rs","bundle_id":"com.zgotsch.sherpa.testing-editor"}]}'
if activity_has_leak "$CLEAN"; then
  fail "allowlisted focus row was treated as a leak"
else
  pass "allowlisted focus row is not a leak"
fi

PAUSED='{"activity":[{"kind":"hid","summary":"paused typing","bundle_id":"com.zgotsch.sherpa.testing-editor"}]}'
if activity_has_leak "$PAUSED"; then
  pass "paused-typing content is detected"
else
  fail "paused-typing content was not detected"
fi

# Check 4: a killed child must not look like a clean shutdown.
sleep 30 &
VICTIM=$!
kill -9 "$VICTIM" 2>/dev/null || true
wait_child_status "$VICTIM"
ST="$WAIT_CHILD_STATUS"
if clean_exit_ok "$ST"; then
  fail "killed process reported clean exit status=$ST"
else
  pass "killed process exit status=$ST is not clean"
fi

# Control: a normal exit stays clean.
true &
OKPID=$!
wait_child_status "$OKPID"
ST="$WAIT_CHILD_STATUS"
if clean_exit_ok "$ST"; then
  pass "normal exit status=$ST is clean"
else
  fail "normal exit reported status=$ST"
fi

echo "prove-breaks: OK"
