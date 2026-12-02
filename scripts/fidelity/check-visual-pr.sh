#!/usr/bin/env bash
# Fail UI source changes unless design stills / PR sheets were updated,
# or the commit/PR body marks "no visual change".
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

base="${FIDELITY_BASE_REF:-origin/main}"
if ! git rev-parse --verify "$base" >/dev/null 2>&1; then
  base="main"
fi

changed="$(git diff --name-only "$base"...HEAD 2>/dev/null || git diff --name-only HEAD~1...HEAD || true)"
ui_hit=0
sheet_hit=0
while IFS= read -r f; do
  [[ -z "$f" ]] && continue
  case "$f" in
    src/ui.rs|src/settings.rs|src/theme.rs) ui_hit=1 ;;
    design/stills/*|design/fidelity-sheets/*|design/scene/*) sheet_hit=1 ;;
  esac
done <<<"$changed"

if [[ "$ui_hit" -eq 0 ]]; then
  echo "ok: no UI chrome sources changed vs $base"
  exit 0
fi

# Explicit opt-out in the latest commit message or an env flag.
msg="$(git log -1 --pretty=%B)"
if grep -qiE 'no visual change|no-visual-change' <<<"$msg"; then
  echo "ok: commit marks no visual change"
  exit 0
fi
if [[ "${FIDELITY_NO_VISUAL_CHANGE:-}" == "1" ]]; then
  echo "ok: FIDELITY_NO_VISUAL_CHANGE=1"
  exit 0
fi

if [[ "$sheet_hit" -eq 0 ]]; then
  echo "error: src/ui.rs|settings.rs|theme.rs changed without design stills or fidelity sheets" >&2
  echo "update design/stills or design/fidelity-sheets, or mark the commit 'no visual change'" >&2
  exit 1
fi

echo "ok: UI chrome change paired with design/sheet updates"
exit 0
