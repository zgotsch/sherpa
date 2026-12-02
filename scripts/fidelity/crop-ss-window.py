#!/usr/bin/env python3
"""Crop Stageshow stills to the ss-window (exclude stage canvas/pad/legend/shadow).

Portrait windows are 372×375 (edit 372×433) per design-r3 gate notes.
Settings windows are 672pt wide with stage-derived height.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

import numpy as np
from PIL import Image

# Content-height (pt) from design/stills/r3/*.gate.txt framing lines.
PORTRAIT_H = {
    "portrait.png": 375,
    "portrait-light.png": 375,
    "portrait-listening.png": 375,
    "portrait-show.png": 397,
    "portrait-edit.png": 433,
}

# Stage width 720, pad 24 → window 672. Heights match metrics.json surface_size_pt
# (Window includes Appearance — do not crop it away).
SETTINGS_H = {
    "settings.png": 232,
    "settings-apps.png": 296,
    "settings-access.png": 176,
    "settings-input.png": 172,
    "settings-window.png": 260,
}


def crop_portrait(im: np.ndarray, height_pt: int, dark: bool) -> np.ndarray:
    if dark:
        content = im.mean(axis=2) < 80
    else:
        luma = im.mean(axis=2)
        content = (luma < 248) & (luma > 40)
    cols = np.where(content.mean(axis=0) > 0.02)[0]
    rows = np.where(content.mean(axis=1) > 0.02)[0]
    if len(cols) == 0 or len(rows) == 0:
        raise SystemExit("no content found")
    x0, x1 = int(cols[0]), int(cols[-1])
    y0 = int(rows[0])
    # Stage pad is 24pt → 48px @2×. Center a 744px (372pt) window in the stage band.
    cx = (x0 + x1) // 2
    nx0 = cx - 372
    ny0 = y0 + 48
    h = height_pt * 2
    w = 744
    return im[ny0 : ny0 + h, nx0 : nx0 + w]


def crop_settings(im: np.ndarray, height_pt: int) -> np.ndarray:
    content = im.mean(axis=2) < 80
    cols = np.where(content.mean(axis=0) > 0.01)[0]
    rows = np.where(content.mean(axis=1) > 0.01)[0]
    x0, y0 = int(cols[0]), int(rows[0])
    pad = 48
    return im[y0 + pad : y0 + pad + height_pt * 2, x0 + pad : x0 + pad + 672 * 2]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", type=Path, default=Path("design/stills/r3"))
    ap.add_argument("--out", type=Path, default=Path("design/stills/r3/windows"))
    ap.add_argument("--manifest", type=Path, default=None)
    args = ap.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    manifest = {}
    for name, h in PORTRAIT_H.items():
        path = args.src / name
        if not path.exists():
            continue
        im = np.asarray(Image.open(path).convert("RGB"))
        dark = "light" not in name
        crop = crop_portrait(im, h, dark)
        Image.fromarray(crop).save(args.out / name)
        manifest[name] = {"w_pt": crop.shape[1] / 2, "h_pt": crop.shape[0] / 2}
        print(f"{name}: {crop.shape[1]}x{crop.shape[0]} ({crop.shape[1]/2:.0f}x{crop.shape[0]/2:.0f}pt)")
    for name, h in SETTINGS_H.items():
        path = args.src / name
        if not path.exists():
            continue
        im = np.asarray(Image.open(path).convert("RGB"))
        crop = crop_settings(im, h)
        Image.fromarray(crop).save(args.out / name)
        manifest[name] = {"w_pt": crop.shape[1] / 2, "h_pt": crop.shape[0] / 2}
        print(f"{name}: {crop.shape[1]}x{crop.shape[0]} ({crop.shape[1]/2:.0f}x{crop.shape[0]/2:.0f}pt)")
    if args.manifest:
        args.manifest.write_text(json.dumps(manifest, indent=2) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
