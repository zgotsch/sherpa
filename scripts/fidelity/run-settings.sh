#!/usr/bin/env bash
# Capture Settings panes at mock window size and diff vs cropped ss-windows.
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

python3 scripts/fidelity/crop-ss-window.py \
  --src design/stills/r3 \
  --out design/stills/r3/windows \
  --manifest "$out/mock-windows-settings.json" >/dev/null

capture() {
  local section="$1" dest="$2" size="$3"
  # Must target the settings window — bare `settings` positional snaps portrait.
  cargo run --quiet -- --window settings --snap "$dest" --size "$size" --settle "$section"
}

# Heights from design/stills/r3/*.gate.txt air (stage − pads).
# Coach uses a slightly taller snap so the third radio is not clipped.
capture coach "$out/settings-coach.png" 672x260
capture input "$out/settings-input.png" 672x172
# Mock window still is 172pt (Always on top + Position); taller snaps reveal Appearance.
capture window "$out/settings-window.png" 672x172
capture apps "$out/settings-apps.png" 672x296
capture access "$out/settings-access.png" 672x200

surfaces="settings-coach|design/stills/r3/windows/settings.png
settings-input|design/stills/r3/windows/settings-input.png
settings-window|design/stills/r3/windows/settings-window.png
settings-apps|design/stills/r3/windows/settings-apps.png
settings-access|design/stills/r3/windows/settings-access.png"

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
