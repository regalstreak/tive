#!/usr/bin/env python3
"""Draws the app icon: a disc with three rising bars.

    scripts/draw-icon.py mac out.png        the tile of a Mac app, with its margin
    scripts/draw-icon.py full out.png       edge to edge, for a phone to crop
    scripts/draw-icon.py mark out.png       only the mark, see-through
"""
import sys
from PIL import Image, ImageDraw, ImageFilter

SIZE, SCALE = 1024, 4
N = SIZE * SCALE


def gradient(top, bottom, size):
    column = Image.new("RGB", (1, size))
    for y in range(size):
        t = y / (size - 1)
        column.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(top, bottom)))
    return column.resize((size, size))


def squircle(box, power=5.0):
    """Apple's rounded square is a superellipse rather than arcs."""
    from math import copysign, cos, pi, sin

    x0, y0, x1, y1 = box
    cx, cy, rx, ry = (x0 + x1) / 2, (y0 + y1) / 2, (x1 - x0) / 2, (y1 - y0) / 2
    bend = lambda v: copysign(abs(v) ** (2 / power), v)
    points = [(cx + rx * bend(cos(a)), cy + ry * bend(sin(a))) for a in (i * 2 * pi / 1440 for i in range(1440))]
    mask = Image.new("L", (N, N), 0)
    ImageDraw.Draw(mask).polygon(points, fill=255)
    return mask


def mark(diameter):
    """The disc with its bars cut out, but for the tallest, which is blue."""
    r, c = diameter / 2, N / 2
    disc = Image.new("L", (N, N), 0)
    ImageDraw.Draw(disc).ellipse((c - r, c - r, c + r, c + r), fill=255)
    width, gap = diameter * 0.205, diameter * 0.103
    base = c + r * 0.62
    bars, blue = Image.new("L", (N, N), 0), Image.new("L", (N, N), 0)
    for i, height in enumerate((0.34, 0.58, 0.82)):
        x = c + (i - 1) * (width + gap) - width / 2
        box = (x, base - diameter * height, x + width, base)
        ImageDraw.Draw(blue if i == 2 else bars).rounded_rectangle(box, radius=width / 2, fill=255)
    out = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    out.paste(gradient((255, 255, 255), (206, 208, 218), N), (0, 0), disc)
    clear = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    out.paste(clear, (0, 0), Image.composite(bars, Image.new("L", (N, N), 0), disc))
    out.paste(gradient((104, 176, 255), (20, 104, 240), N), (0, 0), Image.composite(blue, Image.new("L", (N, N), 0), disc))
    return out


kind, path = sys.argv[1:3]
if kind == "mark":
    icon = mark(N * 0.92)
else:
    tile = gradient((44, 45, 51), (12, 12, 15), N).convert("RGBA")
    icon = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    if kind == "mac":
        edge = N * 100 / 1024
        shape = squircle((edge, edge, N - edge, N - edge))
        shadow = Image.new("RGBA", (N, N), (0, 0, 0, 0))
        shadow.paste((0, 0, 0, 90), (0, round(N * 0.010)), shape)
        icon.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(N * 0.010)))
        # A lit upper edge, which gives the dark tile its outline.
        icon.paste((255, 255, 255, 255), (0, 0), shape.point(lambda v: v * 0.16))
        rim = N * 2.2 / 1024
        icon.paste(tile, (0, 0), squircle((edge + rim, edge + rim, N - edge - rim, N - edge - rim)))
        icon.alpha_composite(mark(N * 0.47))
    else:
        icon.paste(tile, (0, 0))
        icon.alpha_composite(mark(N * 0.44))
icon.resize((SIZE, SIZE), Image.LANCZOS).save(path)
