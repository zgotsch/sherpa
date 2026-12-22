#!/usr/bin/env bash
# Negative fidelity fixtures MUST be rejected by the gate.
# Includes a wipe of every element rect from metrics.json for key surfaces.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
out="${FIDELITY_OUT:-dist/fidelity/negative}"
mkdir -p "$out"
# Drop prior fixtures so renamed/removed element erasures cannot linger.
rm -f "$out"/*.png

python3 - <<'PY'
from PIL import Image
from pathlib import Path
import json
import numpy as np

out = Path("dist/fidelity/negative")
out.mkdir(parents=True, exist_ok=True)
metrics = json.loads(Path("design/metrics.json").read_text())["fidelity"]["elements"]

def wipe(mock_path: Path, surface: str, bg):
    mock = np.asarray(Image.open(mock_path).convert("RGB"))
    H, W = mock.shape[0], mock.shape[1]
    elems = metrics[surface]
    for name, spec in elems.items():
        # forbid_ink regions are empty by design — wiping them cannot fail the gate.
        if spec.get("forbid_ink"):
            continue
        x, y, w, h = spec["rect_pt"]
        img = Image.fromarray(mock.copy())
        box = (x * 2, y * 2, (x + w) * 2, (y + h) * 2)
        # Clip to image bounds.
        box = (
            max(0, box[0]),
            max(0, box[1]),
            min(W, box[2]),
            min(H, box[3]),
        )
        if box[2] <= box[0] or box[3] <= box[1]:
            continue
        patch = Image.new("RGB", (box[2] - box[0], box[3] - box[1]), bg)
        img.paste(patch, box[:2])
        dest = out / f"erase-{surface}-{name}.png"
        img.save(dest)
        print("wrote", dest.name)

# 1) Flat dark bg (the case that previously passed at ~95.9%).
mock = np.asarray(Image.open("design/stills/r3/windows/portrait.png").convert("RGB"))
H, W = mock.shape[0], mock.shape[1]
Image.new("RGB", (W, H), (15, 16, 17)).save(out / "blank-bg.png")

# 2) Pure black blank.
Image.new("RGB", (W, H), (0, 0, 0)).save(out / "blank-black.png")

# 3) Element erasures for every rect on blocking portrait/show-line/access.
wipe(Path("design/stills/r3/windows/portrait.png"), "portrait-dark", (15, 16, 17))
wipe(Path("design/stills/r3/windows/portrait-show.png"), "show-line", (15, 16, 17))
applied = Path("design/stills/r3/windows/portrait-applied.png")
if applied.exists():
    wipe(applied, "applied", (15, 16, 17))
wipe(Path("design/stills/r3/windows/settings-access.png"), "settings-access", (15, 16, 17))
ax_off = Path("design/stills/r3/windows/settings-access-ax-off.png")
if ax_off.exists():
    wipe(ax_off, "settings-access-ax-off", (15, 16, 17))
mismatch = Path("design/stills/r3/windows/settings-access-mismatch.png")
if mismatch.exists():
    wipe(mismatch, "settings-access-mismatch", (15, 16, 17))
# Voice / Input surfaces — erase every element so fakes cannot coast on whole-image sim.
voice = Path("design/stills/r3/windows/portrait-listening.png")
if voice.exists():
    wipe(voice, "voice-composer", (15, 16, 17))
settings_input = Path("design/stills/r3/windows/settings-input.png")
if settings_input.exists():
    wipe(settings_input, "settings-input", (15, 16, 17))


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

x0, x1 = 14 * 2, 66 * 2
y0, y1 = 96 * 2, 220 * 2
band = swapped[y0:y1, x0:x1]
is_amber = near(band, amber)
is_indigo = near(band, indigo)
band[is_amber] = indigo
band[is_indigo] = amber
swapped[y0:y1, x0:x1] = band
Image.fromarray(swapped.astype(np.uint8)).save(out / "color-role-swap.png")

# 7) Old Coach / Teaching Settings mock presented as a "real" Replies capture
# must fail tight sidebar_label + mode_help + mode_seg rects.
coach_src = Path("design/stills/r3/windows/settings-coach-legacy.png")
replies_mock = Path("design/stills/r3/windows/settings.png")
if coach_src.exists() and replies_mock.exists():
    replies = np.asarray(Image.open(replies_mock).convert("RGB"))
    rh, rw = replies.shape[0], replies.shape[1]
    coach = Image.open(coach_src).convert("RGB")
    # Same pixel size as the Replies mock so geometry alone is not the reject reason.
    fitted = coach.resize((rw, rh), Image.Resampling.LANCZOS)
    fitted.save(out / "coach-legacy-as-real.png")
    print("wrote coach-legacy-as-real.png", fitted.size)

# 8) Extra Applied notice strip in the notice_gap — forbid_ink must reject.
applied_mock = Path("design/stills/r3/windows/portrait-applied.png")
if applied_mock.exists():
    notice = np.asarray(Image.open(applied_mock).convert("RGB")).copy()
    # metrics applied.notice_gap: [14, 314, 340, 16] pt → @2×
    x0, y0, w, h = 14 * 2, 314 * 2, 340 * 2, 16 * 2
    notice[y0 : y0 + h, x0 : x0 + w] = (200, 200, 210)
    Image.fromarray(notice).save(out / "applied-extra-notice.png")
    print("wrote applied-extra-notice.png")

    # 9) 22pt blank at y≈190–212 — card_divider / card_pack require_ink must reject.
    shifted = np.asarray(Image.open(applied_mock).convert("RGB")).copy()
    H = shifted.shape[0]
    shift_px = 22 * 2
    band_y = 190 * 2  # above Applied card divider (mock hairline ~198)
    if band_y + shift_px < H:
        shifted[band_y + shift_px :, :] = shifted[band_y : H - shift_px, :]
        # Flat bg blank where the divider / card head used to be.
        shifted[band_y : band_y + shift_px, :] = (16, 16, 17)
        Image.fromarray(shifted).save(out / "applied-blank-shift.png")
        print("wrote applied-blank-shift.png")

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
mock_show=design/stills/r3/windows/portrait-show.png
mock_applied=design/stills/r3/windows/portrait-applied.png
mock_access=design/stills/r3/windows/settings-access.png
mock_access_ax_off=design/stills/r3/windows/settings-access-ax-off.png
mock_access_mismatch=design/stills/r3/windows/settings-access-mismatch.png
mock_replies=design/stills/r3/windows/settings.png
mock_voice=design/stills/r3/windows/portrait-listening.png
mock_settings_input=design/stills/r3/windows/settings-input.png
fixture_settings_pre=design/stills/r3/windows/settings-input-pre-voice.png

run_one blank-bg "$out/blank-bg.png" portrait-dark "$mock_dark" || fail=1
run_one blank-black "$out/blank-black.png" portrait-dark "$mock_dark" || fail=1
if [[ -f "$out/light-invisible-place.png" ]]; then
  run_one light-invisible-place "$out/light-invisible-place.png" portrait-light "$mock_light" || fail=1
fi
run_one old-purple "$out/old-purple.png" portrait-dark "$mock_dark" || fail=1
run_one old-resized "$out/old-resized.png" portrait-dark "$mock_dark" || fail=1
run_one color-role-swap "$out/color-role-swap.png" portrait-dark "$mock_dark" || fail=1
if [[ -f "$out/coach-legacy-as-real.png" ]]; then
  run_one coach-legacy-as-real "$out/coach-legacy-as-real.png" settings-replies "$mock_replies" || fail=1
fi
if [[ -f "$out/applied-extra-notice.png" ]]; then
  run_one applied-extra-notice "$out/applied-extra-notice.png" applied "$mock_applied" || fail=1
fi
if [[ -f "$out/applied-blank-shift.png" ]]; then
  run_one applied-blank-shift "$out/applied-blank-shift.png" applied "$mock_applied" || fail=1
fi

# Idle Watching portrait must not pass as voice-composer (Listening + Release to send).
if [[ -f "$mock_voice" ]]; then
  run_one idle-as-voice-composer "$mock_dark" voice-composer "$mock_voice" || fail=1
fi
# Pre-PR Settings Input ("Proposed. Voice is not in the build yet.") must fail hold_help.
if [[ -f "$fixture_settings_pre" && -f "$mock_settings_input" ]]; then
  run_one settings-input-pre-voice "$fixture_settings_pre" settings-input "$mock_settings_input" || fail=1
fi

# Every element erasure from metrics must FAIL the gate.
while IFS= read -r real; do
  base="$(basename "$real" .png)"
  case "$base" in
    erase-portrait-dark-*)
      run_one "$base" "$real" portrait-dark "$mock_dark" || fail=1
      ;;
    erase-show-line-*)
      run_one "$base" "$real" show-line "$mock_show" || fail=1
      ;;
    erase-applied-*)
      run_one "$base" "$real" applied "$mock_applied" || fail=1
      ;;
    erase-settings-access-ax-off-*)
      run_one "$base" "$real" settings-access-ax-off "$mock_access_ax_off" || fail=1
      ;;
    erase-settings-access-mismatch-*)
      run_one "$base" "$real" settings-access-mismatch "$mock_access_mismatch" || fail=1
      ;;
    erase-settings-access-*)
      run_one "$base" "$real" settings-access "$mock_access" || fail=1
      ;;
    erase-voice-composer-*)
      run_one "$base" "$real" voice-composer "$mock_voice" || fail=1
      ;;
    erase-settings-input-*)
      run_one "$base" "$real" settings-input "$mock_settings_input" || fail=1
      ;;
  esac
done < <(find "$out" -maxdepth 1 -name 'erase-*.png' | sort)

exit "$fail"
