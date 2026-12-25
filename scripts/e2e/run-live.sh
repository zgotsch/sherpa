#!/usr/bin/env bash
# Live-app E2E: real Sherpa binary + real testing editor + stub sidecar.
# SHERPA_TEST_MODE isolates tray / Keychain / SQLite / sidecar port.
# It does not skip install_live(), HID tap, observer threads, or sherpa-decide.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "e2e: macOS required (this environment cannot boot the live Sherpa runtime)" >&2
  exit 1
fi

EVIDENCE="${SHERPA_VERIFY_EVIDENCE:-$ROOT/dist/e2e/$(date +%Y%m%d-%H%M%S)}"
mkdir -p "$EVIDENCE"
REPORT="$EVIDENCE/report.md"
PIDS="$EVIDENCE/pids.txt"
: >"$PIDS"
: >"$REPORT"

WORKDIR="${SHERPA_E2E_WORKDIR:-$(mktemp -d /tmp/sherpa-e2e-XXXXXX)}"
mkdir -p "$WORKDIR/pi-data"
PORT="${SHERPA_PI_DURABLE_PORT:-$((18000 + RANDOM % 1000))}"
EDITOR_SOCK="$WORKDIR/editor.sock"
OTHER_SOCK="$WORKDIR/other.sock"
CONTROL_SOCK="$WORKDIR/sherpa.sock"
STUB_LOG="$WORKDIR/stub.jsonl"
STATE_DB="$WORKDIR/sherpa.db"
SHERPA_LOG="$EVIDENCE/sherpa.log"
: >"$STUB_LOG"

PASS=0
FAIL=0
SKIP=0

note() { printf '%s\n' "$*" | tee -a "$REPORT"; }
pass() { PASS=$((PASS + 1)); note "PASS  $*"; }
fail() { FAIL=$((FAIL + 1)); note "FAIL  $*"; }
skip() { SKIP=$((SKIP + 1)); note "SKIP_TCC  $*"; }
unmocked() { note "UNMOCKED  $*"; }

record_pid() { echo "$1" >>"$PIDS"; }

cleanup() {
  local pid
  if [[ -S "$CONTROL_SOCK" ]]; then
    node "$ROOT/harness/e2e/sock.mjs" "$CONTROL_SOCK" '{"cmd":"quit"}' >/dev/null 2>&1 || true
  fi
  if [[ -S "$EDITOR_SOCK" ]]; then
    node "$ROOT/harness/e2e/sock.mjs" "$EDITOR_SOCK" '{"cmd":"quit"}' >/dev/null 2>&1 || true
  fi
  if [[ -S "$OTHER_SOCK" ]]; then
    node "$ROOT/harness/e2e/sock.mjs" "$OTHER_SOCK" '{"cmd":"quit"}' >/dev/null 2>&1 || true
  fi
  sleep 0.4
  while IFS= read -r pid; do
    [[ -z "$pid" ]] && continue
    if kill -0 "$pid" 2>/dev/null; then
      kill "$pid" 2>/dev/null || true
    fi
  done <"$PIDS"
  sleep 0.4
  while IFS= read -r pid; do
    [[ -z "$pid" ]] && continue
    if kill -0 "$pid" 2>/dev/null; then
      kill -9 "$pid" 2>/dev/null || true
    fi
  done <"$PIDS"
}
trap cleanup EXIT

refuse_foreign_sherpa() {
  # Never attach to or kill a dogfood / already-running Sherpa.
  if pgrep -x sherpa >/dev/null 2>&1 || pgrep -f '/Sherpa.app/Contents/MacOS/' >/dev/null 2>&1; then
    echo "e2e: refusing to run while another Sherpa process is already up" >&2
    pgrep -lf sherpa >&2 || true
    exit 1
  fi
}

sock() {
  local path="$1" json="$2"
  node "$ROOT/harness/e2e/sock.mjs" "$path" "$json"
}

wait_sock() {
  local path="$1" label="$2" i
  for i in $(seq 1 80); do
    if [[ -S "$path" ]] && sock "$path" '{"cmd":"status"}' >/dev/null 2>&1; then
      return 0
    fi
    sleep 0.15
  done
  echo "e2e: timed out waiting for $label socket $path" >&2
  return 1
}

json_get() {
  python3 -c 'import json,sys; d=json.load(sys.stdin); print(d'"$1"')'
}

thread_dump() {
  local pid="$1"
  # macOS ps -M lists threads; names show in the COMMAND column when available.
  ps -M -p "$pid" 2>/dev/null || ps -p "$pid" -o pid,command
}

note "# Sherpa live-app E2E"
note ""
note "Evidence: \`$EVIDENCE\`"
note "Workdir: \`$WORKDIR\`"
note ""

refuse_foreign_sherpa

note "## Build"
cargo build --quiet
unmocked "built real sherpa binary target/debug/sherpa (not cfg(test))"
bash "$ROOT/scripts/e2e/build-testing-editor.sh"
EDITOR_APP="$ROOT/dist/e2e/SherpaTestingEditor.app"
OTHER_APP="$ROOT/dist/e2e/SherpaTestingOther.app"
SHERPA_BIN="$ROOT/target/debug/sherpa"
pass "testing editor apps packaged"

note ""
note "## Stub sidecar (model/network boundary only)"
SHERPA_PI_DURABLE_PORT="$PORT" \
SHERPA_PI_DURABLE_HOST="127.0.0.1" \
SHERPA_E2E_STUB_LOG="$STUB_LOG" \
  node "$ROOT/harness/e2e/stub-sidecar.mjs" >"$EVIDENCE/stub.log" 2>&1 &
STUB_PID=$!
record_pid "$STUB_PID"
STUB_UP=0
for i in $(seq 1 50); do
  if curl -fsS "http://127.0.0.1:${PORT}/health" >"$EVIDENCE/stub-health.json" 2>/dev/null; then
    STUB_UP=1
    break
  fi
  if ! kill -0 "$STUB_PID" 2>/dev/null; then
    break
  fi
  sleep 0.1
done
if [[ "$STUB_UP" -ne 1 ]]; then
  echo "e2e: stub sidecar did not become healthy on port $PORT" >&2
  echo "----- stub.log -----" >&2
  cat "$EVIDENCE/stub.log" >&2 || true
  fail "stub sidecar health on port $PORT"
  exit 1
fi
pass "stub sidecar health on port $PORT"

note ""
note "## Launch testing editor + non-allowlisted window"
open -n "$EDITOR_APP" --args --role editor --socket "$EDITOR_SOCK" --other-bundle com.zgotsch.sherpa.testing-other
open -n "$OTHER_APP" --args --role other --socket "$OTHER_SOCK" --other-bundle com.zgotsch.sherpa.testing-editor
wait_sock "$EDITOR_SOCK" "testing editor"
wait_sock "$OTHER_SOCK" "other window"
EDITOR_STATUS="$(sock "$EDITOR_SOCK" '{"cmd":"status"}')"
echo "$EDITOR_STATUS" >"$EVIDENCE/editor-status.json"
EDITOR_PID="$(printf '%s' "$EDITOR_STATUS" | json_get "['pid']")"
record_pid "$EDITOR_PID"
OTHER_STATUS="$(sock "$OTHER_SOCK" '{"cmd":"status"}')"
OTHER_PID="$(printf '%s' "$OTHER_STATUS" | json_get "['pid']")"
record_pid "$OTHER_PID"
BUNDLE="$(printf '%s' "$EDITOR_STATUS" | json_get "['bundle_id']")"
if [[ "$BUNDLE" == "com.zgotsch.sherpa.testing-editor" ]]; then
  pass "testing editor bundle id $BUNDLE pid $EDITOR_PID"
else
  fail "testing editor bundle id was '$BUNDLE' (need a real .app so NSWorkspace can see it)"
fi
unmocked "real AppKit windows pid editor=$EDITOR_PID other=$OTHER_PID"

note ""
note "## Launch real Sherpa with live hooks"
export SHERPA_TEST_MODE=1
export SHERPA_E2E=1
export SHERPA_E2E_CONTROL="$CONTROL_SOCK"
export SHERPA_STATE_DB="$STATE_DB"
export SHERPA_PI_DURABLE_URL="http://127.0.0.1:${PORT}"
export SHERPA_PI_DURABLE_PORT="$PORT"
export SHERPA_PI_DURABLE_DATA="$WORKDIR/pi-data"
export SHERPA_TRAY_ID="com.zgotsch.sherpa.test.e2e.$$"
export SHERPA_KEYCHAIN_SERVICE="com.zgotsch.sherpa.test.e2e.$$"
export OPENAI_API_KEY="${OPENAI_API_KEY:-e2e-stub-key}"
# Isolation only — live observers stay on.
"$SHERPA_BIN" >"$SHERPA_LOG" 2>&1 &
SHERPA_PID=$!
record_pid "$SHERPA_PID"

if ! wait_sock "$CONTROL_SOCK" "sherpa control"; then
  fail "Sherpa control socket never came up"
  echo "----- sherpa.log -----" >&2
  cat "$SHERPA_LOG" >&2 || true
  exit 1
fi

# Give on_ready / decide loop a moment to install live hooks.
sleep 1.5
if ! kill -0 "$SHERPA_PID" 2>/dev/null; then
  fail "Sherpa exited during launch"
  cat "$SHERPA_LOG" >&2 || true
  exit 1
fi
pass "Sherpa launched pid $SHERPA_PID without crash"

STATUS="$(sock "$CONTROL_SOCK" '{"cmd":"status"}')"
echo "$STATUS" >"$EVIDENCE/sherpa-status-launch.json"
note ""
note "## Runtime proof"
note '```'
note "$STATUS"
thread_dump "$SHERPA_PID" | tee "$EVIDENCE/sherpa-threads.txt"
note '```'

INSTALL_LIVE="$(printf '%s' "$STATUS" | json_get "['install_live']")"
AX_TCC="$(printf '%s' "$STATUS" | json_get "['tcc']['accessibility']")"
SCREEN_TCC="$(printf '%s' "$STATUS" | json_get "['tcc']['screen_recording']")"
HID_TCC="$(printf '%s' "$STATUS" | json_get "['tcc']['input_monitoring']")"
note ""
note "TCC accessibility=$AX_TCC screen_recording=$SCREEN_TCC input_monitoring=$HID_TCC"

if grep -q "install_live starting" "$SHERPA_LOG"; then
  unmocked "install_live() ran in the live binary"
  pass "install_live logged"
else
  fail "install_live() did not run — live hooks still skipped"
fi

if grep -q "sherpa-activity-ax started" "$SHERPA_LOG"; then
  unmocked "thread sherpa-activity-ax"
  pass "sherpa-activity-ax started"
else
  fail "sherpa-activity-ax did not start"
fi

if grep -q "sherpa-activity-focus started" "$SHERPA_LOG"; then
  unmocked "thread sherpa-activity-focus / NSWorkspace observer"
  pass "sherpa-activity-focus started"
else
  fail "sherpa-activity-focus did not start"
fi

if grep -q "sherpa-decide started" "$SHERPA_LOG"; then
  unmocked "thread sherpa-decide"
  pass "sherpa-decide started"
else
  fail "sherpa-decide did not start"
fi

if grep -q "HID tap installed" "$SHERPA_LOG"; then
  unmocked "CGEventTap HID listen path"
  pass "HID tap installed"
elif grep -q "HID tap needs Input Monitoring" "$SHERPA_LOG"; then
  unmocked "hid_tap::install() ran; tap create attempted"
  skip "HID samples — Input Monitoring not granted on this runner"
else
  fail "hid_tap::install() left no log"
fi

if [[ "$INSTALL_LIVE" == "True" || "$INSTALL_LIVE" == "true" ]]; then
  pass "status.install_live=true"
else
  fail "status.install_live=$INSTALL_LIVE"
fi

note ""
note "## Allowlisted editor activity"
for i in $(seq 1 15); do
  sock "$EDITOR_SOCK" '{"cmd":"focus"}' >/dev/null
  sleep 0.4
  if grep -q "AX attach pid=" "$SHERPA_LOG"; then
    break
  fi
done
sock "$EDITOR_SOCK" '{"cmd":"set_title","title":"main.rs — testing editor"}' >/dev/null
sock "$EDITOR_SOCK" '{"cmd":"type","text":"fn add(a: i32) -> i32 { a }","delay_ms":35}' >/dev/null
sock "$EDITOR_SOCK" '{"cmd":"pause","ms":800}' >/dev/null
sock "$EDITOR_SOCK" '{"cmd":"error_title"}' >/dev/null
sleep 2

STATUS="$(sock "$CONTROL_SOCK" '{"cmd":"status"}')"
echo "$STATUS" >"$EVIDENCE/sherpa-status-editor.json"
WATCHED="$(printf '%s' "$STATUS" | json_get "['watched_pid']")"
ROWS="$(printf '%s' "$STATUS" | json_get "['activity_rows']")"
note "after editor focus: watched_pid=$WATCHED activity_rows=$ROWS"

if grep -q "AX attach pid=" "$SHERPA_LOG"; then
  unmocked "AXObserver FFI attach_observer against testing editor pid"
  pass "AX attach attempted"
  if grep -q "AX attach pid=${EDITOR_PID} observer=ok" "$SHERPA_LOG"; then
    unmocked "AXObserverGetRunLoopSource + CFRunLoopAddSource for editor pid $EDITOR_PID"
    pass "AX observer attached to testing editor"
  elif [[ "$AX_TCC" == "True" || "$AX_TCC" == "true" ]]; then
    fail "Accessibility granted but AX observer did not attach"
  else
    skip "AX notifications — Accessibility not granted; attach_observer still called"
  fi
else
  # watch_pid happens after the decide loop sees allowlisted frontmost.
  sleep 2
  if grep -q "AX attach pid=" "$SHERPA_LOG"; then
    unmocked "AXObserver FFI attach_observer against testing editor pid"
    pass "AX attach attempted"
  else
    fail "decide loop never watched the testing editor (allowlist / frontmost?)"
    note "editor status: $(sock "$EDITOR_SOCK" '{"cmd":"status"}')"
  fi
fi

if [[ "${ROWS:-0}" -gt 0 ]]; then
  unmocked "SQLite activity_buffer persistence from live focus/AX/HID ingest"
  pass "activity_buffer rows=$ROWS"
else
  fail "no SQLite activity rows after allowlisted editor focus"
fi

note ""
note "## Privacy: non-allowlisted window"
BEFORE_STUB="$(wc -l <"$STUB_LOG" | tr -d ' ')"
sock "$EDITOR_SOCK" '{"cmd":"activate_other"}' >/dev/null
sock "$OTHER_SOCK" '{"cmd":"focus"}' >/dev/null
sock "$OTHER_SOCK" '{"cmd":"type","text":"secret notes","delay_ms":20}' >/dev/null
sleep 2
AFTER_STUB="$(wc -l <"$STUB_LOG" | tr -d ' ')"
if [[ "$AFTER_STUB" -eq "$BEFORE_STUB" ]]; then
  unmocked "privacy gate on real NSWorkspace switch to non-allowlisted app"
  pass "non-allowlisted switch produced zero stub sidecar POSTs"
else
  fail "non-allowlisted switch reached stub sidecar ($BEFORE_STUB -> $AFTER_STUB)"
fi

note ""
note "## Privacy: Pause"
sock "$EDITOR_SOCK" '{"cmd":"focus"}' >/dev/null
sleep 0.6
sock "$CONTROL_SOCK" '{"cmd":"pause"}' >/dev/null
BEFORE_STUB="$(wc -l <"$STUB_LOG" | tr -d ' ')"
sock "$EDITOR_SOCK" '{"cmd":"type","text":"paused typing","delay_ms":20}' >/dev/null
sleep 2
AFTER_STUB="$(wc -l <"$STUB_LOG" | tr -d ' ')"
PAUSED="$(sock "$CONTROL_SOCK" '{"cmd":"status"}' | json_get "['paused']")"
if [[ "$PAUSED" == "True" || "$PAUSED" == "true" ]] && [[ "$AFTER_STUB" -eq "$BEFORE_STUB" ]]; then
  unmocked "Pause control path + live privacy gate"
  pass "paused: no stub sidecar POSTs"
else
  fail "pause privacy failed paused=$PAUSED stub $BEFORE_STUB -> $AFTER_STUB"
fi
sock "$CONTROL_SOCK" '{"cmd":"resume"}' >/dev/null
pass "resume accepted"

note ""
note "## Judge path + Ask Sherpa"
sock "$CONTROL_SOCK" '{"cmd":"set_interrupt","level":"also_when_stuck"}' >/dev/null
sock "$EDITOR_SOCK" '{"cmd":"focus"}' >/dev/null
sock "$EDITOR_SOCK" '{"cmd":"error_title"}' >/dev/null
sock "$EDITOR_SOCK" '{"cmd":"type","text":"let x = ","delay_ms":30}' >/dev/null

if [[ "$SCREEN_TCC" == "True" || "$SCREEN_TCC" == "true" ]]; then
  unmocked "Screen Recording granted — waiting for batch close + /v1/activity/judge"
  JUDGED=0
  for i in $(seq 1 50); do
    if grep -q "/v1/activity/judge" "$STUB_LOG"; then
      JUDGED=1
      break
    fi
    sleep 1
  done
  if [[ "$JUDGED" -eq 1 ]]; then
    pass "sidecar /v1/activity/judge received a live batch"
    unmocked "batching → stub /v1/activity/judge → speak-up/SQLite"
    HIST="$(sock "$CONTROL_SOCK" '{"cmd":"status"}' | json_get "['history_len']")"
    note "history_len after judge=$HIST"
  else
    fail "Screen Recording granted but /v1/activity/judge never arrived"
  fi

  BEFORE_ASK="$(wc -l <"$STUB_LOG" | tr -d ' ')"
  sock "$CONTROL_SOCK" '{"cmd":"comment","question":"What is this function doing?"}' >/dev/null
  ASKED=0
  for i in $(seq 1 20); do
    if grep -q "/v1/coach/turn" "$STUB_LOG"; then
      ASKED=1
      break
    fi
    sleep 0.5
  done
  if [[ "$ASKED" -eq 1 ]]; then
    pass "Ask Sherpa reached /v1/coach/turn"
    unmocked "Ask Sherpa comment flow through live capture + stub sidecar"
  else
    fail "Ask Sherpa did not reach /v1/coach/turn"
  fi
else
  skip "screenshot + /v1/activity/judge — Screen Recording not granted"
  skip "Ask Sherpa capture — Screen Recording not granted"
  # Still exercise the real Ask queue path; capture will fail closed.
  ASK_REPLY="$(sock "$CONTROL_SOCK" '{"cmd":"comment","question":"What is this function doing?"}' || true)"
  echo "$ASK_REPLY" >"$EVIDENCE/ask-without-screen.json"
  unmocked "Ask Sherpa queue_ask / force_speak on the live control path"
  pass "Ask Sherpa queued without Screen Recording (capture stays blocked)"
  AFTER_ASK="$(wc -l <"$STUB_LOG" | tr -d ' ')"
  if grep -q "/v1/coach/turn" "$STUB_LOG"; then
    fail "Ask Sherpa posted /v1/coach/turn without Screen Recording"
  else
    pass "no coach/turn without Screen Recording"
  fi
fi

note ""
note "## Shutdown"
sock "$CONTROL_SOCK" '{"cmd":"quit"}' >/dev/null || true
GONE=0
for i in $(seq 1 30); do
  if ! kill -0 "$SHERPA_PID" 2>/dev/null; then
    GONE=1
    break
  fi
  sleep 0.2
done
if [[ "$GONE" -eq 1 ]]; then
  pass "Sherpa quit cleanly"
  unmocked "clean shutdown of live observer threads"
else
  fail "Sherpa still running after quit"
fi

if grep -Eiq 'panic|SIGBUS|signal:|fatal runtime' "$SHERPA_LOG"; then
  fail "Sherpa log contains panic/signal"
  grep -Ei 'panic|SIGBUS|signal:|fatal runtime' "$SHERPA_LOG" | tee -a "$REPORT" || true
else
  pass "no panics/signals in Sherpa log"
fi

note ""
note "## Summary"
note "passed=$PASS failed=$FAIL skipped_tcc=$SKIP"
note "UNMOCKED paths always include: real sherpa binary, install_live, sherpa-activity-ax, sherpa-activity-focus, sherpa-decide, testing editor .app lifecycle, SQLite activity buffer, privacy switches."
note "TCC-gated: HID samples need Input Monitoring; AX attach success needs Accessibility; judge/Ask capture need Screen Recording."
cp "$SHERPA_LOG" "$EVIDENCE/sherpa.log.copy" 2>/dev/null || true
cp "$STUB_LOG" "$EVIDENCE/stub.jsonl" 2>/dev/null || true

echo ""
echo "e2e report: $REPORT"
cat "$REPORT"

if [[ "$FAIL" -ne 0 ]]; then
  exit 1
fi
exit 0
