#!/usr/bin/env bash
# Capture portrait fidelity surfaces and diff vs cropped mock windows.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
out="${FIDELITY_OUT:-dist/fidelity}"
mkdir -p "$out"
export SHERPA_TEST_MODE=1

metrics="$root/design/metrics.json"
sim_min="$(python3 -c "import json;print(json.load(open('$metrics'))['fidelity']['similarity_min'])")"
blocking="$(python3 -c "import json;print(' '.join(json.load(open('$metrics'))['fidelity'].get('blocking_surfaces',[])))")"

capture() {
  local scene="$1" dest="$2"
  shift 2
  cargo run --quiet -- --scene "$scene" --snap "$dest" --settle "$@"
}

capture populated "$out/portrait-dark.png"
capture populated "$out/portrait-light.png" --theme light
capture edit-request "$out/edit-request.png"
capture show-line "$out/show-line.png"
capture voice-demo "$out/voice-composer.png"

# surface|mock_path
surfaces="portrait-dark|design/stills/r3/windows/portrait.png
portrait-light|design/stills/r3/windows/portrait-light.png
edit-request|design/stills/r3/windows/portrait-edit.png
show-line|design/stills/r3/windows/portrait.png
voice-composer|design/stills/r3/windows/portrait-listening.png"

failed=0
blocked_fail=0
while IFS='|' read -r surface mock; do
  [[ -z "$surface" ]] && continue
  real="$out/$surface.png"
  dest="$out/$surface"
  mkdir -p "$dest"
  set +e
  report="$(python3 scripts/fidelity/diff.py \
    --mock "$mock" --real "$real" --out "$dest" --similarity-min "$sim_min" --align top)"
  rc=$?
  set -e
  echo "$report"
  python3 scripts/fidelity/make-sheet.py \
    --mock "$mock" --real "$real" --out "$dest/side-labeled.png" \
    --label-mock "mock" --label-real "real ($surface)" >/dev/null
  if [[ "$rc" -ne 0 ]]; then
    failed=$((failed + 1))
    case " $blocking " in
      *" $surface "*)
        blocked_fail=$((blocked_fail + 1))
        echo "BLOCKING fail: $surface"
        ;;
      *)
        echo "advisory fail: $surface"
        ;;
    esac
  else
    echo "pass: $surface"
  fi
done <<EOF
$surfaces
EOF

echo "summary: $failed surface(s) below SSIM; $blocked_fail blocking failure(s)"
if [[ "$blocked_fail" -gt 0 ]]; then
  exit 1
fi
exit 0
