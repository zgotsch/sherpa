#!/usr/bin/env bash
# Ban default Rune palette / type tokens outside src/theme.rs.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

fail=0
hits="$(rg -n 'tok::theme\s*\(|tok::accent\s*\(|type_::(BODY|LABEL|TITLE|SECTION|MONO_CAPTION)\b' src \
  --glob '*.rs' --glob '!theme.rs' || true)"
if [[ -n "$hits" ]]; then
  echo "disallowed Rune default tokens outside src/theme.rs:"
  echo "$hits"
  fail=1
fi

# Colour literals must live in theme.rs (or tests asserting theme values).
hits="$(rg -n 'Color::rgb\s*\(|oklch\s*\(|oklcha\s*\(' src \
  --glob '*.rs' --glob '!theme.rs' || true)"
if [[ -n "$hits" ]]; then
  echo "colour literals outside src/theme.rs (use theme::get):"
  echo "$hits"
  fail=1
fi

if [[ "$fail" -ne 0 ]]; then
  exit 1
fi
echo "ok: no default Rune tok::theme / accent / type_ outside theme.rs"
