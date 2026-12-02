#!/usr/bin/env python3
"""Perceptual / SSIM-ish fidelity diff (Rune kit-diff style).

Compares mock still (left/reference) vs headless Rune snap (candidate).
Writes diff.png, side.png, and a JSON metrics line.

  python3 scripts/fidelity/diff.py \\
    --mock design/stills/r3/portrait.png \\
    --real dist/fidelity/portrait-dark.png \\
    --out dist/fidelity/portrait-dark \\
    --ssim-min 0.95

Exit 0 when similarity >= ssim-min (advisory surfaces may ignore exit code in CI
until they are listed under metrics.json fidelity.blocking_surfaces).
"""

from __future__ import annotations

import argparse
import json
import math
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


def ssim(a: np.ndarray, b: np.ndarray) -> float:
    """Mean SSIM over RGB channels (window-less luminance approx)."""
    # Match sizes
    h = min(a.shape[0], b.shape[0])
    w = min(a.shape[1], b.shape[1])
    a = a[:h, :w]
    b = b[:h, :w]
    c1 = (0.01 * 255) ** 2
    c2 = (0.03 * 255) ** 2
    scores = []
    for ch in range(3):
        x = a[:, :, ch]
        y = b[:, :, ch]
        mx, my = x.mean(), y.mean()
        vx, vy = x.var(), y.var()
        cov = ((x - mx) * (y - my)).mean()
        num = (2 * mx * my + c1) * (2 * cov + c2)
        den = (mx**2 + my**2 + c1) * (vx + vy + c2)
        scores.append(float(num / den) if den else 1.0)
    return sum(scores) / 3.0


def mean_similarity(a: np.ndarray, b: np.ndarray) -> float:
    h = min(a.shape[0], b.shape[0])
    w = min(a.shape[1], b.shape[1])
    a = a[:h, :w]
    b = b[:h, :w]
    d = np.abs(a - b)
    return 100.0 * (1.0 - float(d.mean()) / 255.0)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--mock", required=True, type=Path)
    ap.add_argument("--real", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--ssim-min", type=float, default=0.95)
    args = ap.parse_args()

    mock = load(args.mock)
    real = load(args.real)
    h = min(mock.shape[0], real.shape[0])
    w = min(mock.shape[1], real.shape[1])
    mock, real = mock[:h, :w], real[:h, :w]

    sim = mean_similarity(mock, real)
    score = ssim(mock, real)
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

    report = {
        "mock": str(args.mock),
        "real": str(args.real),
        "similarity_pct": round(sim, 3),
        "ssim": round(score, 4),
        "off_pct": round(off, 3),
        "ssim_min": args.ssim_min,
        "pass": score >= args.ssim_min,
    }
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))
    return 0 if report["pass"] else 1


if __name__ == "__main__":
    sys.exit(main())
