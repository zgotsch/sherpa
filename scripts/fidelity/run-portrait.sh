#!/usr/bin/env bash
# Capture portrait fidelity surfaces at mock content height and diff vs cropped windows.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
out="${FIDELITY_OUT:-dist/fidelity}"
mkdir -p "$out"
export SHERPA_TEST_MODE=1
export SHERPA_FIDELITY_CHROME=1

metrics="$root/design/metrics.json"
sim_min="$(python3 -c "import json;print(json.load(open('$metrics'))['fidelity']['similarity_min'])")"
blocking="$(python3 -c "import json;print(' '.join(json.load(open('$metrics'))['fidelity'].get('blocking_surfaces',[])))")"

# Re-crop mock windows so kit-diff compares the ss-window, not stage canvas.
python3 scripts/fidelity/crop-ss-window.py \
  --src design/stills/r3 \
  --out design/stills/r3/windows \
  --manifest "$out/mock-windows.json"

capture() {
  local scene="$1" dest="$2" size="$3"
  shift 3
  cargo run --quiet -- --scene "$scene" --snap "$dest" --size "$size" --settle "$@"
}

# Mock window heights (pt): portrait/show 375, expanded 435, applied 387 (diff kept), edit 433.
capture populated "$out/portrait-dark.png" 372x375
capture populated "$out/portrait-light.png" 372x375 --theme light
capture populated-expanded "$out/portrait-expanded.png" 372x435
capture edit-request "$out/edit-request.png" 372x433
capture applied "$out/applied.png" 372x387
capture show-line "$out/show-line.png" 372x375
capture voice-listening "$out/voice-composer.png" 372x375
capture paused "$out/portrait-paused.png" 372x375
capture missing-key "$out/portrait-missing-key.png" 372x375
capture network "$out/portrait-network.png" 372x375
capture capture "$out/portrait-capture.png" 372x375
capture debug "$out/portrait-debug.png" 372x516
capture os-hook "$out/portrait-os-hook.png" 372x463
capture screen-recording "$out/portrait-screen-recording.png" 372x463

# surface|mock_path
surfaces="portrait-dark|design/stills/r3/windows/portrait.png
portrait-light|design/stills/r3/windows/portrait-light.png
portrait-expanded|design/stills/r3/windows/portrait-expanded.png
edit-request|design/stills/r3/windows/portrait-edit.png
applied|design/stills/r3/windows/portrait-applied.png
show-line|design/stills/r3/windows/portrait-show.png
voice-composer|design/stills/r3/windows/portrait-listening.png
portrait-paused|design/stills/r3/windows/portrait-paused.png
portrait-missing-key|design/stills/r3/windows/portrait-missing-key.png
portrait-network|design/stills/r3/windows/portrait-network.png
portrait-capture|design/stills/r3/windows/portrait-capture.png
portrait-debug|design/stills/r3/windows/portrait-debug.png
portrait-os-hook|design/stills/r3/windows/portrait-os-hook.png
portrait-screen-recording|design/stills/r3/windows/portrait-screen-recording.png"

failed=0
blocked_fail=0
while IFS='|' read -r surface mock; do
  [[ -z "$surface" ]] && continue
  real="$out/$surface.png"
  dest="$out/$surface"
  mkdir -p "$dest"
  set +e
  report="$(python3 scripts/fidelity/diff.py \
    --mock "$mock" --real "$real" --out "$dest" --similarity-min "$sim_min" \
    --align top --surface "$surface")"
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

echo "summary: $failed surface(s) below threshold; $blocked_fail blocking failure(s)"
if [[ "$blocked_fail" -gt 0 ]]; then
  exit 1
fi
exit 0
