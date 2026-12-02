#!/usr/bin/env python3
"""Fidelity diff using the Rune kit-diff similarity model.

similarity_pct = 100 * (1 - mean |mock - real| / 255) over RGB.
Optional global SSIM is reported but the gate uses similarity_pct (kit-diff).

  python3 scripts/fidelity/diff.py \\
    --mock design/stills/r3/windows/portrait.png \\
    --real dist/fidelity/portrait-dark.png \\
    --out dist/fidelity/portrait-dark \\
    --similarity-min 93
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

try:
    import numpy as np
    from PIL import Image
except ImportError as e:  # pragma: no cover
    print("need pillow + numpy:", e, file=sys.stderr)
    sys.exit(2)


def load(path: Path) -> np.ndarray:
    return np.asarray(Image.open(path).convert("RGB"), dtype=np.float64)


def align(mock: np.ndarray, real: np.ndarray, mode: str) -> tuple[np.ndarray, np.ndarray]:
    mw, mh = mock.shape[1], mock.shape[0]
    rw, rh = real.shape[1], real.shape[0]
    if mw != rw:
        scale = rw / mw
        nh = max(1, int(round(mh * scale)))
        mock_img = Image.fromarray(mock.astype(np.uint8)).resize(
            (rw, nh), Image.Resampling.LANCZOS
        )
        mock = np.asarray(mock_img, dtype=np.float64)
        mh = nh
    if mode == "top":
        h = min(mh, rh)
        return mock[:h], real[:h]
    if mode == "letterbox":
        h = max(mh, rh)
        canvas_m = np.zeros((h, rw, 3), dtype=np.float64)
        canvas_r = np.zeros((h, rw, 3), dtype=np.float64)
        canvas_m[:mh] = mock
        canvas_r[:rh] = real
        return canvas_m, canvas_r
    h = min(mh, rh)
    my0 = max(0, (mh - h) // 2)
    ry0 = max(0, (rh - h) // 2)
    return mock[my0 : my0 + h], real[ry0 : ry0 + h]


def mean_similarity(a: np.ndarray, b: np.ndarray) -> float:
    d = np.abs(a - b)
    return 100.0 * (1.0 - float(d.mean()) / 255.0)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--mock", required=True, type=Path)
    ap.add_argument("--real", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--similarity-min", type=float, default=93.0)
    ap.add_argument("--ssim-min", type=float, default=None, help="deprecated alias")
    ap.add_argument("--align", choices=("top", "center", "letterbox"), default="top")
    args = ap.parse_args()
    # Back-compat: older callers passed --ssim-min 0.95 meaning ~95% kit-diff.
    if args.ssim_min is not None and args.ssim_min <= 1.0:
        args.similarity_min = args.ssim_min * 100.0

    mock = load(args.mock)
    real = load(args.real)
    mock, real = align(mock, real, args.align)
    h, w = mock.shape[0], mock.shape[1]

    sim = mean_similarity(mock, real)
    d = np.abs(mock - real)
    off = 100.0 * float((d.max(axis=2) > 24).mean())

    args.out.mkdir(parents=True, exist_ok=True)
    heat = np.clip(d.max(axis=2) * 4, 0, 255).astype(np.uint8)
    diff = np.stack([heat, np.zeros_like(heat), np.zeros_like(heat)], axis=2)
    Image.fromarray(diff).save(args.out / "diff.png")
    gap = 8
    side = np.full((h, w * 2 + gap, 3), 40, np.uint8)
    side[:, :w] = mock.astype(np.uint8)
    side[:, w + gap :] = real.astype(np.uint8)
    Image.fromarray(side).save(args.out / "side.png")

    passed = sim >= args.similarity_min
    report = {
        "mock": str(args.mock),
        "real": str(args.real),
        "align": args.align,
        "size": [w, h],
        "similarity_pct": round(sim, 3),
        "off_pct": round(off, 3),
        "similarity_min": args.similarity_min,
        "pass": passed,
    }
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
