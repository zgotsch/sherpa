#!/usr/bin/env python3
"""Fidelity diff: tiles + per-element regions + geometry from design/metrics.json.

Whole-image mean similarity alone is not enough — a flat dark bg can clear 95%.
Element regions with require_ink / per-region mins reject blanks and erasures.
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
    return json.loads((root / "design" / "metrics.json").read_text())


def geometry_ok(
    real: np.ndarray, expect_w_pt: float, expect_h_pt: float, scale: float = 2.0
) -> tuple[bool, str]:
    rw, rh = real.shape[1], real.shape[0]
    ew, eh = int(round(expect_w_pt * scale)), int(round(expect_h_pt * scale))
    ok = abs(rw - ew) <= 2 and abs(rh - eh) <= 2
    return ok, f"real={rw}x{rh}px expect={ew}x{eh}px ({expect_w_pt}x{expect_h_pt}pt @{scale}x)"


def pt_rect_to_px(rect_pt: list[float], scale: float = 2.0) -> tuple[int, int, int, int]:
    x, y, w, h = rect_pt
    return (
        int(round(x * scale)),
        int(round(y * scale)),
        int(round(w * scale)),
        int(round(h * scale)),
    )


def ink_ratio(img: np.ndarray, dark_bg: bool = True) -> float:
    """Fraction of pixels that look like UI ink (not flat background)."""
    if img.size == 0:
        return 0.0
    lum = img.mean(axis=2)
    if dark_bg:
        return float((lum > 40.0).mean())
    return float((lum < 215.0).mean())


def rgb_to_hues(img: np.ndarray) -> np.ndarray:
    """Return per-pixel hue in degrees [0, 360) for saturated ink pixels; NaN else."""
    rgb = img / 255.0
    r, g, b = rgb[:, :, 0], rgb[:, :, 1], rgb[:, :, 2]
    mx = np.maximum(np.maximum(r, g), b)
    mn = np.minimum(np.minimum(r, g), b)
    diff = mx - mn
    hue = np.full(mx.shape, np.nan, dtype=np.float64)
    sat = np.where(mx > 1e-6, diff / np.maximum(mx, 1e-6), 0.0)
    # Skip near-gray / near-black UI chrome.
    usable = (sat > 0.18) & (mx > 0.22)
    mask = usable & (mx == r) & (diff > 1e-6)
    hue[mask] = (60.0 * ((g[mask] - b[mask]) / diff[mask]) + 360.0) % 360.0
    mask = usable & (mx == g) & (diff > 1e-6)
    hue[mask] = (60.0 * ((b[mask] - r[mask]) / diff[mask]) + 120.0) % 360.0
    mask = usable & (mx == b) & (diff > 1e-6)
    hue[mask] = (60.0 * ((r[mask] - g[mask]) / diff[mask]) + 240.0) % 360.0
    return hue


def role_for_hue(hue: float) -> str | None:
    # Amber / person (~35–55°); indigo / Sherpa (~210–250°).
    if 20.0 <= hue <= 70.0:
        return "amber"
    if 200.0 <= hue <= 270.0:
        return "indigo"
    return None


def eval_color_roles(
    real: np.ndarray, roles: list[dict], scale: float = 2.0
) -> tuple[bool, list[dict]]:
    reports = []
    ok = True
    for spec in roles:
        name = spec.get("name", "role")
        role = spec.get("role")
        rect = spec.get("rect_pt")
        if role not in ("amber", "indigo") or not rect or len(rect) != 4:
            reports.append({"element": name, "ok": False, "error": "bad color_role spec"})
            ok = False
            continue
        x, y, w, h = pt_rect_to_px(rect, scale)
        patch = crop(real, x, y, w, h)
        if patch.size == 0:
            reports.append({"element": name, "ok": False, "error": "empty role crop"})
            ok = False
            continue
        hues = rgb_to_hues(patch)
        vals = hues[~np.isnan(hues)]
        if vals.size < 4:
            reports.append(
                {
                    "element": name,
                    "ok": False,
                    "error": "no saturated ink for role",
                    "expect": role,
                }
            )
            ok = False
            continue
        med = float(np.median(vals))
        got = role_for_hue(med)
        passed = got == role
        if not passed:
            ok = False
        reports.append(
            {
                "element": name,
                "ok": passed,
                "expect": role,
                "got": got,
                "median_hue": round(med, 1),
            }
        )
    return ok, reports


def crop(img: np.ndarray, x: int, y: int, w: int, h: int) -> np.ndarray:
    H, W = img.shape[0], img.shape[1]
    x0, y0 = max(0, x), max(0, y)
    x1, y1 = min(W, x + w), min(H, y + h)
    if x1 <= x0 or y1 <= y0:
        return img[0:0, 0:0]
    return img[y0:y1, x0:x1]


def eval_elements(
    mock: np.ndarray,
    real: np.ndarray,
    elements: dict,
    default_min: float,
    slack_pt: float,
    scale: float = 2.0,
) -> tuple[bool, list[dict]]:
    reports = []
    ok = True
    slack_px = int(round(slack_pt * scale))
    for name, spec in elements.items():
        rect = spec.get("rect_pt")
        if not rect or len(rect) != 4:
            reports.append({"element": name, "ok": False, "error": "missing rect_pt"})
            ok = False
            continue
        x, y, w, h = pt_rect_to_px(rect, scale)
        # Position must exist inside both images (slack on size only).
        if x < -slack_px or y < -slack_px:
            reports.append({"element": name, "ok": False, "error": "out of position"})
            ok = False
            continue
        if x + w > real.shape[1] + slack_px or y + h > real.shape[0] + slack_px:
            reports.append(
                {
                    "element": name,
                    "ok": False,
                    "error": "missing/out of position",
                    "rect_px": [x, y, w, h],
                    "real_size": [real.shape[1], real.shape[0]],
                }
            )
            ok = False
            continue
        m = crop(mock, x, y, w, h)
        r = crop(real, x, y, w, h)
        if m.size == 0 or r.size == 0 or m.shape != r.shape:
            # Allow 1px shape mismatch by trimming.
            hh = min(m.shape[0], r.shape[0]) if m.size and r.size else 0
            ww = min(m.shape[1], r.shape[1]) if m.size and r.size else 0
            if hh < 2 or ww < 2:
                reports.append({"element": name, "ok": False, "error": "empty crop"})
                ok = False
                continue
            m, r = m[:hh, :ww], r[:hh, :ww]
        sim = mean_similarity(m, r)
        min_sim = float(spec.get("min", default_min))
        require_ink = bool(spec.get("require_ink", False))
        forbid_ink = bool(spec.get("forbid_ink", False))
        dark_bg = bool(spec.get("dark_bg", True))
        ink = ink_ratio(r, dark_bg=dark_bg)
        ink_ok = True
        if require_ink and ink < 0.01:
            ink_ok = False
        if forbid_ink and ink >= 0.01:
            ink_ok = False
        # Flat erasure: real region nearly uniform while mock has structure.
        mock_std = float(m.std())
        real_std = float(r.std())
        real_lum = float(r.mean())
        washed = (not dark_bg) and mock_std > 8.0 and real_lum > 240.0 and real_std < 8.0
        erased = (mock_std > 8.0 and real_std < 3.0) or washed
        passed = sim >= min_sim and ink_ok and not erased
        if not passed:
            ok = False
        reports.append(
            {
                "element": name,
                "similarity_pct": round(sim, 3),
                "min": min_sim,
                "ink_ratio": round(ink, 4),
                "require_ink": require_ink,
                "forbid_ink": forbid_ink,
                "erased": erased,
                "ok": passed,
            }
        )
    return ok, reports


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
        default=None,
        help="assert this pair MUST fail the gate (any label)",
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
    elem_min = float(fid.get("element_similarity_min", 90.0))
    slack_pt = float(fid.get("element_slack_pt", 3.0))

    mock = load(args.mock)
    real = load(args.real)

    geo_pass = True
    geo_msg = "skipped"
    sizes = fid.get("surface_size_pt", {})
    if args.expect_size:
        w_s, h_s = args.expect_size.lower().split("x", 1)
        geo_pass, geo_msg = geometry_ok(real, float(w_s), float(h_s))
    elif args.surface and args.surface in sizes:
        w, h = sizes[args.surface]
        geo_pass, geo_msg = geometry_ok(real, float(w), float(h))
    elif args.surface and args.surface.startswith("settings"):
        w = float(metrics["window"]["settings"]["w"])
        h = float(metrics["window"]["settings"]["h"])  # SETTINGS_SIZE height 420
        geo_pass, geo_msg = geometry_ok(real, w, h)

    mock_a, real_a = align(mock, real, args.align)
    h, w = mock_a.shape[0], mock_a.shape[1]
    sim = mean_similarity(mock_a, real_a)
    tiles = tile_scores(mock_a, real_a, max(1, args.tiles))
    worst = min(t["similarity_pct"] for t in tiles) if tiles else sim
    d = np.abs(mock_a - real_a)
    off = 100.0 * float((d.max(axis=2) > 24).mean())

    elem_pass = True
    elem_reports: list[dict] = []
    elements_root = fid.get("elements", {})
    if args.surface and args.surface in elements_root:
        elem_pass, elem_reports = eval_elements(
            mock_a,
            real_a,
            elements_root[args.surface],
            elem_min,
            slack_pt,
        )

    role_pass = True
    role_reports: list[dict] = []
    roles_root = fid.get("color_roles", {})
    if args.surface and args.surface in roles_root:
        role_pass, role_reports = eval_color_roles(real_a, roles_root[args.surface])
        elem_reports.extend(role_reports)
        elem_pass = elem_pass and role_pass

    args.out.mkdir(parents=True, exist_ok=True)
    heat = np.clip(d.max(axis=2) * 4, 0, 255).astype(np.uint8)
    diff = np.stack([heat, np.zeros_like(heat), np.zeros_like(heat)], axis=2)
    Image.fromarray(diff).save(args.out / "diff.png")
    gap = 8
    side = np.full((h, w * 2 + gap, 3), 40, np.uint8)
    side[:, :w] = mock_a.astype(np.uint8)
    side[:, w + gap :] = real_a.astype(np.uint8)
    Image.fromarray(side).save(args.out / "side.png")

    passed = sim >= sim_min and worst >= tile_min and geo_pass and elem_pass and role_pass
    if args.negative is not None:
        rejected = not passed
        report = {
            "negative": args.negative,
            "rejected": rejected,
            "similarity_pct": round(sim, 3),
            "worst_tile_pct": round(worst, 3),
            "geometry": geo_msg,
            "elements": elem_reports,
            "color_roles_ok": role_pass,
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
        "elements_ok": elem_pass,
        "color_roles_ok": role_pass,
        "elements": elem_reports,
        "pass": passed,
    }
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
