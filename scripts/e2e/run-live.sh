#!/usr/bin/env bash
# Live-app E2E: real Sherpa binary + real testing editor + stub sidecar.
# SHERPA_TEST_MODE isolates tray / Keychain / SQLite / sidecar port.
# It does not skip install_live(), HID tap, observer threads, or sherpa-decide.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
# shellcheck source=scripts/e2e/lib.sh
source "$ROOT/scripts/e2e/lib.sh"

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
UNMOCKED_OK=()

note() { printf '%s\n' "$*" | tee -a "$REPORT"; }
pass() { PASS=$((PASS + 1)); note "PASS  $*"; }
fail() { FAIL=$((FAIL + 1)); note "FAIL  $*"; }
skip() { SKIP=$((SKIP + 1)); note "SKIP_TCC  $*"; }
unmocked() {
  UNMOCKED_OK+=("$*")
  note "UNMOCKED  $*"
}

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
  ps -M -p "$pid" 2>/dev/null || ps -p "$pid" -o pid,command
}

sherpa_status() {
  sock "$CONTROL_SOCK" '{"cmd":"status"}'
}

activate_bundle() {
  local bundle="$1" pid="${2:-}"
  osascript -e "tell application id \"$bundle\" to activate" >/dev/null 2>&1 || true
  open -b "$bundle" >/dev/null 2>&1 || true
  if [[ -n "$pid" ]]; then
    osascript -e "tell application \"System Events\" to set frontmost of (first process whose unix id is $pid) to true" >/dev/null 2>&1 || true
  fi
}

wait_editor_frontmost() {
  local i status front
  for i in $(seq 1 25); do
    activate_bundle "com.zgotsch.sherpa.testing-editor" "${EDITOR_PID:-}"
    sock "$EDITOR_SOCK" '{"cmd":"focus"}' >/dev/null || true
    status="$(sock "$EDITOR_SOCK" '{"cmd":"status"}' || true)"
    front="$(printf '%s' "$status" | json_get "['frontmost']" 2>/dev/null || true)"
    if truthy "$front"; then
      return 0
    fi
    sleep 0.3
  done
  echo "e2e: testing editor never became frontmost: ${status:-none}" >&2
  return 1
}

cg_portrait_frame() {
  local helper="$ROOT/dist/e2e/cg-portrait-frame"
  local i frame
  if [[ ! -x "$helper" ]]; then
    echo "e2e: cg-portrait-frame helper missing" >&2
    return 1
  fi
  for i in $(seq 1 12); do
    frame="$("$helper" "$SHERPA_PID" 2>/dev/null || true)"
    if [[ -n "$frame" ]]; then
      printf '%s\n' "$frame"
      return 0
    fi
    sleep 0.15
  done
  "$helper" "$SHERPA_PID"
}

hid_type() {
  local text="$1"
  local helper="$ROOT/dist/e2e/hid-type"
  if [[ -x "$helper" ]] && "$helper" "$text"; then
    return 0
  fi
  # System Events keystroke is the hosted-runner fallback when the helper lacks AX.
  local escaped
  escaped="$(python3 -c 'import json,sys; print(json.dumps(sys.argv[1]))' "$text")"
  if osascript -e "tell application \"System Events\" to keystroke $escaped" >/dev/null 2>&1; then
    return 0
  fi
  echo "e2e: could not post HID key events for: $text" >&2
  return 1
}

wait_other_frontmost() {
  local i status front
  for i in $(seq 1 25); do
    activate_bundle "com.zgotsch.sherpa.testing-other" "${OTHER_PID:-}"
    sock "$OTHER_SOCK" '{"cmd":"focus"}' >/dev/null || true
    status="$(sock "$OTHER_SOCK" '{"cmd":"status"}' || true)"
    front="$(printf '%s' "$status" | json_get "['frontmost']" 2>/dev/null || true)"
    if truthy "$front"; then
      return 0
    fi
    sleep 0.3
  done
  echo "e2e: other window never became frontmost: ${status:-none}" >&2
  return 1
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

# Prove the stub actually records POSTs before any privacy assertion uses the log.
BEFORE_PROBE="$(stub_line_count "$STUB_LOG")"
curl -fsS "http://127.0.0.1:${PORT}/v1/activity/judge" \
  -H "Content-Type: application/json" \
  -d '{"image_data_url":"data:image/png;base64,aaa","batch_timeline":"e2e probe","openai_api_key":"e2e"}' \
  >/dev/null
AFTER_PROBE="$(stub_line_count "$STUB_LOG")"
if [[ "$AFTER_PROBE" -gt "$BEFORE_PROBE" ]] && grep -q "/v1/activity/judge" "$STUB_LOG"; then
  pass "stub log records a direct /v1/activity/judge probe"
  unmocked "stub sidecar request log"
else
  fail "stub log stayed empty after a direct judge probe"
  exit 1
fi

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
export SHERPA_DEBUG=1
"$SHERPA_BIN" >"$SHERPA_LOG" 2>&1 &
SHERPA_PID=$!
record_pid "$SHERPA_PID"

if ! wait_sock "$CONTROL_SOCK" "sherpa control"; then
  fail "Sherpa control socket never came up"
  echo "----- sherpa.log -----" >&2
  cat "$SHERPA_LOG" >&2 || true
  exit 1
fi

sleep 1.5
if ! kill -0 "$SHERPA_PID" 2>/dev/null; then
  fail "Sherpa exited during launch"
  cat "$SHERPA_LOG" >&2 || true
  exit 1
fi
pass "Sherpa launched pid $SHERPA_PID without crash"
unmocked "real Sherpa binary pid $SHERPA_PID"

note ""
note "## Live titlebar inset"
TITLEBAR_STATUS=""
INSET=""
TITLE_X=""
for i in $(seq 1 40); do
  TITLEBAR_STATUS="$(sherpa_status || true)"
  INSET="$(printf '%s' "$TITLEBAR_STATUS" | json_get "['inset']" 2>/dev/null || true)"
  TITLE_X="$(printf '%s' "$TITLEBAR_STATUS" | json_get "['title_x']" 2>/dev/null || true)"
  if [[ "$INSET" != "None" && "$INSET" != "null" && -n "$INSET" ]]; then
    break
  fi
  sleep 0.15
done
echo "$TITLEBAR_STATUS" >"$EVIDENCE/sherpa-status-titlebar.json"
note "inset=$INSET title_x=$TITLE_X"
if python3 -c 'import sys; inset=float(sys.argv[1]); title=float(sys.argv[2]); raise SystemExit(0 if inset > 0 and title >= inset + 12 else 1)' "$INSET" "$TITLE_X"; then
  pass "live title_x=$TITLE_X clears ChromeInsets.leading=$INSET by 12pt"
  unmocked "live macOS ChromeInsets.leading + title x"
else
  fail "live titlebar inset check failed: inset=$INSET title_x=$TITLE_X (need inset > 0 and title_x >= inset + 12)"
fi

note ""
note "## History expand/collapse"
sock "$CONTROL_SOCK" '{"cmd":"show"}' >/dev/null || true
SEED="$(sock "$CONTROL_SOCK" '{"cmd":"seed_history"}' || true)"
echo "$SEED" >"$EVIDENCE/history-seed.json"
sleep 0.4
COLLAPSED="$(sherpa_status)"
echo "$COLLAPSED" >"$EVIDENCE/sherpa-status-history-collapsed.json"
COLLAPSED_LABEL="$(printf '%s' "$COLLAPSED" | json_get "['history_toggle']")"
COLLAPSED_OPEN="$(printf '%s' "$COLLAPSED" | json_get "['history_expanded']")"
if [[ "$COLLAPSED_LABEL" == "2 earlier" ]] && ! truthy "$COLLAPSED_OPEN"; then
  pass "history starts collapsed as '$COLLAPSED_LABEL'"
else
  fail "history collapsed state was toggle='$COLLAPSED_LABEL' expanded=$COLLAPSED_OPEN"
fi
EXPAND="$(sock "$CONTROL_SOCK" '{"cmd":"toggle_history"}' || true)"
echo "$EXPAND" >"$EVIDENCE/history-expand.json"
sleep 0.4
EXPANDED="$(sherpa_status)"
echo "$EXPANDED" >"$EVIDENCE/sherpa-status-history-expanded.json"
EXPANDED_LABEL="$(printf '%s' "$EXPANDED" | json_get "['history_toggle']")"
EXPANDED_OPEN="$(printf '%s' "$EXPANDED" | json_get "['history_expanded']")"
if [[ "$EXPANDED_LABEL" == "Show less" ]] && truthy "$EXPANDED_OPEN"; then
  pass "history toggle expanded to '$EXPANDED_LABEL'"
else
  fail "history expand state was toggle='$EXPANDED_LABEL' expanded=$EXPANDED_OPEN"
fi
COLLAPSE="$(sock "$CONTROL_SOCK" '{"cmd":"toggle_history"}' || true)"
echo "$COLLAPSE" >"$EVIDENCE/history-collapse.json"
sleep 0.4
RECOLLAPSED="$(sherpa_status)"
echo "$RECOLLAPSED" >"$EVIDENCE/sherpa-status-history-recollapsed.json"
RECOLLAPSED_LABEL="$(printf '%s' "$RECOLLAPSED" | json_get "['history_toggle']")"
RECOLLAPSED_OPEN="$(printf '%s' "$RECOLLAPSED" | json_get "['history_expanded']")"
if [[ "$RECOLLAPSED_LABEL" == "2 earlier" ]] && ! truthy "$RECOLLAPSED_OPEN"; then
  pass "history toggle collapsed back to '$RECOLLAPSED_LABEL'"
  unmocked "history disclosure collapsed -> expanded -> collapsed"
else
  fail "history recollapse state was toggle='$RECOLLAPSED_LABEL' expanded=$RECOLLAPSED_OPEN"
fi

# Keep Sherpa from remaining the focused app so the testing editor can become frontmost.
sock "$CONTROL_SOCK" '{"cmd":"hide"}' >/dev/null || true

STATUS="$(sherpa_status)"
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

note ""
note "## OS hook banner, Debug gates, live retry"
for i in $(seq 1 25); do
  STATUS="$(sherpa_status)"
  HOOK_GATES_WAIT="$(printf '%s' "$STATUS" | json_get "['debug']['gates']")"
  HID_TAP_WAIT="$(printf '%s' "$STATUS" | json_get "['hid_tap']")"
  # Wait until Debug gates agree with the live tap. A stale published snapshot
  # used to keep hid_tap_off after the portrait banner had already cleared.
  if truthy "$HID_TAP_WAIT" && [[ "$HOOK_GATES_WAIT" != *"hid_tap_off"* ]]; then
    break
  fi
  if ! truthy "$HID_TAP_WAIT" && [[ "$HOOK_GATES_WAIT" == *"hid_tap_off"* ]]; then
    break
  fi
  sleep 0.2
done
HID_TAP_LIVE="$(printf '%s' "$STATUS" | json_get "['hid_tap']")"
HID_GRANTED="$(printf '%s' "$STATUS" | json_get "['tcc']['input_monitoring_granted']")"
HOOK_BANNER="$(printf '%s' "$STATUS" | json_get "['hooks']['banner']")"
HOOK_GATES="$(printf '%s' "$STATUS" | json_get "['debug']['gates']")"
note "hid_tap=$HID_TAP_LIVE granted=$HID_GRANTED banner=$HOOK_BANNER gates=$HOOK_GATES"

if truthy "$HID_GRANTED" && ! truthy "$HID_TAP_LIVE"; then
  note "Input Monitoring granted but tap inactive — waiting for live retry"
  sleep 2
  STATUS="$(sherpa_status)"
  HID_TAP_LIVE="$(printf '%s' "$STATUS" | json_get "['hid_tap']")"
  HOOK_BANNER="$(printf '%s' "$STATUS" | json_get "['hooks']['banner']")"
  HOOK_GATES="$(printf '%s' "$STATUS" | json_get "['debug']['gates']")"
  if truthy "$HID_TAP_LIVE"; then
    pass "HID tap installed after live retry without restart"
    unmocked "hid_tap::retry_if_needed on the UI run loop after Input Monitoring grant"
  else
    fail "Input Monitoring granted but hid_tap stayed inactive after retry wait"
  fi
fi

set +e
python3 - "$STATUS" <<'PY' | tee -a "$REPORT"
import json, sys
status = json.loads(sys.argv[1])
hooks = status.get("hooks") or {}
gates = (status.get("debug") or {}).get("gates") or []
hid = bool(status.get("hid_tap"))
ax = bool((status.get("tcc") or {}).get("accessibility"))
screen = bool((status.get("tcc") or {}).get("screen_recording"))
banner = hooks.get("banner")
hid_dead = bool(hooks.get("hid_dead"))
ax_dead = bool(hooks.get("ax_dead"))
fail = 0

def ok(msg):
    print(f"PASS  {msg}")

def bad(msg):
    global fail
    fail = 1
    print(f"FAIL  {msg}")

if hid_dead != (not hid):
    bad(f"hooks.hid_dead={hid_dead} disagrees with hid_tap={hid}")
else:
    ok(f"live hid_tap::tap_active()={hid} matches hooks.hid_dead")

if hid:
    if "hid_tap_off" in gates:
        bad(f"debug gates still show hid_tap_off while tap is active: {gates}")
    else:
        ok("debug gate hid_tap_off cleared while HID tap is active")
    if banner in ("input_missing", "input_mismatch", "combined") and screen:
        bad(f"portrait banner {banner} stayed up while HID tap is active")
    else:
        ok("portrait HID banner cleared while HID tap is active")
else:
    if "hid_tap_off" not in gates:
        bad(f"debug gates missing hid_tap_off while tap inactive: {gates}")
    else:
        ok("debug gate hid_tap_off explains inactive HID tap")
    if screen:
        if banner not in ("input_missing", "input_mismatch", "combined"):
            bad(f"portrait banner {banner!r} missing while HID tap inactive")
        else:
            ok(f"portrait banner {banner} surfaced while HID tap inactive")
    else:
        if banner not in ("screen_missing", "screen_mismatch"):
            bad(f"Screen Recording blocked but hooks.banner={banner!r}")
        else:
            ok(f"Screen Recording banner {banner} keeps priority over HID")

if ax:
    if ax_dead and int(hooks.get("watched_pid") or 0) > 0:
        # Observer may still be attaching; gate must explain a dead observer.
        if "ax_off" not in gates:
            bad(f"Accessibility trusted but observer dead without ax_off: {gates}")
        else:
            ok("debug gate ax_off explains Accessibility observer attach failure")
    elif not ax_dead:
        if "ax_off" in gates:
            bad(f"debug gates still show ax_off while Accessibility is live: {gates}")
        else:
            ok("debug gate ax_off cleared while Accessibility is live")
        if screen and hid and banner in ("accessibility_missing", "accessibility_mismatch", "combined"):
            bad(f"portrait banner {banner} stayed up while Accessibility is live")
        elif screen and hid:
            ok("portrait Accessibility banner cleared while Accessibility is live")
else:
    if "ax_off" not in gates:
        bad(f"debug gates missing ax_off while Accessibility is off: {gates}")
    else:
        ok("debug gate ax_off explains Accessibility off")
    if screen and hid:
        if banner not in ("accessibility_missing", "accessibility_mismatch"):
            bad(f"portrait banner {banner!r} missing while Accessibility is off")
        else:
            ok(f"portrait banner {banner} surfaced while Accessibility is off")

print(f"UNMOCKED  live HookHealth from hid_tap::tap_active / AX trust (banner={banner} gates={gates})")
sys.exit(fail)
PY
HOOK_RC=${PIPESTATUS[0]}
set -e
if [[ "$HOOK_RC" -eq 0 ]]; then
  unmocked "portrait banner and Debug gates follow live hid_tap / Accessibility state"
else
  fail "live hook banner / Debug gates did not match hid_tap / Accessibility"
fi

note ""
note "## Live hook banner layout"
# History checks hide the portrait. Layout only updates while the window is shown.
sock "$CONTROL_SOCK" '{"cmd":"show"}' >/dev/null || true
for i in $(seq 1 40); do
  VISIBLE_NOW="$(sherpa_status | json_get "['visible']" 2>/dev/null || true)"
  if truthy "$VISIBLE_NOW"; then
    break
  fi
  sleep 0.1
done
wait_layout_status() {
  local dest="$1" want="$2" i status tmp
  tmp="$(mktemp)"
  for i in $(seq 1 80); do
    status="$(sherpa_status || true)"
    printf '%s' "$status" >"$tmp"
    if python3 - "$tmp" "$want" <<'PY'
import json, sys
raw = open(sys.argv[1]).read().strip()
if not raw:
    raise SystemExit(1)
d = json.loads(raw)
lay = d.get("layout") or {}
hooks = d.get("hooks") or {}
want = sys.argv[2]
ready = bool(lay.get("titlebar") and lay.get("place"))
banner = hooks.get("banner")
visible = bool(lay.get("banner_visible"))
if want == "blocked":
    ready = ready and bool(banner) and visible and bool(lay.get("banner"))
elif want == "healthy":
    ready = ready and (not banner) and (not visible)
raise SystemExit(0 if ready else 1)
PY
    then
      printf '%s' "$status" >"$dest"
      rm -f "$tmp"
      return 0
    fi
    sleep 0.1
  done
  printf '%s' "${status:-}" >"$dest"
  rm -f "$tmp"
  return 1
}

assert_layout() {
  local status_file="$1" mode="$2" healthy_place_y="${3:-}"
  python3 - "$status_file" "$mode" "$healthy_place_y" <<'PY'
import json, sys
status = json.loads(open(sys.argv[1]).read())
mode = sys.argv[2]
healthy_place_y = sys.argv[3]
layout = status.get("layout") or {}
hooks = status.get("hooks") or {}
banner_kind = hooks.get("banner")
titlebar = layout.get("titlebar") or {}
place = layout.get("place") or {}
banner = layout.get("banner")
visible = bool(layout.get("banner_visible"))
inset_leading = float(layout.get("inset_leading") or 0)
inset_height = float(layout.get("inset_height") or 0)
fail = 0

def ok(msg):
    print(f"PASS  {msg}")

def bad(msg):
    global fail
    fail = 1
    print(f"FAIL  {msg}")

if not titlebar or not place:
    bad(f"live layout missing titlebar/place: {layout}")
    sys.exit(1)

tb_y = float(titlebar["y"]); tb_h = float(titlebar["h"]); tb_w = float(titlebar["w"])
pl_y = float(place["y"]); pl_w = float(place["w"])
print(f"layout mode={mode} titlebar={titlebar} banner={banner} place={place} visible={visible} inset_leading={inset_leading} inset_height={inset_height} hooks.banner={banner_kind} hid_tap={status.get('hid_tap')}")

if inset_height > 0 and abs(tb_h - inset_height) > 1.5 and tb_h < 37:
    bad(f"titlebar height {tb_h} does not cover ChromeInsets.height={inset_height}")
else:
    ok(f"titlebar sits in the app-drawn band h={tb_h} inset_height={inset_height}")

if mode == "blocked":
    if not banner_kind:
        bad("blocked layout check ran without hooks.banner")
    if not visible or not banner:
        bad(f"hooks.banner={banner_kind} but live layout has no banner rect")
        sys.exit(1)
    b_x = float(banner["x"]); b_y = float(banner["y"]); b_w = float(banner["w"]); b_h = float(banner["h"])
    if b_h <= 0:
        bad(f"blocked banner height is {b_h}, expected real layout space")
    else:
        ok(f"blocked banner takes layout height {b_h}")
    if abs(b_y - (tb_y + tb_h)) > 1.5:
        bad(f"banner y={b_y} is not directly under titlebar bottom {tb_y + tb_h}")
    else:
        ok(f"banner y={b_y} sits directly under titlebar bottom {tb_y + tb_h}")
    if abs(pl_y - (b_y + b_h)) > 1.5:
        bad(f"place y={pl_y} is not directly below banner bottom {b_y + b_h}")
    else:
        ok(f"place y={pl_y} is pushed down by banner height {b_h}")
    if healthy_place_y:
        delta = pl_y - float(healthy_place_y)
        if abs(delta - b_h) > 1.5:
            bad(f"place shifted by {delta}, expected banner height {b_h} from healthy y={healthy_place_y}")
        else:
            ok(f"place shifted down by banner height {b_h} from healthy y={healthy_place_y}")
    if abs(b_w - tb_w) > 1.5 or abs(b_x) > 1.5:
        bad(f"banner is not full width: x={b_x} w={b_w} titlebar_w={tb_w}")
    else:
        ok(f"banner is full width w={b_w}")
    if inset_leading > 0 and b_y + 0.75 < inset_height:
        bad(f"banner y={b_y} does not clear titlebar/traffic-light band inset_height={inset_height}")
    else:
        ok("banner clears the titlebar band and traffic lights")
    if status.get("hid_tap"):
        bad("blocked layout still reports hid_tap active")
    else:
        ok("HookHealth sees the disabled HID tap")
else:
    if banner_kind or visible or banner:
        bad(f"healthy hooks still show banner layout visible={visible} banner={banner} kind={banner_kind}")
    else:
        ok("healthy hooks hide the banner")
    if abs(pl_y - (tb_y + tb_h)) > 1.5:
        bad(f"healthy place y={pl_y} is not directly under titlebar bottom {tb_y + tb_h}")
    else:
        ok(f"healthy place y={pl_y} sits directly under titlebar with zero banner height")
    if healthy_place_y and abs(pl_y - float(healthy_place_y)) > 1.5:
        bad(f"place y={pl_y} did not return to healthy y={healthy_place_y}")
    elif healthy_place_y:
        ok(f"place moved back up to healthy y={healthy_place_y}")
    if abs(pl_w - tb_w) > 1.5:
        bad(f"place width {pl_w} != titlebar width {tb_w}")

print(f"UNMOCKED  live portrait layout titlebar/banner/place from on_layout (mode={mode} banner={banner_kind} visible={visible})")
sys.exit(fail)
PY
}

HEALTHY_BEFORE="$EVIDENCE/sherpa-status-layout-healthy-before.json"
BLOCKED_LAYOUT="$EVIDENCE/sherpa-status-layout-blocked.json"
HEALTHY_AFTER="$EVIDENCE/sherpa-status-layout-healthy-after.json"
BLOCKED_SEEN=0

if wait_layout_status "$HEALTHY_BEFORE" healthy; then
  HEALTHY_PLACE_Y="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["layout"]["place"]["y"])' "$HEALTHY_BEFORE")"
  set +e
  assert_layout "$HEALTHY_BEFORE" healthy | tee -a "$REPORT"
  HEALTHY_RC=${PIPESTATUS[0]}
  set -e
  if [[ "$HEALTHY_RC" -ne 0 ]]; then
    fail "healthy portrait layout before drop did not collapse the banner"
  fi
else
  HEALTHY_PLACE_Y=""
  note "hooks were already blocked at layout start; drop is still required to prove restore"
fi

DROP_REPLY="$(sock "$CONTROL_SOCK" '{"cmd":"drop_hid_tap"}' || true)"
note "drop_hid_tap reply=$DROP_REPLY"
if wait_layout_status "$BLOCKED_LAYOUT" blocked; then
  BLOCKED_SEEN=1
  set +e
  assert_layout "$BLOCKED_LAYOUT" blocked "$HEALTHY_PLACE_Y" | tee -a "$REPORT"
  BLOCKED_RC=${PIPESTATUS[0]}
  set -e
  if [[ "$BLOCKED_RC" -eq 0 ]]; then
    pass "blocked HID tap pushed portrait content down by the live banner height"
    unmocked "disabled live HID tap drove HookHealth banner and on_layout push-down"
  else
    fail "blocked portrait layout did not sit under the titlebar and push place down"
  fi
else
  fail "blocked hook banner layout was never observed after disabling the live HID tap"
  python3 - "$BLOCKED_LAYOUT" <<'PY' | tee -a "$REPORT"
import json, sys
raw = open(sys.argv[1]).read().strip()
print(f"blocked wait last status: {raw[:2000]}")
if raw:
    d = json.loads(raw)
    print(f"blocked wait hid_tap={d.get('hid_tap')} hooks={d.get('hooks')} layout={d.get('layout')}")
PY
  if grep -q "portrait hook banner" "$SHERPA_LOG"; then
    note "Sherpa log painted a hook banner during the blocked wait"
  else
    note "Sherpa log never painted a hook banner during the blocked wait"
  fi
fi

if [[ "$BLOCKED_SEEN" -ne 1 ]]; then
  fail "live E2E never entered a blocked-hook layout state"
fi

note "releasing production HID retry to restore the tap"
sock "$CONTROL_SOCK" '{"cmd":"release_hook_retry"}' >/dev/null || true
RESTORED=0
for i in $(seq 1 40); do
  STATUS="$(sherpa_status || true)"
  HID_NOW="$(printf '%s' "$STATUS" | json_get "['hid_tap']")"
  BANNER_NOW="$(printf '%s' "$STATUS" | json_get "['hooks']['banner']")"
  if truthy "$HID_NOW" && [[ "$BANNER_NOW" == "None" || "$BANNER_NOW" == "null" || -z "$BANNER_NOW" ]]; then
    RESTORED=1
    break
  fi
  sleep 0.1
done
if [[ "$RESTORED" -eq 1 ]] && wait_layout_status "$HEALTHY_AFTER" healthy; then
  set +e
  assert_layout "$HEALTHY_AFTER" healthy "$HEALTHY_PLACE_Y" | tee -a "$REPORT"
  RESTORE_RC=${PIPESTATUS[0]}
  set -e
  if [[ "$RESTORE_RC" -eq 0 ]]; then
    pass "production retry restored the HID tap and the banner cleared"
    unmocked "hid_tap::retry_if_needed restored the tap; banner height returned to zero"
  else
    fail "HID tap restored but banner layout did not clear"
  fi
else
  fail "production retry did not restore the HID tap and clear the banner"
fi
sock "$CONTROL_SOCK" '{"cmd":"hide"}' >/dev/null || true

if truthy "$INSTALL_LIVE"; then
  pass "status.install_live=true"
else
  fail "status.install_live=$INSTALL_LIVE"
fi

note ""
note "## Allowlisted editor activity"
if ! wait_editor_frontmost; then
  fail "testing editor did not become the focused app"
fi
for i in $(seq 1 20); do
  wait_editor_frontmost || true
  sleep 0.4
  if grep -q "AX attach pid=" "$SHERPA_LOG"; then
    break
  fi
done
sock "$EDITOR_SOCK" '{"cmd":"set_title","title":"main.rs — testing editor"}' >/dev/null
sleep 1.2
STATUS_BEFORE_TYPE="$(sherpa_status)"
DEBUG_INCOMING_BEFORE="$(printf '%s' "$STATUS_BEFORE_TYPE" | json_get "['debug']['incoming_events']")"
note "debug incoming before typing=$DEBUG_INCOMING_BEFORE"
# Idle polls must not climb the count while the editor stays focused.
sleep 1.2
STATUS_IDLE="$(sherpa_status)"
DEBUG_INCOMING_IDLE="$(printf '%s' "$STATUS_IDLE" | json_get "['debug']['incoming_events']")"
note "debug incoming after idle polls=$DEBUG_INCOMING_IDLE"
if [[ "${DEBUG_INCOMING_IDLE:-0}" -eq "${DEBUG_INCOMING_BEFORE:-0}" ]]; then
  pass "debug incoming stayed $DEBUG_INCOMING_IDLE across identical focus polls"
elif truthy "$AX_TCC"; then
  note "debug incoming moved during idle $DEBUG_INCOMING_BEFORE -> $DEBUG_INCOMING_IDLE (AX observer may have delivered a title event)"
else
  fail "debug incoming climbed during idle polls before=$DEBUG_INCOMING_BEFORE after=$DEBUG_INCOMING_IDLE"
fi
sock "$EDITOR_SOCK" '{"cmd":"type","text":"fn add(a: i32) -> i32 { a }","delay_ms":35}' >/dev/null
hid_type "fn add" || fail "allowlisted HID typing failed"
sock "$EDITOR_SOCK" '{"cmd":"pause","ms":800}' >/dev/null
sock "$EDITOR_SOCK" '{"cmd":"afk","ms":1500}' >/dev/null
pass "AFK cadence exercised on the testing editor"
unmocked "testing editor AFK cadence"
sock "$EDITOR_SOCK" '{"cmd":"error_title"}' >/dev/null
sleep 2

STATUS="$(sherpa_status)"
echo "$STATUS" >"$EVIDENCE/sherpa-status-editor.json"
WATCHED="$(printf '%s' "$STATUS" | json_get "['watched_pid']")"
ROWS="$(printf '%s' "$STATUS" | json_get "['activity_rows']")"
note "after editor focus: watched_pid=$WATCHED activity_rows=$ROWS"
if [[ "$WATCHED" == "$EDITOR_PID" ]]; then
  pass "watched_pid=$WATCHED matches testing editor pid"
  unmocked "decide loop watched testing editor pid $EDITOR_PID"
else
  fail "watched_pid=$WATCHED expected testing editor pid $EDITOR_PID"
fi

if grep -q "AX attach pid=" "$SHERPA_LOG"; then
  unmocked "AXObserver FFI attach_observer against testing editor pid"
  pass "AX attach attempted"
  if grep -q "AX attach pid=${EDITOR_PID} observer=ok" "$SHERPA_LOG"; then
    unmocked "AXObserverGetRunLoopSource + CFRunLoopAddSource for editor pid $EDITOR_PID"
    pass "AX observer attached to testing editor"
  elif truthy "$AX_TCC"; then
    fail "Accessibility granted but AX observer did not attach"
  else
    skip "AX notifications — Accessibility not granted; attach_observer still called"
  fi
else
  sleep 2
  if grep -q "AX attach pid=" "$SHERPA_LOG"; then
    unmocked "AXObserver FFI attach_observer against testing editor pid"
    pass "AX attach attempted"
  else
    fail "decide loop never watched the testing editor (allowlist / frontmost?)"
    note "editor status: $(sock "$EDITOR_SOCK" '{"cmd":"status"}')"
    note "sherpa log tail:"
    tail -n 40 "$SHERPA_LOG" | tee -a "$REPORT" || true
  fi
fi

if [[ "${ROWS:-0}" -gt 0 ]] && activity_has_allowlisted_editor "$STATUS" && activity_has_hid_keys "$STATUS"; then
  unmocked "SQLite activity_buffer persistence from live allowlisted focus/AX/HID ingest"
  pass "positive control: allowlisted HID rows recorded before switch rows=$ROWS"
else
  fail "no allowlisted SQLite HID rows after testing editor focus"
  note "activity after allowlisted focus: $STATUS"
fi

note ""
note "## Portrait frame survives raise, show, and Settings corner"
sock "$CONTROL_SOCK" '{"cmd":"show"}' >/dev/null || true
sleep 0.5
START_FRAME=""
for i in $(seq 1 20); do
  START_FRAME="$(cg_portrait_frame || true)"
  if [[ -n "$START_FRAME" ]]; then
    break
  fi
  sleep 0.15
done
echo "$START_FRAME" >"$EVIDENCE/portrait-frame-startup.json"
note "startup CG frame: ${START_FRAME:-missing}"
if [[ -z "$START_FRAME" ]]; then
  fail "CoreGraphics portrait frame missing after show"
else
  unmocked "CoreGraphics window list frame for live Sherpa portrait pid $SHERPA_PID"
  pass "recorded startup portrait CG frame"
fi

NUDGE="$(sock "$CONTROL_SOCK" '{"cmd":"nudge_portrait","dx":-180,"dy":140}' || true)"
echo "$NUDGE" >"$EVIDENCE/portrait-nudge.json"
sleep 0.4
MOVED_FRAME="$(cg_portrait_frame || true)"
echo "$MOVED_FRAME" >"$EVIDENCE/portrait-frame-moved.json"
note "moved CG frame: ${MOVED_FRAME:-missing}"
if [[ -n "$START_FRAME" && -n "$MOVED_FRAME" ]] && frames_origin_moved "$START_FRAME" "$MOVED_FRAME" 40; then
  pass "portrait moved away from the startup corner"
  unmocked "AppKit origin nudge of the live portrait (Rune place() left uncleared, same as a drag)"
else
  fail "portrait did not move away from startup frame start=${START_FRAME:-none} moved=${MOVED_FRAME:-none} nudge=$NUDGE"
fi

FOCUS_STEAL=0
for cycle in 1 2 3; do
  wait_editor_frontmost || fail "testing editor did not focus before raise cycle $cycle"
  sleep 0.5
  wait_other_frontmost || fail "non-allowlisted window did not focus in raise cycle $cycle"
  sleep 0.6
  wait_editor_frontmost || fail "testing editor did not regain focus in raise cycle $cycle"
  sleep 0.8
  EDITOR_AFTER="$(sock "$EDITOR_SOCK" '{"cmd":"status"}' || true)"
  EDITOR_FRONT="$(printf '%s' "$EDITOR_AFTER" | json_get "['frontmost']" 2>/dev/null || true)"
  if ! truthy "$EDITOR_FRONT"; then
    FOCUS_STEAL=1
    fail "raise cycle $cycle stole keyboard focus from the testing editor"
  fi
done
AFTER_RAISE="$(cg_portrait_frame || true)"
echo "$AFTER_RAISE" >"$EVIDENCE/portrait-frame-after-raise.json"
note "after raise cycles CG frame: ${AFTER_RAISE:-missing}"
if [[ -n "$MOVED_FRAME" && -n "$AFTER_RAISE" ]] && frames_match "$MOVED_FRAME" "$AFTER_RAISE"; then
  pass "portrait CG frame stayed put across raise_without_focus cycles"
  unmocked "raise_without_focus kept the dragged CoreGraphics origin and size"
else
  fail "portrait snapped back after editor refocus moved=${MOVED_FRAME:-none} after=${AFTER_RAISE:-none}"
fi
if [[ "$FOCUS_STEAL" -eq 0 ]]; then
  pass "portrait raise left keyboard focus in the testing editor"
  unmocked "orderFrontRegardless raise without activating Sherpa"
fi

sock "$CONTROL_SOCK" '{"cmd":"hide"}' >/dev/null || true
sleep 0.4
sock "$CONTROL_SOCK" '{"cmd":"show"}' >/dev/null || true
sleep 0.6
AFTER_SHOW="$(cg_portrait_frame || true)"
echo "$AFTER_SHOW" >"$EVIDENCE/portrait-frame-after-show.json"
note "after hide/show CG frame: ${AFTER_SHOW:-missing}"
if [[ -n "$MOVED_FRAME" && -n "$AFTER_SHOW" ]] && frames_match "$MOVED_FRAME" "$AFTER_SHOW"; then
  pass "tray/show preserved the moved portrait position"
  unmocked "Rune show() after hide kept the dragged CoreGraphics frame"
else
  fail "show snapped the portrait back moved=${MOVED_FRAME:-none} after_show=${AFTER_SHOW:-none}"
fi

AOT="$(sock "$CONTROL_SOCK" '{"cmd":"toggle_always_on_top"}' || true)"
echo "$AOT" >"$EVIDENCE/portrait-toggle-always-on-top.json"
sleep 0.5
AFTER_AOT="$(cg_portrait_frame || true)"
echo "$AFTER_AOT" >"$EVIDENCE/portrait-frame-after-always-on-top.json"
note "always-on-top reply: ${AOT:-missing}"
note "after Always on top CG frame: ${AFTER_AOT:-missing}"
AOT_ON="$(printf '%s' "$AOT" | json_get "['always_on_top']" 2>/dev/null || true)"
if truthy "$AOT_ON"; then
  pass "Settings Always on top toggled on"
else
  fail "Always on top did not toggle on reply=${AOT:-none}"
fi
if [[ -z "$AFTER_AOT" ]]; then
  fail "CoreGraphics portrait frame missing after Always on top"
elif [[ -n "$MOVED_FRAME" ]] && frames_match "$MOVED_FRAME" "$AFTER_AOT"; then
  pass "Always on top preserved the moved portrait position"
  unmocked "Settings Always on top kept the dragged CoreGraphics origin and size"
else
  fail "Always on top snapped the portrait moved=${MOVED_FRAME:-none} after=${AFTER_AOT:-none} reply=$AOT"
fi

CORNER="$(sock "$CONTROL_SOCK" '{"cmd":"set_window_position","position":"top_left"}' || true)"
echo "$CORNER" >"$EVIDENCE/portrait-set-corner.json"
sleep 0.8
AFTER_CORNER="$(cg_portrait_frame || true)"
echo "$AFTER_CORNER" >"$EVIDENCE/portrait-frame-after-corner.json"
note "after Settings top_left CG frame: ${AFTER_CORNER:-missing}"
if [[ -z "$AFTER_CORNER" ]]; then
  fail "CoreGraphics portrait frame missing after Settings top_left"
elif [[ -n "$MOVED_FRAME" ]] && frames_origin_moved "$MOVED_FRAME" "$AFTER_CORNER" 40; then
  pass "Settings Window position top_left moved the portrait"
  unmocked "Settings corner change still places the live portrait"
else
  fail "Settings corner change did not move the portrait moved=${MOVED_FRAME:-none} corner=${AFTER_CORNER:-none} reply=$CORNER"
fi
wait_editor_frontmost || true

note ""
note "## Debug pipeline (live runtime snapshot)"
DEBUG_ENABLED="$(printf '%s' "$STATUS" | json_get "['debug_enabled']")"
DEBUG_INCOMING="$(printf '%s' "$STATUS" | json_get "['debug']['incoming_events']")"
DEBUG_ALLOW="$(printf '%s' "$STATUS" | json_get "['debug']['allowlisted']")"
DEBUG_APP="$(printf '%s' "$STATUS" | json_get "['debug']['focused_app']")"
DEBUG_BATCH="$(printf '%s' "$STATUS" | json_get "['debug']['batch_events']")"
DEBUG_INTERRUPT="$(printf '%s' "$STATUS" | json_get "['debug']['interrupt']")"
note "debug_enabled=$DEBUG_ENABLED incoming=$DEBUG_INCOMING batch=$DEBUG_BATCH allowlisted=$DEBUG_ALLOW app=$DEBUG_APP interrupt=$DEBUG_INTERRUPT"
if truthy "$DEBUG_ENABLED"; then
  pass "SHERPA_DEBUG enabled the live debug snapshot"
else
  fail "debug_enabled=$DEBUG_ENABLED (need SHERPA_DEBUG=1)"
fi
if truthy "$DEBUG_ALLOW"; then
  pass "live debug snapshot shows testing editor allowlisted"
else
  fail "debug snapshot allowlisted=$DEBUG_ALLOW after testing editor focus: $STATUS"
fi
DEBUG_INCOMING_AFTER="${DEBUG_INCOMING:-0}"
note "debug incoming before=$DEBUG_INCOMING_BEFORE idle=$DEBUG_INCOMING_IDLE after_type=$DEBUG_INCOMING_AFTER hid_tcc=$HID_TCC ax_tcc=$AX_TCC"
if truthy "$HID_TCC"; then
  if [[ "${DEBUG_INCOMING_AFTER:-0}" -gt "${DEBUG_INCOMING_IDLE:-0}" ]]; then
    pass "debug incoming rose after testing editor typing $DEBUG_INCOMING_IDLE -> $DEBUG_INCOMING_AFTER"
    unmocked "debug incoming count from real HID observer events after testing editor typing"
  else
    fail "debug incoming did not rise after HID typing before=$DEBUG_INCOMING_IDLE after=$DEBUG_INCOMING_AFTER"
  fi
else
  skip "debug HID incoming — Input Monitoring not granted on this runner"
  if truthy "$AX_TCC"; then
    if [[ "${DEBUG_INCOMING_AFTER:-0}" -gt "${DEBUG_INCOMING_IDLE:-0}" ]]; then
      pass "debug incoming rose from AX/title events $DEBUG_INCOMING_IDLE -> $DEBUG_INCOMING_AFTER"
      unmocked "debug incoming count from real AX observer events on the testing editor"
    else
      fail "Accessibility granted but debug incoming did not rise after editor typing before=$DEBUG_INCOMING_IDLE after=$DEBUG_INCOMING_AFTER"
    fi
  elif [[ "${DEBUG_INCOMING_BEFORE:-0}" -gt 0 ]]; then
    pass "debug incoming counted the testing editor focus change incoming=$DEBUG_INCOMING_BEFORE"
    unmocked "debug incoming count from real focus observer switch to the testing editor"
  else
    fail "no Input Monitoring or Accessibility, and debug incoming stayed 0 after focusing the testing editor"
  fi
fi

note ""
note "## Privacy: non-allowlisted window"
BEFORE_STUB="$(stub_line_count "$STUB_LOG")"
sock "$EDITOR_SOCK" '{"cmd":"activate_other"}' >/dev/null || true
wait_other_frontmost || fail "non-allowlisted window did not become focused"
sleep 1.5
OFFLIST_BEFORE="$(sherpa_status)"
sock "$OTHER_SOCK" '{"cmd":"type","text":"secret notes","delay_ms":20}' >/dev/null
hid_type "secret" || true
if truthy "$SCREEN_TCC"; then
  # Past the default batch-close / stall window so a leaked judge would have time to POST.
  sleep 35
else
  sleep 3
fi
STATUS="$(sherpa_status)"
echo "$STATUS" >"$EVIDENCE/sherpa-status-offlist.json"
DEBUG_ALLOW="$(printf '%s' "$STATUS" | json_get "['debug']['allowlisted']")"
DEBUG_GATES="$(printf '%s' "$STATUS" | json_get "['debug']['gates']")"
if [[ "$DEBUG_ALLOW" == "False" || "$DEBUG_ALLOW" == "false" ]] && printf '%s' "$DEBUG_GATES" | grep -q "not_allowlisted"; then
  pass "debug snapshot showed not_allowlisted after leaving the testing editor"
  unmocked "debug gate not_allowlisted on real NSWorkspace switch"
else
  fail "debug snapshot stayed allowlisted after off-list switch allowlisted=$DEBUG_ALLOW gates=$DEBUG_GATES"
fi
AFTER_STUB="$(stub_line_count "$STUB_LOG")"
NEW_STUB="$(stub_lines_after "$STUB_LOG" "$BEFORE_STUB")"
OFFLIST_DELTA_OK=1
if activity_gained_rows "$OFFLIST_BEFORE" "$STATUS"; then
  OFFLIST_DELTA_OK=0
fi
if activity_has_offlist_bundle "$STATUS"; then
  OFFLIST_DELTA_OK=0
fi
if [[ "$OFFLIST_DELTA_OK" -eq 1 ]]; then
  pass "local capture: zero new SQLite rows and no testing-other bundle after off-list switch"
  unmocked "SQLite privacy gate on real NSWorkspace switch to non-allowlisted app"
else
  fail "non-allowlisted activity wrote SQLite rows (delta or testing-other bundle)"
fi
if truthy "$SCREEN_TCC"; then
  if [[ -z "$NEW_STUB" ]]; then
    pass "non-allowlisted switch produced zero stub sidecar POSTs"
    unmocked "network privacy gate on non-allowlisted switch"
  else
    fail "non-allowlisted switch reached stub sidecar: $NEW_STUB"
  fi
else
  skip "network privacy on off-list switch — Screen Recording not granted, so judge/Ask cannot POST"
fi

note ""
note "## Positive control: switch back to allowlisted editor"
wait_editor_frontmost || fail "testing editor did not regain focus"
sock "$EDITOR_SOCK" '{"cmd":"set_title","title":"main.rs — testing editor"}' >/dev/null
sock "$EDITOR_SOCK" '{"cmd":"type","text":"back on editor","delay_ms":25}' >/dev/null
hid_type "back" || fail "HID typing failed after switching back"
sleep 2
STATUS="$(sherpa_status)"
echo "$STATUS" >"$EVIDENCE/sherpa-status-back.json"
ROWS="$(printf '%s' "$STATUS" | json_get "['activity_rows']")"
if [[ "${ROWS:-0}" -gt 0 ]] && activity_has_allowlisted_editor "$STATUS" && activity_has_hid_keys "$STATUS"; then
  pass "positive control: allowlisted HID rows recorded after switching back rows=$ROWS"
  unmocked "allowlisted capture resumes after returning to the testing editor"
else
  fail "allowlisted HID rows were not recorded after switching back"
  note "activity after switch back: $STATUS"
fi

note ""
note "## Privacy: Pause"
wait_editor_frontmost || fail "testing editor was not focused before Pause"
sleep 0.6
sock "$CONTROL_SOCK" '{"cmd":"pause"}' >/dev/null
sleep 1.2
PAUSE_BEFORE="$(sherpa_status)"
BEFORE_STUB="$(stub_line_count "$STUB_LOG")"
sock "$EDITOR_SOCK" '{"cmd":"type","text":"paused typing","delay_ms":20}' >/dev/null
hid_type "paused" || true
if truthy "$SCREEN_TCC"; then
  sleep 35
else
  sleep 3
fi
STATUS="$(sherpa_status)"
echo "$STATUS" >"$EVIDENCE/sherpa-status-paused.json"
AFTER_STUB="$(stub_line_count "$STUB_LOG")"
NEW_STUB="$(stub_lines_after "$STUB_LOG" "$BEFORE_STUB")"
PAUSED="$(printf '%s' "$STATUS" | json_get "['paused']")"
if truthy "$PAUSED"; then
  pass "Pause control path accepted"
else
  fail "Pause control path failed paused=$PAUSED"
fi
DEBUG_GATES="$(printf '%s' "$STATUS" | json_get "['debug']['gates']")"
DEBUG_PAUSED="$(printf '%s' "$STATUS" | json_get "['debug']['paused']")"
if truthy "$DEBUG_PAUSED" && printf '%s' "$DEBUG_GATES" | grep -q "paused"; then
  pass "debug snapshot showed paused gate"
  unmocked "debug gate paused from live Pause control"
else
  fail "debug snapshot missed paused gate paused=$DEBUG_PAUSED gates=$DEBUG_GATES"
fi
if activity_gained_rows "$PAUSE_BEFORE" "$STATUS"; then
  fail "paused typing wrote new SQLite activity rows"
else
  pass "local capture: zero new SQLite rows during Pause"
  unmocked "SQLite privacy gate while paused"
fi
if truthy "$SCREEN_TCC"; then
  if [[ -z "$NEW_STUB" ]]; then
    pass "paused: no stub sidecar POSTs"
    unmocked "network privacy gate while paused"
  else
    fail "pause privacy failed stub grew: $NEW_STUB"
  fi
else
  skip "network privacy while paused — Screen Recording not granted, so judge/Ask cannot POST"
fi
sock "$CONTROL_SOCK" '{"cmd":"resume"}' >/dev/null
pass "resume accepted"

note ""
note "## Positive control: resume allowlisted capture"
wait_editor_frontmost || fail "testing editor was not focused after resume"
RESUME_BEFORE="$(sherpa_status)"
sock "$EDITOR_SOCK" '{"cmd":"type","text":"after resume","delay_ms":25}' >/dev/null
hid_type "resume" || fail "HID typing failed after resume"
sleep 2
STATUS="$(sherpa_status)"
echo "$STATUS" >"$EVIDENCE/sherpa-status-resumed.json"
ROWS="$(printf '%s' "$STATUS" | json_get "['activity_rows']")"
if activity_gained_rows "$RESUME_BEFORE" "$STATUS" && activity_has_hid_keys "$STATUS"; then
  pass "positive control: allowlisted HID rows recorded after resume rows=$ROWS"
  unmocked "allowlisted capture resumes after Pause"
else
  fail "allowlisted HID rows were not recorded after resume"
  note "activity after resume: $STATUS"
fi

note ""
note "## Judge path + Ask Sherpa"
sock "$CONTROL_SOCK" '{"cmd":"set_interrupt","level":"also_when_stuck"}' >/dev/null
INTERRUPT="$(sherpa_status | json_get "['interrupt']")"
if [[ "$INTERRUPT" == "also_when_stuck" ]]; then
  pass "interrupt set to also_when_stuck"
else
  fail "interrupt stayed $INTERRUPT"
fi
DEBUG_INTERRUPT="$(sherpa_status | json_get "['debug']['interrupt']")"
if [[ "$DEBUG_INTERRUPT" == "also_when_stuck" ]]; then
  pass "debug snapshot interrupt followed also_when_stuck"
else
  fail "debug interrupt stayed $DEBUG_INTERRUPT"
fi
wait_editor_frontmost || fail "testing editor was not focused before judge"
# Also-when-stuck only judges a stall-closed Error/Thrash candidate.
# Open a batch, mark the error title through AX, type, then go idle past the 20s stall.
sock "$EDITOR_SOCK" '{"cmd":"type","text":"fn broken(","delay_ms":30}' >/dev/null
hid_type "fn broken" || fail "HID typing failed before judge"
sock "$EDITOR_SOCK" '{"cmd":"error_title"}' >/dev/null
sleep 0.8
sock "$EDITOR_SOCK" '{"cmd":"type","text":"let x = ","delay_ms":30}' >/dev/null
hid_type "let x" || fail "HID typing failed before judge stall"
note "idle past stall window so the error batch can close as a candidate"

if truthy "$SCREEN_TCC"; then
  note "Screen Recording granted — waiting past batch-close for /v1/activity/judge"
  BEFORE_JUDGE="$(stub_line_count "$STUB_LOG")"
  JUDGED=0
  for i in $(seq 1 55); do
    NEW_JUDGE="$(stub_lines_after "$STUB_LOG" "$BEFORE_JUDGE")"
    if printf '%s' "$NEW_JUDGE" | grep -q "/v1/activity/judge"; then
      JUDGED=1
      break
    fi
    sleep 1
  done
  if [[ "$JUDGED" -eq 1 ]]; then
    pass "sidecar /v1/activity/judge received a live batch"
    unmocked "batching → stub /v1/activity/judge"
  else
    fail "Screen Recording granted but /v1/activity/judge never arrived"
    note "activity after judge wait: $(sherpa_status)"
    note "stub log:"
    cat "$STUB_LOG" | tee -a "$REPORT" || true
    note "sherpa log tail:"
    tail -n 60 "$SHERPA_LOG" | tee -a "$REPORT" || true
  fi
  # Speak-up commentary from the stub must land in Sherpa history / SQLite.
  SPOKE=0
  for i in $(seq 1 15); do
    STATUS="$(sherpa_status)"
    if history_contains "$STATUS" "The last edit still looks unfinished around that error."; then
      SPOKE=1
      break
    fi
    sleep 1
  done
  echo "$STATUS" >"$EVIDENCE/sherpa-status-judge.json"
  if [[ "$SPOKE" -eq 1 ]]; then
    pass "speak-up commentary persisted in SQLite history"
    unmocked "judged speak-up result + SQLite persistence"
  else
    fail "stub stuck commentary did not persist as a speak-up"
  fi
  DEBUG_JUDGE="$(printf '%s' "$STATUS" | json_get "['debug']['judge']['kind']")"
  if [[ "$DEBUG_JUDGE" == "spoke" || "$DEBUG_JUDGE" == "quiet" || "$DEBUG_JUDGE" == "error" ]]; then
    pass "debug snapshot recorded last auto-judge kind=$DEBUG_JUDGE"
    unmocked "debug last auto-judge result from live sidecar judge"
  else
    fail "debug snapshot judge kind=$DEBUG_JUDGE after live judge"
  fi

  BEFORE_ASK="$(stub_line_count "$STUB_LOG")"
  sock "$CONTROL_SOCK" '{"cmd":"comment","question":"What is this function doing?"}' >/dev/null
  ASKED=0
  for i in $(seq 1 25); do
    NEW_ASK="$(stub_lines_after "$STUB_LOG" "$BEFORE_ASK")"
    if printf '%s' "$NEW_ASK" | grep -q "/v1/coach/turn"; then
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
  ASK_PERSIST=0
  for i in $(seq 1 15); do
    STATUS="$(sherpa_status)"
    if history_contains "$STATUS" "E2E stub reply from Sherpa."; then
      ASK_PERSIST=1
      break
    fi
    sleep 1
  done
  echo "$STATUS" >"$EVIDENCE/sherpa-status-ask.json"
  if [[ "$ASK_PERSIST" -eq 1 ]]; then
    pass "Ask Sherpa reply persisted in SQLite history"
    unmocked "Ask Sherpa reply persisted in SQLite"
  else
    fail "Ask Sherpa reply did not persist"
  fi
else
  skip "screenshot + /v1/activity/judge — Screen Recording not granted"
  skip "Ask Sherpa capture — Screen Recording not granted"
  skip "speak-up / Ask SQLite persistence — Screen Recording not granted"
  BEFORE_ASK="$(stub_line_count "$STUB_LOG")"
  ASK_REPLY="$(sock "$CONTROL_SOCK" '{"cmd":"comment","question":"What is this function doing?"}' || true)"
  echo "$ASK_REPLY" >"$EVIDENCE/ask-without-screen.json"
  unmocked "Ask Sherpa queue_ask / force_speak on the live control path"
  pass "Ask Sherpa queued without Screen Recording (capture stays blocked)"
  sleep 2
  NEW_ASK="$(stub_lines_after "$STUB_LOG" "$BEFORE_ASK")"
  if printf '%s' "$NEW_ASK" | grep -q "/v1/coach/turn"; then
    fail "Ask Sherpa posted /v1/coach/turn without Screen Recording"
  else
    skip "no coach/turn without Screen Recording is not network-privacy proof"
  fi
fi

note ""
note "## Shutdown"
if ! kill -0 "$SHERPA_PID" 2>/dev/null; then
  fail "Sherpa was already dead before quit"
else
  pass "Sherpa still alive just before quit"
fi
sock "$CONTROL_SOCK" '{"cmd":"quit"}' >/dev/null || true
wait_child_status "$SHERPA_PID"
SHERPA_EXIT="$WAIT_CHILD_STATUS"
note "Sherpa exit status=$SHERPA_EXIT"
if clean_exit_ok "$SHERPA_EXIT"; then
  pass "Sherpa quit with exit status 0"
  unmocked "clean shutdown of live observer threads"
else
  fail "Sherpa exit status=$SHERPA_EXIT (non-zero or signal)"
fi

if grep -Eiq 'panic|SIGBUS|signal:|fatal runtime|Bus error' "$SHERPA_LOG"; then
  fail "Sherpa log contains panic/signal"
  grep -Ei 'panic|SIGBUS|signal:|fatal runtime|Bus error' "$SHERPA_LOG" | tee -a "$REPORT" || true
else
  pass "no panics/signals in Sherpa log"
fi

note ""
note "## Summary"
note "passed=$PASS failed=$FAIL skipped_tcc=$SKIP"
note "UNMOCKED paths that ran and passed:"
if [[ "${#UNMOCKED_OK[@]}" -eq 0 ]]; then
  note "- (none)"
else
  for item in "${UNMOCKED_OK[@]}"; do
    note "- $item"
  done
fi
note "TCC-gated: HID samples need Input Monitoring; AX attach success needs Accessibility; judge/Ask capture and network privacy POST checks need Screen Recording."
cp "$SHERPA_LOG" "$EVIDENCE/sherpa.log.copy" 2>/dev/null || true
cp "$STUB_LOG" "$EVIDENCE/stub.jsonl" 2>/dev/null || true

echo ""
echo "e2e report: $REPORT"
cat "$REPORT"

if [[ "$FAIL" -ne 0 ]]; then
  exit 1
fi
exit 0
