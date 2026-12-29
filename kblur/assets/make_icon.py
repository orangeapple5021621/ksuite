"""Draws kblur.ico (pointer with a blur trail) and kblur-off.ico (dim, no trail).

Usage: python assets/make_icon.py [preview.png]
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageChops, ImageDraw, ImageFilter

HERE = Path(__file__).parent
CANVAS = 1024
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
POINTER = [(0, 0), (0, 23), (5.4, 18), (9.3, 26.8), (13.4, 25), (9.6, 16.4), (16.6, 16)]


def pointer_mask(height, tip, rounding):
    """Pointer with softened corners; `tip` is in canvas pixels."""
    scale = height / 26.8
    mask = Image.new("L", (CANVAS, CANVAS))
    ImageDraw.Draw(mask).polygon([(tip[0] + x * scale, tip[1] + y * scale) for x, y in POINTER], fill=255)
    soft = mask.filter(ImageFilter.GaussianBlur(rounding))
    return soft.point(lambda v: min(255, max(0, (v - 108) * 7)))


def smear(mask, reach, strength):
    """The same idea as the app: many copies along the path, fading with age."""
    source = np.asarray(mask, dtype=np.float32) / 255
    total = np.zeros_like(source)
    steps = reach // 4
    for i in range(steps):
        shift = i * 4
        life = 1 - i / steps
        moved = source[: CANVAS - shift, : CANVAS - shift]
        total[shift:, shift:] = np.maximum(total[shift:, shift:], moved * life**1.6)
    return Image.fromarray((total * strength * 255).astype(np.uint8))


def tile(radius, inset):
    shape = Image.new("L", (CANVAS, CANVAS))
    box = (inset, inset, CANVAS - inset, CANVAS - inset)
    ImageDraw.Draw(shape).rounded_rectangle(box, radius, fill=255)
    ramp = np.linspace(46, 12, CANVAS, dtype=np.float32)[:, None].repeat(CANVAS, 1)
    face = Image.fromarray(np.stack([ramp, ramp, ramp * 1.12], -1).astype(np.uint8))
    rim = Image.new("L", (CANVAS, CANVAS))
    ImageDraw.Draw(rim).rounded_rectangle(box, radius, outline=70, width=10)
    face.paste((255, 255, 255), mask=rim)
    face.putalpha(shape)
    return face, shape


def draw(size, on):
    """Small sizes swap the tile for a larger, outlined pointer so it stays readable."""
    small = size <= 24
    if small:
        image = Image.new("RGBA", (CANVAS, CANVAS))
        clip = Image.new("L", (CANVAS, CANVAS), 255)
        tip, height, rounding = (80 if on else 220, 80), 760, 10
    else:
        image, clip = tile(225, 24)
        tip, height, rounding = (235, 190) if on else (350, 210), 560, 12
    pointer = pointer_mask(height, tip, rounding)
    if on:
        trail = ImageChops.multiply(smear(pointer, 400, 0.8 if small else 0.55), clip)
        glow = Image.new("RGBA", image.size, (255, 255, 255, 0))
        glow.putalpha(trail)
        image = Image.alpha_composite(image, glow)
        edge = pointer.filter(ImageFilter.GaussianBlur(22)).point(lambda v: int(v * 0.75))
        shade = Image.new("RGBA", image.size, (8, 8, 12, 0))
        shade.putalpha(ImageChops.multiply(edge, clip))
        image = Image.alpha_composite(image, shade)
    if small:
        outline = Image.new("RGBA", image.size, (14, 14, 18, 0))
        outline.putalpha(pointer.filter(ImageFilter.GaussianBlur(40)).point(lambda v: min(255, v * 9)))
        image = Image.alpha_composite(image, outline)
    body = Image.new("RGBA", image.size, (255, 255, 255, 0) if on else (140, 140, 145, 0))
    body.putalpha(pointer)
    return Image.alpha_composite(image, body).resize((size, size), Image.LANCZOS)


def preview(path):
    sheet = Image.new("RGB", (1420, 640), (32, 32, 32))
    ImageDraw.Draw(sheet).rectangle((0, 320, 1420, 640), fill=(235, 235, 235))
    for row in range(2):
        x = 20
        for size in [256, 128, 64, 48, 32, 24, 16]:
            zoom = 4 if size <= 24 else 1
            for on in (True, False) if size != 256 else (True,):
                icon = draw(size, on).resize((size * zoom, size * zoom), Image.NEAREST)
                sheet.paste(icon, (x, row * 320 + 30), icon)
                x += size * zoom + 12
    sheet.save(path)


if __name__ == "__main__":
    for name, on in (("kblur.ico", True), ("kblur-off.ico", False)):
        frames = [draw(size, on) for size in SIZES]
        frames[-1].save(HERE / name, sizes=[(s, s) for s in SIZES], append_images=frames[:-1])
    if len(sys.argv) > 1:
        preview(sys.argv[1])
