#!/usr/bin/env bash
# Negative fidelity fixtures must be rejected by the gate.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
out="${FIDELITY_OUT:-dist/fidelity/negative}"
mkdir -p "$out"

python3 - <<'PY'
from PIL import Image
from pathlib import Path
out = Path("dist/fidelity/negative")
out.mkdir(parents=True, exist_ok=True)
# Blank real vs portrait mock must fail.
Image.new("RGB", (744, 750), (0, 0, 0)).save(out / "blank.png")
# "Old" rejected build: solid wrong panel colour, wrong height.
Image.new("RGB", (744, 1280), (80, 40, 120)).save(out / "old-purple.png")
PY

mock=design/stills/r3/windows/portrait.png
sim_min="$(python3 -c "import json;print(json.load(open('design/metrics.json'))['fidelity']['similarity_min'])")"

fail=0
for kind in blank old; do
  real="$out/blank.png"
  [[ "$kind" == old ]] && real="$out/old-purple.png"
  dest="$out/$kind"
  mkdir -p "$dest"
  set +e
  python3 scripts/fidelity/diff.py \
    --mock "$mock" --real "$real" --out "$dest" \
    --similarity-min "$sim_min" --surface portrait-dark --align top \
    --negative "$kind"
  rc=$?
  set -e
  if [[ "$rc" -ne 0 ]]; then
    echo "NEGATIVE fail: gate did not reject $kind"
    fail=1
  else
    echo "NEGATIVE ok: rejected $kind"
  fi
done

exit "$fail"
