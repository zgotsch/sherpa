#!/usr/bin/env bash
# Ban default Rune palette / type tokens outside src/theme.rs.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

if command -v rg >/dev/null 2>&1; then
  search() { rg -n "$@" || true; }
elif command -v grep >/dev/null 2>&1; then
  echo "warning: rg missing; falling back to grep -R (CI should prefer ripgrep)" >&2
  search() {
    # Usage mirrored from rg calls below: pattern path --glob …
    local pattern="$1"
    shift
    local path="$1"
    shift
    local greps=(grep -RIn --exclude-dir=target)
    local globs=()
    while [[ $# -gt 0 ]]; do
      case "$1" in
        --glob)
          shift
          globs+=("$1")
          shift
          ;;
        *)
          shift
          ;;
      esac
    done
    # Apply include/exclude globs approximately.
    local include_args=()
    local exclude_args=()
    for g in "${globs[@]+"${globs[@]}"}"; do
      if [[ "$g" == !* ]]; then
        exclude_args+=(--exclude="${g#!}")
      else
        include_args+=(--include="$g")
      fi
    done
    "${greps[@]}" "${exclude_args[@]}" "${include_args[@]}" -E "$pattern" "$path" 2>/dev/null || true
  }
else
  echo "error: neither rg nor grep found — fidelity token ban cannot run" >&2
  exit 1
fi

fail=0
hits="$(search 'tok::theme\s*\(|tok::accent\s*\(|type_::(BODY|LABEL|TITLE|SECTION|MONO_CAPTION)\b' src \
  --glob '*.rs' --glob '!theme.rs')"
if [[ -n "$hits" ]]; then
  echo "disallowed Rune default tokens outside src/theme.rs:"
  echo "$hits"
  fail=1
fi

hits="$(search 'Color::rgb\s*\(|oklch\s*\(|oklcha\s*\(' src \
  --glob '*.rs' --glob '!theme.rs')"
if [[ -n "$hits" ]]; then
  echo "colour literals outside src/theme.rs (use theme::get):"
  echo "$hits"
  fail=1
fi

if [[ "$fail" -ne 0 ]]; then
  exit 1
fi
echo "ok: no default Rune tok::theme / accent / type_ outside theme.rs"
