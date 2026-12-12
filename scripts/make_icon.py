#!/usr/bin/env python3
"""Draw assets/icon.png (1024 px) to match assets/icon.svg, using Pillow only.

Then: npx tauri icon assets/icon.png -o src-tauri/icons   (makes the .ico, .icns and PNG sizes)
The design: an ember-to-gold waveform pulse inside a dark glass rounded square.
"""
from pathlib import Path
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
S = 4  # draw at 4x and shrink, for smooth edges
N = 1024 * S
BARS = [70, 120, 190, 290, 360, 250, 160, 230, 330, 210, 130, 80]  # half-heights, same as icon.svg
GOLD, EMBER = "#D9A441", "#E5573B"


def hexrgb(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5))


def lerp(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def main():
    a, b = hexrgb("#1a0c08"), hexrgb("#4a1f12")
    small = Image.new("RGBA", (256, 256))
    px = small.load()
    for y in range(256):
        for x in range(256):
            px[x, y] = lerp(a, b, (x + y) / 510) + (255,)
    bg = small.resize((N, N), Image.BILINEAR)
    mask = Image.new("L", (N, N), 0)
    ImageDraw.Draw(mask).rounded_rectangle([32 * S, 32 * S, 992 * S, 992 * S], radius=200 * S, fill=255)
    img = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    img.paste(bg, (0, 0), mask)
    # Glass sheen across the top.
    sheen = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    ImageDraw.Draw(sheen).polygon([(76 * S, 120 * S), (512 * S, 80 * S), (948 * S, 120 * S), (948 * S, 300 * S), (512 * S, 265 * S), (76 * S, 300 * S)], fill=(255, 255, 255, 15))
    img = Image.alpha_composite(img, Image.composite(sheen, Image.new("RGBA", (N, N)), mask))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([36 * S, 36 * S, 988 * S, 988 * S], radius=196 * S, outline=hexrgb(GOLD) + (90,), width=8 * S)
    n, x0, step, bw = len(BARS), 212, 600 / (len(BARS) - 1), 34
    g, e = hexrgb(GOLD), hexrgb(EMBER)
    for i, h in enumerate(BARS):
        x = x0 + i * step
        d.rounded_rectangle([(x - bw / 2) * S, (512 - h) * S, (x + bw / 2) * S, (512 + h) * S], radius=bw / 2 * S, fill=lerp(g, e, i / (n - 1)))
    out = img.resize((1024, 1024), Image.LANCZOS)
    (ROOT / "assets").mkdir(exist_ok=True)
    (ROOT / "public").mkdir(exist_ok=True)
    out.save(ROOT / "assets" / "icon.png")
    out.resize((256, 256), Image.LANCZOS).save(ROOT / "public" / "icon.png")
    print("wrote assets/icon.png and public/icon.png")


if __name__ == "__main__":
    main()
