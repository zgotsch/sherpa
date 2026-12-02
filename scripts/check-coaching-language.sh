#!/usr/bin/env bash
# Ban coaching/tutor product language outside allowlisted paths.
# Deferred: internal ids/files (coach.rs, CoachMode, /v1/coach/turn, …) stay — TODO rename.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

# Phrases always banned in scanned files.
phrases='give me a hint|guiding question|pair-coach'

# Word tokens (RE2/rg). Bare "reference" is allowed (statutory / "reference-style").
words='(^|[^A-Za-z0-9_])(coach|teach|tutor|mentor|learner|student)([^A-Za-z0-9_]|$)'

# Product-facing mode labels that must not reappear.
modes='(^|[^A-Za-z0-9_])(Teaching|Reference)([^A-Za-z0-9_]|$)'

is_allowed() {
  local f="$1"
  case "$f" in
    scripts/check-coaching-language.sh) return 0 ;;
    stageshow/kit/*|stageshow/teaching/*) return 0 ;;
    # Deferred internal id surfaces (TODO: rename wave)
    src/*|harness/pi-durable/*) return 0 ;;
    .cursor/skills/verify-sherpa/features/coach-decisions-and-sherpa.md) return 0 ;;
    design/fidelity-sheets/*|design/stills/*) return 0 ;;
  esac
  return 1
}

fail=0
while IFS= read -r f; do
  [[ -z "$f" ]] && continue
  is_allowed "$f" && continue
  [[ -f "$f" ]] || continue
  hits="$(rg -n -e "$phrases" -e "$words" -e "$modes" -- "$f" 2>/dev/null || true)"
  [[ -z "$hits" ]] && continue
  # Drop deferred id paths/tokens (TODO rename wave): coach.rs, coach::, /v1/coach/, filenames.
  filtered="$(printf '%s\n' "$hits" | rg -v \
    -e 'coach\.rs|coach::|/v1/coach/|coach-decisions|coach-extension|coach_mode|CoachMode|CoachBrain|CoachTurn|CoachReply|sherpa\.coach' \
    || true)"
  [[ -z "$filtered" ]] && continue
  echo "coaching-language: $f"
  echo "$filtered"
  fail=1
done <<EOF
$(git ls-files \
  | grep -Ev '\.(png|jpg|jpeg|gif|webp|icns|ico|pdf|wasm|lock)$' \
  | grep -Ev '^(target/|dist/|node_modules/|stageshow/node_modules/|harness/pi-durable/node_modules/)')
EOF

if [[ "$fail" -ne 0 ]]; then
  echo "coaching-language lint failed (see paths above)" >&2
  exit 1
fi
echo "ok: coaching-language lint clean"
exit 0
