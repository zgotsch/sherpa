#!/usr/bin/env python3
"""Mock | real side-by-side for UI PR bodies."""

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
    if real.height != mock.height:
        ratio = mock.height / real.height
        real = real.resize(
            (max(1, int(real.width * ratio)), mock.height), Image.Resampling.LANCZOS
        )
    gap, label_h = 16, 28
    out = Image.new("RGB", (mock.width + gap + real.width, label_h + mock.height), (32, 33, 36))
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
