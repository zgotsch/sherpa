#!/usr/bin/env bash
# Prove privacy and shutdown checks fail when deliberately broken.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
# shellcheck source=scripts/e2e/lib.sh
source "$ROOT/scripts/e2e/lib.sh"

fail() { echo "PROVE_BREAKS FAIL  $*" >&2; exit 1; }
pass() { echo "PROVE_BREAKS PASS  $*"; }

# Check 3: privacy looks at row deltas and bundle ids, not typed text Sherpa never stores.
BEFORE='{"activity_rows":0,"activity":[]}'
LEAK='{"activity_rows":1,"activity":[{"id":1,"kind":"hid","summary":"key×1","bundle_id":"com.zgotsch.sherpa.testing-other"}]}'
if activity_has_offlist_bundle "$LEAK" && activity_gained_rows "$BEFORE" "$LEAK"; then
  pass "leaked off-allowlist key×1 row is detected"
else
  fail "leaked off-allowlist HID row was not detected"
fi

CLEAN='{"activity_rows":1,"activity":[{"id":1,"kind":"focus","summary":"focus com.zgotsch.sherpa.testing-editor · main.rs","bundle_id":"com.zgotsch.sherpa.testing-editor"}]}'
if activity_has_offlist_bundle "$CLEAN"; then
  fail "allowlisted focus row was treated as an off-list leak"
else
  pass "allowlisted focus row is not an off-list leak"
fi

PAUSE_BEFORE='{"activity_rows":0,"activity":[]}'
PAUSE_LEAK='{"activity_rows":1,"activity":[{"id":2,"kind":"hid","summary":"key×1","bundle_id":"com.zgotsch.sherpa.testing-editor"}]}'
if activity_gained_rows "$PAUSE_BEFORE" "$PAUSE_LEAK"; then
  pass "paused HID row delta is detected"
else
  fail "paused HID row delta was not detected"
fi

if activity_gained_rows "$PAUSE_BEFORE" "$PAUSE_BEFORE"; then
  fail "empty pause window was treated as a leak"
else
  pass "zero pause-window rows is not a leak"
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
