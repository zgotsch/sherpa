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

activity_row_count() {
  local json="$1"
  python3 - "$json" <<'PY'
import json, sys
data = json.loads(sys.argv[1]) if sys.argv[1].strip() else {}
rows = data.get("activity") or []
print(data.get("activity_rows", len(rows)))
PY
}

activity_max_id() {
  local json="$1"
  python3 - "$json" <<'PY'
import json, sys
data = json.loads(sys.argv[1]) if sys.argv[1].strip() else {}
ids = [int(row.get("id") or 0) for row in (data.get("activity") or [])]
print(max(ids) if ids else 0)
PY
}

# True when any row belongs to the non-allowlisted sibling app.
activity_has_offlist_bundle() {
  local json="$1"
  python3 - "$json" <<'PY'
import json, sys
data = json.loads(sys.argv[1]) if sys.argv[1].strip() else {}
for row in data.get("activity") or []:
    bundle = (row.get("bundle_id") or "").lower()
    summary = (row.get("summary") or "").lower()
    if "com.zgotsch.sherpa.testing-other" in bundle or "testing-other" in summary:
        sys.exit(0)
sys.exit(1)
PY
}

# True when a new row appeared after baseline id/count. Used for privacy deltas.
activity_gained_rows() {
  local before_json="$1" after_json="$2"
  python3 - "$before_json" "$after_json" <<'PY'
import json, sys
before = json.loads(sys.argv[1]) if sys.argv[1].strip() else {}
after = json.loads(sys.argv[2]) if sys.argv[2].strip() else {}
before_ids = {int(row.get("id") or 0) for row in (before.get("activity") or [])}
after_rows = after.get("activity") or []
new_rows = [row for row in after_rows if int(row.get("id") or 0) not in before_ids]
before_count = int(before.get("activity_rows") or len(before.get("activity") or []))
after_count = int(after.get("activity_rows") or len(after_rows))
if new_rows or after_count > before_count:
    sys.exit(0)
sys.exit(1)
PY
}

activity_has_hid_keys() {
  local json="$1"
  python3 - "$json" <<'PY'
import json, sys
data = json.loads(sys.argv[1]) if sys.argv[1].strip() else {}
for row in data.get("activity") or []:
    kind = (row.get("kind") or "").lower()
    summary = (row.get("summary") or "").lower()
    bundle = (row.get("bundle_id") or "").lower()
    if kind == "hid" and "key×" in summary and "testing-editor" in bundle:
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

# True when two CoreGraphics frames match within `tol` points (origin + size).
frames_match() {
  local a="$1" b="$2" tol="${3:-1.5}"
  python3 - "$a" "$b" "$tol" <<'PY'
import json, sys
a = json.loads(sys.argv[1])
b = json.loads(sys.argv[2])
tol = float(sys.argv[3])
keys = ("x", "y", "w", "h")
ok = all(abs(float(a[k]) - float(b[k])) <= tol for k in keys)
sys.exit(0 if ok else 1)
PY
}

frames_origin_moved() {
  local a="$1" b="$2" min_delta="${3:-40}"
  python3 - "$a" "$b" "$min_delta" <<'PY'
import json, sys
a = json.loads(sys.argv[1])
b = json.loads(sys.argv[2])
need = float(sys.argv[3])
dx = abs(float(a["x"]) - float(b["x"]))
dy = abs(float(a["y"]) - float(b["y"]))
sys.exit(0 if (dx + dy) >= need else 1)
PY
}
