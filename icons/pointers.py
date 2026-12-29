"""pointers.py: draws the suite's mouse pointers into the folder `pointers`, in every size that Windows asks for.

A shape is a function that tells how far each point is from its edge, less than 0 inside. All lengths are in
pixels of the smallest size, 32."""

import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

SIZES = (32, 48, 64, 96)
MOVING_SIZES = (32, 48, 64)
FRAMES = 24
WHITE, BLACK, ORANGE, RED = (255, 255, 255), (16, 16, 20), (255, 122, 26), (240, 68, 62)
EDGE = 1.25


class Picture:
    def __init__(self, size):
        self.size, self.zoom = size, size / 32
        at = (np.arange(size) + 0.5) / self.zoom
        self.x, self.y = np.meshgrid(at, at)
        self.pixels = np.zeros((size, size, 4))

    def cover(self, distance):
        return np.clip(0.5 - distance * self.zoom, 0, 1)

    def fill(self, distance, color):
        part = self.cover(distance)[..., None]
        ink = np.array([*color, 255]) / 255
        self.pixels = self.pixels * (1 - part) + ink * part

    def shape(self, distance, inside=WHITE):
        """White, with a black edge around it."""
        self.fill(distance - EDGE, BLACK)
        self.fill(distance, inside)

    def finish(self):
        """Lays a soft shadow below everything."""
        solid = np.clip(self.pixels, 0, 1)
        shadow = Image.fromarray((solid[..., 3] * 255).round().astype(np.uint8))
        shadow = shadow.filter(ImageFilter.GaussianBlur(1.1 * self.zoom))
        down = round(0.9 * self.zoom)
        shade = np.zeros((self.size, self.size))
        shade[down:, :] = np.asarray(shadow)[: self.size - down, :] / 255 * 0.34
        alpha = solid[..., 3] + shade * (1 - solid[..., 3])
        color = solid[..., :3] / np.maximum(alpha, 1e-6)[..., None]
        whole = np.dstack([np.clip(color, 0, 1), alpha])
        return Image.fromarray((whole * 255).round().astype(np.uint8), "RGBA")


def capsule(p, a, b, radius):
    """A line with round ends."""
    px, py, bx, by = p.x - a[0], p.y - a[1], b[0] - a[0], b[1] - a[1]
    part = np.clip((px * bx + py * by) / max(bx * bx + by * by, 1e-9), 0, 1)
    return np.hypot(px - bx * part, py - by * part) - radius


def circle(p, centre, radius):
    return np.hypot(p.x - centre[0], p.y - centre[1]) - radius


def polygon(p, points, round_by=0.0):
    """Points are where the corners would be; `round_by` softens them outwards."""
    nearest, inside = np.full(p.x.shape, np.inf), np.zeros(p.x.shape, bool)
    for (ax, ay), (bx, by) in zip(points, points[1:] + points[:1]):
        nearest = np.minimum(nearest, capsule(p, (ax, ay), (bx, by), 0))
        with np.errstate(divide="ignore", invalid="ignore"):
            crosses = (ay > p.y) != (by > p.y)
            inside ^= crosses & (p.x < (bx - ax) * (p.y - ay) / ((by - ay) or 1e-9) + ax)
    return np.where(inside, -nearest, nearest) - round_by


def union(*shapes):
    return np.minimum.reduce(shapes)


def turned(p, angle, centre=(16, 16)):
    """The same place, seen from a picture that is turned."""
    q = Picture.__new__(Picture)
    q.size, q.zoom, q.pixels = p.size, p.zoom, p.pixels
    c, s = np.cos(np.radians(angle)), np.sin(np.radians(angle))
    dx, dy = p.x - centre[0], p.y - centre[1]
    q.x, q.y = centre[0] + dx * c + dy * s, centre[1] - dx * s + dy * c
    return q


BADGE = (21.4, 9.4)


def arrow(p):
    p.shape(polygon(p, [(2.7, 3.9), (2.7, 20.6), (7.5, 16.3), (14.7, 15.2)], 0.7))


def badge(p, color):
    p.fill(circle(p, BADGE, 7.4), color)


def help_(p):
    arrow(p)
    badge(p, ORANGE)
    x, y = BADGE
    turn = np.degrees(np.arctan2(p.y - (y - 1.7), p.x - x))
    ring = np.abs(np.hypot(p.x - x, p.y - (y - 1.7)) - 2.1) - 0.85
    p.fill(np.where((turn > 88) & (turn < 180), 9, ring), WHITE)
    p.fill(union(capsule(p, (x, y + 0.5), (x, y + 1.4), 0.85), circle(p, (x - 2.1, y - 1.7), 0.85), circle(p, (x, y + 3.9), 1.05)), WHITE)


def no(p):
    arrow(p)
    badge(p, RED)
    x, y = BADGE
    p.fill(union(capsule(p, (x - 2.5, y - 2.5), (x + 2.5, y + 2.5), 1.0), capsule(p, (x + 2.5, y - 2.5), (x - 2.5, y + 2.5), 1.0)), WHITE)


def spinner(p, centre, radius, at):
    """A round plate on which an arc runs round, growing and shrinking on the way."""
    p.fill(circle(p, centre, radius), WHITE)
    width, way = radius * 0.17, radius * 0.66
    long = 150 - 110 * np.cos(at * 2 * np.pi)
    start = at * 720 - long / 2 - 90
    turn = (np.degrees(np.arctan2(p.y - centre[1], p.x - centre[0])) - start) % 360
    end = lambda degrees: (centre[0] + way * np.cos(np.radians(degrees)), centre[1] + way * np.sin(np.radians(degrees)))
    ring = np.abs(np.hypot(p.x - centre[0], p.y - centre[1]) - way) - width
    p.fill(union(np.where(turn < long, ring, 99), circle(p, end(start), width), circle(p, end(start + long), width)), ORANGE)


def wait(p, at):
    spinner(p, (16, 16), 10.6, at)


def app_starting(p, at):
    arrow(p)
    spinner(p, BADGE, 7.4, at)


def thin(p, lines):
    """Black lines with a white edge, on whole pixels, so that they stay sharp when they are small."""
    wide = max(1, round(1.1 * p.zoom))
    sharp = lambda at: (round(at * p.zoom) + wide % 2 / 2) / p.zoom
    half, edge = wide / 2 / p.zoom, max(1, round(p.zoom)) / p.zoom
    box = lambda more: union(*[np.maximum(np.maximum(sharp(ax) - p.x, p.x - sharp(bx)), np.maximum(sharp(ay) - p.y, p.y - sharp(by))) - more for (ax, ay), (bx, by) in lines])
    p.fill(box(half + edge), WHITE)
    p.fill(box(half), BLACK)


def crosshair(p):
    thin(p, [((16, 5), (16, 27)), ((5, 16), (27, 16))])


def text(p):
    thin(p, [((16, 7), (16, 25)), ((13, 6), (15, 6)), ((17, 6), (19, 6)), ((13, 26), (15, 26)), ((17, 26), (19, 26))])


def pen(p):
    q = turned(p, -45, (3, 3))
    q.shape(union(polygon(q, [(3, 3.6), (0.8, 8.4), (5.2, 8.4)], 0.6), polygon(q, [(0.8, 8.4), (0.8, 22), (5.2, 22), (5.2, 8.4)], 0.6)))
    q.fill(polygon(q, [(3, 2.6), (1.9, 5.4), (4.1, 5.4)], 0.5), BLACK)
    q.fill(polygon(q, [(0.2, 18.4), (0.2, 19.2), (5.8, 19.2), (5.8, 18.4)], 0), BLACK)
    p.pixels = q.pixels


def head(p, tip, reach, half=3.4):
    """The head of an arrow that points up."""
    x, y = tip
    return polygon(p, [(x, y + 0.6), (x - half, y + reach), (x + half, y + reach)], 0.7)


def both_ways(p, angle):
    q = turned(p, angle)
    back = turned(q, 180)
    q.shape(union(head(q, (16, 4.6), 6.4), head(back, (16, 4.6), 6.4), capsule(q, (16, 10), (16, 22), 0.95)))
    p.pixels = q.pixels


def everywhere(p):
    ways = [turned(p, angle) for angle in (0, 90, 180, 270)]
    p.shape(union(*[head(way, (16, 3.0), 4.7, 2.9) for way in ways], capsule(p, (16, 9), (16, 23), 0.95), capsule(p, (9, 16), (23, 16), 0.95)))


def up(p):
    p.shape(union(head(p, (16, 3.4), 6.4), capsule(p, (16, 9), (16, 25.5), 0.95)))


def hand(p):
    fingers = [((11.2, 5.4), (11.2, 17)), ((14.9, 11.6), (14.9, 17)), ((18.5, 12.3), (18.5, 17)), ((21.8, 13.7), (21.8, 18))]
    palm = polygon(p, [(11.6, 16), (21.4, 16), (21.4, 19.4), (18.8, 23.4), (12.8, 23.4), (10.6, 20.4)], 1.9)
    thumb = union(capsule(p, (7.3, 15.7), (10.6, 20.2), 1.75), capsule(p, (10.6, 20.2), (12.6, 21), 1.9))
    p.shape(union(palm, thumb, *[capsule(p, top, foot, 1.75) for top, foot in fingers]))
    for x, top in ((13.05, 12.8), (16.7, 13.4), (20.2, 14.6)):
        p.fill(capsule(p, (x, top), (x, 16.6), 0.42), BLACK)


LOW_BADGE = (22.4, 22.4)


def pin(p):
    hand(p)
    x, y = LOW_BADGE
    p.fill(circle(p, LOW_BADGE, 6.8), ORANGE)
    p.fill(union(circle(p, (x, y - 1), 2.9), polygon(p, [(x - 2.5, y + 0.4), (x + 2.5, y + 0.4), (x, y + 4.0)], 0.3)), WHITE)
    p.fill(circle(p, (x, y - 1), 1.15), ORANGE)


def person(p):
    hand(p)
    x, y = LOW_BADGE
    p.fill(circle(p, LOW_BADGE, 6.8), ORANGE)
    shoulders = np.maximum(circle(p, (x, y + 4.6), 4.2), p.y - (y + 3.9))
    p.fill(union(circle(p, (x, y - 1.8), 2.0), np.maximum(shoulders, circle(p, LOW_BADGE, 5.6))), WHITE)


# Its name, what draws it, and the point that clicks.
POINTERS = [
    ("arrow", arrow, (2, 3)),
    ("help", help_, (2, 3)),
    ("crosshair", crosshair, (16, 16)),
    ("text", text, (16, 16)),
    ("pen", pen, (2, 2)),
    ("no", no, (2, 3)),
    ("down", lambda p: both_ways(p, 0), (16, 16)),
    ("across", lambda p: both_ways(p, 90), (16, 16)),
    ("falling", lambda p: both_ways(p, -45), (16, 16)),
    ("rising", lambda p: both_ways(p, 45), (16, 16)),
    ("everywhere", everywhere, (16, 16)),
    ("up", up, (16, 3)),
    ("hand", hand, (11, 4)),
    ("pin", pin, (11, 4)),
    ("person", person, (11, 4)),
]
MOVING = [("starting", app_starting, (2, 3)), ("wait", wait, (16, 16))]


def picture(draw, size, *more):
    p = Picture(size)
    draw(p, *more)
    return p.finish()


def cursor(images, spot):
    """The contents of a .cur file."""
    head, body, at = struct.pack("<HHH", 0, 2, len(images)), b"", 6 + 16 * len(images)
    for image in images:
        size = image.width
        rows = np.asarray(image)[::-1, :, [2, 1, 0, 3]]
        line = (size + 31) // 32 * 4
        mask = np.packbits(rows[..., 3] == 0, axis=1).tobytes()
        width = (size + 7) // 8
        mask = b"".join(mask[i * width : (i + 1) * width].ljust(line, b"\0") for i in range(size))
        data = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0) + rows.tobytes() + mask
        x, y = (int(part * size / 32) for part in spot)
        head += struct.pack("<BBBBHHII", size, size, 0, 0, x, y, len(data), at + len(body))
        body += data
    return head + body


def chunk(name, data):
    return name + struct.pack("<I", len(data)) + data + b"\0" * (len(data) % 2)


def moving(frames):
    """The contents of an .ani file, with a turn of 1.2 seconds. Its clock counts sixtieths of a second."""
    header = struct.pack("<9I", 36, len(frames), len(frames), 0, 0, 0, 0, 3, 1)
    body = b"ACON" + chunk(b"anih", header) + chunk(b"LIST", b"fram" + b"".join(chunk(b"icon", frame) for frame in frames))
    return chunk(b"RIFF", body)


def main():
    folder = Path(__file__).parent / "pointers"
    folder.mkdir(exist_ok=True)
    for name, draw, spot in POINTERS:
        (folder / f"{name}.cur").write_bytes(cursor([picture(draw, size) for size in SIZES], spot))
    for name, draw, spot in MOVING:
        frames = [cursor([picture(draw, size, at / FRAMES) for size in MOVING_SIZES], spot) for at in range(FRAMES)]
        (folder / f"{name}.ani").write_bytes(moving(frames))
    if len(sys.argv) > 1:
        sheet(sys.argv[1])


def sheet(out):
    """All of them on one picture, on light and dark, for looking at them."""
    shown = [(draw, ()) for _, draw, _ in POINTERS] + [(wait, (at,)) for at in (0.1, 0.45, 0.8)] + [(app_starting, (0.3,))]
    whole = Image.new("RGB", (8 * 210, 6 * 150), (244, 244, 247))
    for i, (draw, more) in enumerate(shown):
        x, y = i % 8 * 210, i // 8 * 150
        if (i // 8 + i) % 2:
            whole.paste((52, 54, 62), (x, y, x + 210, y + 150))
        small, large = picture(draw, 32, *more), picture(draw, 96, *more)
        whole.paste(small, (x + 10, y + 20), small)
        large_ = large.resize((144, 144), Image.LANCZOS)
        whole.paste(large_, (x + 56, y + 3), large_)
    row = 3
    for i, (draw, more) in enumerate(shown[:15]):
        pixels = picture(draw, 32, *more).resize((128, 128), Image.NEAREST)
        x, y = i % 8 * 210, (row + i // 8) * 150
        whole.paste((236, 236, 240) if (i // 8 + i) % 2 else (70, 74, 84), (x, y, x + 210, y + 150))
        whole.paste(pixels, (x + 40, y + 10), pixels)
    whole.save(out)


if __name__ == "__main__":
    main()
