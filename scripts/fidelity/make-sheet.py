#!/usr/bin/env python3
"""Mock | real side-by-side for UI PR bodies.

Top-aligns when heights differ (same as kit-diff --align top) so the composer
is not cropped off by scaling a taller real snap down to a short mock.
"""

from __future__ import annotations

import argparse
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--mock", required=True, type=Path)
    ap.add_argument("--real", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--label-mock", default="mock")
    ap.add_argument("--label-real", default="real")
    args = ap.parse_args()

    mock = Image.open(args.mock).convert("RGB")
    real = Image.open(args.real).convert("RGB")

    # Match widths (scale mock to real width if needed; keep aspect).
    if mock.width != real.width:
        nh = max(1, int(round(mock.height * (real.width / mock.width))))
        mock = mock.resize((real.width, nh), Image.Resampling.LANCZOS)

    h = max(mock.height, real.height)
    # Pad the shorter image at the bottom with near-black so top chrome lines up.
    def pad(img: Image.Image) -> Image.Image:
        if img.height == h:
            return img
        canvas = Image.new("RGB", (img.width, h), (16, 17, 18))
        canvas.paste(img, (0, 0))
        return canvas

    mock, real = pad(mock), pad(real)

    gap, label_h = 16, 28
    out = Image.new(
        "RGB",
        (mock.width + gap + real.width, label_h + h),
        (32, 33, 36),
    )
    draw = ImageDraw.Draw(out)
    font = ImageFont.load_default()
    draw.text((8, 8), args.label_mock, fill=(200, 200, 200), font=font)
    draw.text((mock.width + gap + 8, 8), args.label_real, fill=(200, 200, 200), font=font)
    out.paste(mock, (0, label_h))
    out.paste(real, (mock.width + gap, label_h))
    args.out.parent.mkdir(parents=True, exist_ok=True)
    out.save(args.out)
    print(args.out.resolve())


if __name__ == "__main__":
    main()
