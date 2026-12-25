#!/usr/bin/env bash
# Shared live-E2E assertions. Sourced by run-live.sh and prove-breaks.sh.

truthy() {
  [[ "${1:-}" == "True" || "${1:-}" == "true" ]]
}

stub_line_count() {
  local log="$1"
  if [[ ! -f "$log" ]]; then
    echo 0
    return
  fi
  wc -l <"$log" | tr -d ' '
}

# Print stub JSONL lines added after `before` lines.
stub_lines_after() {
  local log="$1" before="$2"
  if [[ ! -f "$log" ]]; then
    return
  fi
  tail -n +"$((before + 1))" "$log"
}

# Fail if activity JSON contains leaked off-list / paused typing content.
# Allows empty buffers and legitimate allowlisted focus/control rows.
activity_has_leak() {
  local json="$1"
  python3 - "$json" <<'PY'
import json, sys
raw = sys.argv[1]
data = json.loads(raw) if raw.strip() else {}
rows = data.get("activity") or []
needles = ("secret notes", "paused typing", "testing-other", "com.zgotsch.sherpa.testing-other")
for row in rows:
    blob = " ".join(
        str(row.get(k) or "") for k in ("kind", "summary", "bundle_id")
    ).lower()
    if any(n in blob for n in needles):
        print(blob)
        sys.exit(0)
sys.exit(1)
PY
}

activity_has_allowlisted_editor() {
  local json="$1"
  python3 - "$json" <<'PY'
import json, sys
raw = sys.argv[1]
data = json.loads(raw) if raw.strip() else {}
rows = data.get("activity") or []
for row in rows:
    bundle = (row.get("bundle_id") or "").lower()
    summary = (row.get("summary") or "").lower()
    if "com.zgotsch.sherpa.testing-editor" in bundle or "testing-editor" in summary:
        sys.exit(0)
    if bundle.startswith("com.zgotsch.sherpa.testing-editor"):
        sys.exit(0)
sys.exit(1)
PY
}

history_contains() {
  local json="$1" needle="$2"
  python3 - "$json" "$needle" <<'PY'
import json, sys
data = json.loads(sys.argv[1])
needle = sys.argv[2]
bodies = data.get("history") or []
last = data.get("last_history") or ""
hay = "\n".join(bodies + [last])
sys.exit(0 if needle in hay else 1)
PY
}

# Wait on a child PID of *this* shell. Sets WAIT_CHILD_STATUS. Do not call
# from $(...) — a subshell cannot reap the parent shell's child.
wait_child_status() {
  local pid="$1"
  set +e
  wait "$pid"
  WAIT_CHILD_STATUS=$?
  set -e
}

clean_exit_ok() {
  local st="$1"
  [[ "$st" -eq 0 ]]
}
