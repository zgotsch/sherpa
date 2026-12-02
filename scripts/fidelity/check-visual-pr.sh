#!/usr/bin/env bash
# Fail UI chrome source changes unless design *mocks* (stills/scene) updated.
# Regenerated real sheets under design/fidelity-sheets do NOT count.
# "no visual change" only passes when design/stills + design/scene are identical to base.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

base="${FIDELITY_BASE_REF:-origin/main}"
if ! git rev-parse --verify "$base" >/dev/null 2>&1; then
  base="main"
fi

changed="$(git diff --name-only "$base"...HEAD 2>/dev/null || git diff --name-only HEAD~1...HEAD || true)"
ui_hit=0
mock_hit=0
while IFS= read -r f; do
  [[ -z "$f" ]] && continue
  case "$f" in
    src/ui.rs|src/settings.rs|src/theme.rs) ui_hit=1 ;;
    design/stills/*|design/scene/*) mock_hit=1 ;;
  esac
done <<<"$changed"

if [[ "$ui_hit" -eq 0 ]]; then
  echo "ok: no UI chrome sources changed vs $base"
  exit 0
fi

msg="$(git log -1 --pretty=%B)"
if grep -qiE 'no visual change|no-visual-change' <<<"$msg"; then
  # Only honor the opt-out when mocks are byte-identical to base (no still drift).
  still_diff="$(git diff --name-only "$base"...HEAD -- design/stills design/scene 2>/dev/null || true)"
  if [[ -n "$still_diff" ]]; then
    echo "error: commit marks 'no visual change' but design/stills or design/scene changed" >&2
    echo "$still_diff" >&2
    exit 1
  fi
  echo "ok: commit marks no visual change and design stills/scene are identical to $base"
  exit 0
fi
if [[ "${FIDELITY_NO_VISUAL_CHANGE:-}" == "1" ]]; then
  still_diff="$(git diff --name-only "$base"...HEAD -- design/stills design/scene 2>/dev/null || true)"
  if [[ -n "$still_diff" ]]; then
    echo "error: FIDELITY_NO_VISUAL_CHANGE=1 but design/stills or design/scene changed" >&2
    exit 1
  fi
  echo "ok: FIDELITY_NO_VISUAL_CHANGE=1 and stills/scene identical"
  exit 0
fi

if [[ "$mock_hit" -eq 0 ]]; then
  echo "error: src/ui.rs|settings.rs|theme.rs changed without design/stills or design/scene updates" >&2
  echo "update design mocks (stills/scene). design/fidelity-sheets alone does not count." >&2
  exit 1
fi

echo "ok: UI chrome change paired with design stills/scene updates"
exit 0
