#!/usr/bin/env bash
# Negative fidelity fixtures MUST be rejected by the gate.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
out="${FIDELITY_OUT:-dist/fidelity/negative}"
mkdir -p "$out"

python3 - <<'PY'
from PIL import Image
from pathlib import Path
import numpy as np

out = Path("dist/fidelity/negative")
out.mkdir(parents=True, exist_ok=True)
mock = np.asarray(Image.open("design/stills/r3/windows/portrait.png").convert("RGB"))
H, W = mock.shape[0], mock.shape[1]

# 1) Flat dark bg (the case that previously passed at ~95.9%).
Image.new("RGB", (W, H), (15, 16, 17)).save(out / "blank-bg.png")

# 2) Pure black blank.
Image.new("RGB", (W, H), (0, 0, 0)).save(out / "blank-black.png")

# 3) Element erasures: start from mock, wipe one region to bg.
bg = (15, 16, 17)
regions = {
    "erase-titlebar-icons": (300, 4, 66, 30),
    "erase-place": (0, 38, 372, 32),
    "erase-composer": (10, 335, 352, 40),
    "erase-comment": (0, 230, 372, 90),
}
for name, (x, y, w, h) in regions.items():
    img = Image.fromarray(mock.copy())
    # rects are pt @1x → px @2x
    box = (x * 2, y * 2, (x + w) * 2, (y + h) * 2)
    patch = Image.new("RGB", (box[2] - box[0], box[3] - box[1]), bg)
    img.paste(patch, box[:2])
    img.save(out / f"{name}.png")

# 4) Light theme with invisible place (wash the whole place row to near-white).
light_mock = Path("design/stills/r3/windows/portrait-light.png")
if light_mock.exists():
    light = np.asarray(Image.open(light_mock).convert("RGB")).copy()
    y0, y1 = 38 * 2, 70 * 2
    light[y0:y1, :] = (250, 250, 250)
    Image.fromarray(light).save(out / "light-invisible-place.png")

# 5) Old rejected build: wrong colour + wrong height, then resized wrong.
Image.new("RGB", (W, 1280), (80, 40, 120)).save(out / "old-purple.png")
Image.new("RGB", (W, H), (80, 40, 120)).resize((W, H)).save(out / "old-resized.png")

# 6) Amber/indigo swap on thread who-labels — color-role gate must reject.
swapped = mock.copy()
amber = np.array([227, 169, 79], dtype=np.float64)  # --you
indigo = np.array([124, 140, 242], dtype=np.float64)  # --sherpa

def near(c, target, tol=55.0):
    return np.linalg.norm(c.astype(np.float64) - target, axis=-1) < tol

# Who column band (~14–66pt) across thread rows.
x0, x1 = 14 * 2, 66 * 2
y0, y1 = 96 * 2, 220 * 2
band = swapped[y0:y1, x0:x1]
is_amber = near(band, amber)
is_indigo = near(band, indigo)
band[is_amber] = indigo
band[is_indigo] = amber
swapped[y0:y1, x0:x1] = band
Image.fromarray(swapped.astype(np.uint8)).save(out / "color-role-swap.png")
print("wrote negative fixtures under", out)
PY

run_one() {
  local kind="$1" real="$2" surface="$3" mock="$4"
  local dest="$out/$kind"
  mkdir -p "$dest"
  set +e
  python3 scripts/fidelity/diff.py \
    --mock "$mock" --real "$real" --out "$dest" \
    --surface "$surface" --align top \
    --negative "$kind"
  local rc=$?
  set -e
  if [[ "$rc" -ne 0 ]]; then
    echo "NEGATIVE fail: gate did not reject $kind"
    return 1
  fi
  echo "NEGATIVE ok: rejected $kind"
  return 0
}

fail=0
mock_dark=design/stills/r3/windows/portrait.png
mock_light=design/stills/r3/windows/portrait-light.png

run_one blank-bg "$out/blank-bg.png" portrait-dark "$mock_dark" || fail=1
run_one blank-black "$out/blank-black.png" portrait-dark "$mock_dark" || fail=1
run_one erase-titlebar-icons "$out/erase-titlebar-icons.png" portrait-dark "$mock_dark" || fail=1
run_one erase-place "$out/erase-place.png" portrait-dark "$mock_dark" || fail=1
run_one erase-composer "$out/erase-composer.png" portrait-dark "$mock_dark" || fail=1
run_one erase-comment "$out/erase-comment.png" portrait-dark "$mock_dark" || fail=1
if [[ -f "$out/light-invisible-place.png" ]]; then
  run_one light-invisible-place "$out/light-invisible-place.png" portrait-light "$mock_light" || fail=1
fi
run_one old-purple "$out/old-purple.png" portrait-dark "$mock_dark" || fail=1
run_one old-resized "$out/old-resized.png" portrait-dark "$mock_dark" || fail=1
run_one color-role-swap "$out/color-role-swap.png" portrait-dark "$mock_dark" || fail=1

exit "$fail"
