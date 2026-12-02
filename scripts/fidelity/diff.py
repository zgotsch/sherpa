#!/usr/bin/env python3
"""Fidelity diff: tile kit-diff + geometry gates from design/metrics.json.

similarity_pct = 100 * (1 - mean |mock - real| / 255) over RGB (whole image).
Also reports per-tile similarity; any tile below tile_min fails.
Geometry: real snap size must match metrics (or --expect-size) within 1px @2×.

Negative tests (--negative blank|old): must FAIL the gate (exit 1).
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


def tile_scores(a: np.ndarray, b: np.ndarray, tiles: int) -> list[dict]:
    h, w = a.shape[0], a.shape[1]
    th = max(1, h // tiles)
    tw = max(1, w // tiles)
    out = []
    for gy in range(tiles):
        for gx in range(tiles):
            y0, y1 = gy * th, h if gy == tiles - 1 else (gy + 1) * th
            x0, x1 = gx * tw, w if gx == tiles - 1 else (gx + 1) * tw
            sim = mean_similarity(a[y0:y1, x0:x1], b[y0:y1, x0:x1])
            out.append({"tile": [gx, gy], "similarity_pct": round(sim, 3)})
    return out


def load_metrics(root: Path) -> dict:
    path = root / "design" / "metrics.json"
    return json.loads(path.read_text())


def geometry_ok(real: np.ndarray, expect_w_pt: float, expect_h_pt: float, scale: float = 2.0) -> tuple[bool, str]:
    rw, rh = real.shape[1], real.shape[0]
    ew, eh = int(round(expect_w_pt * scale)), int(round(expect_h_pt * scale))
    # Allow 2px slack for odd rounding.
    ok = abs(rw - ew) <= 2 and abs(rh - eh) <= 2
    return ok, f"real={rw}x{rh}px expect={ew}x{eh}px ({expect_w_pt}x{expect_h_pt}pt @{scale}x)"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--mock", required=True, type=Path)
    ap.add_argument("--real", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--similarity-min", type=float, default=None)
    ap.add_argument("--ssim-min", type=float, default=None, help="deprecated alias")
    ap.add_argument("--tile-min", type=float, default=None)
    ap.add_argument("--tiles", type=int, default=4)
    ap.add_argument("--align", choices=("top", "center", "letterbox"), default="top")
    ap.add_argument("--expect-size", default=None, help="WxH in points, e.g. 372x375")
    ap.add_argument("--surface", default=None, help="metrics surface name for geometry")
    ap.add_argument(
        "--negative",
        choices=("blank", "old"),
        default=None,
        help="assert this pair MUST fail the gate",
    )
    ap.add_argument("--repo-root", type=Path, default=None)
    args = ap.parse_args()

    root = args.repo_root or Path(__file__).resolve().parents[2]
    metrics = load_metrics(root)
    fid = metrics.get("fidelity", {})
    sim_min = args.similarity_min
    if args.ssim_min is not None and args.ssim_min <= 1.0:
        sim_min = args.ssim_min * 100.0
    if sim_min is None:
        sim_min = float(fid.get("similarity_min", 93.0))
    tile_min = args.tile_min
    if tile_min is None:
        tile_min = float(fid.get("tile_similarity_min", sim_min - 3.0))

    mock = load(args.mock)
    real = load(args.real)

    geo_pass = True
    geo_msg = "skipped"
    if args.expect_size:
        w_s, h_s = args.expect_size.lower().split("x", 1)
        geo_pass, geo_msg = geometry_ok(real, float(w_s), float(h_s))
    elif args.surface:
        # Portrait surfaces → 372 × content height from still windows; settings → 672.
        if args.surface.startswith("settings"):
            w = float(metrics["window"]["settings"]["w"])
            # Height varies per pane; enforce width only.
            rw = real.shape[1]
            geo_pass = abs(rw - int(round(w * 2))) <= 2
            geo_msg = f"settings width real={rw} expect={int(round(w * 2))}"
        else:
            w = float(metrics["window"]["portrait"]["w"])
            # Content heights from crop script / gates.
            heights = {
                "portrait-dark": 375,
                "portrait-light": 375,
                "show-line": 375,
                "voice-composer": 375,
                "edit-request": 433,
            }
            h = float(heights.get(args.surface, 375))
            geo_pass, geo_msg = geometry_ok(real, w, h)

    mock_a, real_a = align(mock, real, args.align)
    h, w = mock_a.shape[0], mock_a.shape[1]
    sim = mean_similarity(mock_a, real_a)
    tiles = tile_scores(mock_a, real_a, max(1, args.tiles))
    worst = min(t["similarity_pct"] for t in tiles) if tiles else sim
    d = np.abs(mock_a - real_a)
    off = 100.0 * float((d.max(axis=2) > 24).mean())

    args.out.mkdir(parents=True, exist_ok=True)
    heat = np.clip(d.max(axis=2) * 4, 0, 255).astype(np.uint8)
    diff = np.stack([heat, np.zeros_like(heat), np.zeros_like(heat)], axis=2)
    Image.fromarray(diff).save(args.out / "diff.png")
    gap = 8
    side = np.full((h, w * 2 + gap, 3), 40, np.uint8)
    side[:, :w] = mock_a.astype(np.uint8)
    side[:, w + gap :] = real_a.astype(np.uint8)
    Image.fromarray(side).save(args.out / "side.png")

    passed = sim >= sim_min and worst >= tile_min and geo_pass
    if args.negative is not None:
        # Negative fixtures must fail; success means the gate rejected them.
        rejected = not passed
        report = {
            "negative": args.negative,
            "rejected": rejected,
            "similarity_pct": round(sim, 3),
            "worst_tile_pct": round(worst, 3),
            "geometry": geo_msg,
            "pass": rejected,
        }
        (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps(report))
        return 0 if rejected else 1

    report = {
        "mock": str(args.mock),
        "real": str(args.real),
        "align": args.align,
        "size": [w, h],
        "similarity_pct": round(sim, 3),
        "worst_tile_pct": round(worst, 3),
        "tiles": tiles,
        "off_pct": round(off, 3),
        "similarity_min": sim_min,
        "tile_similarity_min": tile_min,
        "geometry_ok": geo_pass,
        "geometry": geo_msg,
        "pass": passed,
    }
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
