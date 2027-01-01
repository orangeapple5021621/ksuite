"""Writes the .res files that give each program its icon, version text and manifest."""
import os
import struct
import subprocess
import sys
from PIL import Image, ImageChops, ImageDraw, ImageFont

sys.argv = [sys.argv[0], os.path.expandvars(r'%LOCALAPPDATA%\ksuite\icons')]
from build import SIZES, encode, entries, folder, save_ico

MANIFEST = b'''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings><longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware></windowsSettings></application>
</assembly>'''


def glyph(code, size):
    """A Segoe Fluent symbol in white on a dark rounded square."""
    s = size * 4
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    font = ImageFont.truetype(r'C:\Windows\Fonts\SegoeIcons.ttf', round(s * 0.54))
    draw.text((s / 2, s / 2), chr(code), font=font, fill=(255, 255, 255, 255), anchor='mm')
    return picture.resize((size, size), Image.LANCZOS)


def sound(size):
    """White sound bars on the suite's orange, placed on whole pixels so they stay sharp when small."""
    zoom = 8
    s = size * zoom
    shade = Image.new('RGBA', (1, s))
    for y in range(s):
        t = y / s
        shade.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip((255, 148, 61), (246, 100, 8))) + (255,))
    tile = Image.new('L', (s, s))
    ImageDraw.Draw(tile).rounded_rectangle((s * 0.05, s * 0.05, s * 0.95, s * 0.95), s * 0.23, fill=255)
    picture = Image.new('RGBA', (s, s))
    picture.paste(shade.resize((s, s)), mask=tile)

    heights = (0.22, 0.42, 0.62, 0.34, 0.18) if size >= 24 else (0.3, 0.62, 0.4)
    wide = max(2, round(size * 0.085))
    gap = max(1, round(size * 0.05))
    left = (size - wide * len(heights) - gap * (len(heights) - 1)) // 2
    draw = ImageDraw.Draw(picture)
    for i, height in enumerate(heights):
        tall = round(size * height / 2) * 2 + size % 2
        x, y = left + i * (wide + gap), (size - tall) // 2
        draw.rounded_rectangle((x * zoom, y * zoom, (x + wide) * zoom - 1, (y + tall) * zoom - 1), wide * zoom / 2, fill='white')
    return picture.resize((size, size), Image.LANCZOS)


def note(size):
    """A white sheet with lines of writing on the suite's dark square, the first one orange."""
    zoom = 8
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    wide, tall = round(size * 0.44 / 2) * 2 + size % 2, round(size * 0.56 / 2) * 2 + size % 2
    left, top = (size - wide) // 2, (size - tall) // 2
    draw.rounded_rectangle((left * zoom, top * zoom, (left + wide) * zoom - 1, (top + tall) * zoom - 1), size * 0.075 * zoom, fill='white')
    rows = (0.62, 1, 1, 0.8) if size >= 24 else (0.62, 1)
    thick = max(1, round(size * 0.045))
    edge = max(1, round(size * 0.09))
    step = (tall - edge * 2 - thick) / (len(rows) - 1) if size >= 24 else 2
    down = edge if size >= 24 else (tall - 3) // 2
    for i, share in enumerate(rows):
        x, y = left + edge, top + down + round(i * step)
        long = max(1, round((wide - edge * 2) * share))
        ink = (255, 122, 26, 255) if i == 0 else (186, 186, 192, 255)
        draw.rounded_rectangle((x * zoom, y * zoom, (x + long) * zoom - 1, (y + thick) * zoom - 1), thick * zoom / 2, fill=ink)
    return picture.resize((size, size), Image.LANCZOS)


def terminal(size):
    """An orange prompt and a white cursor on the suite's dark square."""
    zoom = 8
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    thick = max(2, round(size * 0.085))
    reach = round(size * 0.17)
    left, middle = round(size * 0.27), size // 2
    points = [(left * zoom, (middle - reach) * zoom), ((left + reach) * zoom, middle * zoom), (left * zoom, (middle + reach) * zoom)]
    draw.line(points, fill=(255, 122, 26, 255), width=thick * zoom, joint='curve')
    for x, y in (points[0], points[2]):
        draw.ellipse((x - thick * zoom / 2, y - thick * zoom / 2, x + thick * zoom / 2, y + thick * zoom / 2), fill=(255, 122, 26, 255))
    x, wide = round(size * 0.53), round(size * 0.23)
    y = middle + reach + thick // 2 - thick
    draw.rounded_rectangle((x * zoom, y * zoom, (x + wide) * zoom - 1, (y + thick) * zoom - 1), thick * zoom / 2, fill='white')
    return picture.resize((size, size), Image.LANCZOS)


def paint(size):
    """A white brush with orange colour on it, on the suite's dark square."""
    zoom = 8
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))

    def outline(*curves):
        points = []
        for a, b, c, d in curves:
            for i in range(24):
                t, u = i / 24, 1 - i / 24
                points.append(tuple((u**3 * a[k] + 3 * u * u * t * b[k] + 3 * u * t * t * c[k] + t**3 * d[k]) * s for k in (0, 1)))
        return points

    # The handle gets wider towards its end; the colour runs into a tip.
    draw.polygon(outline(((0.415, 0.505), (0.53, 0.36), (0.62, 0.27), (0.715, 0.195)), ((0.715, 0.195), (0.77, 0.155), (0.845, 0.23), (0.805, 0.285)), ((0.805, 0.285), (0.73, 0.38), (0.64, 0.47), (0.495, 0.585))), fill='white')
    draw.polygon(outline(((0.385, 0.54), (0.43, 0.55), (0.455, 0.575), (0.465, 0.62)), ((0.465, 0.62), (0.47, 0.76), (0.33, 0.83), (0.175, 0.77)), ((0.175, 0.77), (0.25, 0.74), (0.24, 0.70), (0.255, 0.645)), ((0.255, 0.645), (0.27, 0.575), (0.32, 0.54), (0.385, 0.54))), fill=(255, 122, 26, 255))
    return picture.resize((size, size), Image.LANCZOS)


def photo(size):
    """Two white hills under an orange sun on the suite's dark square."""
    zoom = 8
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    left, top, right, bottom = (round(size * part) * zoom for part in (0.2, 0.22, 0.8, 0.78))
    hills = Image.new('L', (s, s))
    cut = ImageDraw.Draw(hills)
    for x, y, reach in ((0.38, 0.45, 0.4), (0.64, 0.56, 0.3)):
        cut.polygon([(s * x, s * y), (s * (x + reach), s * (y + reach)), (s * (x - reach), s * (y + reach))], fill=255)
        cut.line([(s * (x - reach), s * (y + reach)), (s * x, s * y), (s * (x + reach), s * (y + reach))], fill=255, width=round(s * 0.05), joint='curve')
    frame = Image.new('L', (s, s))
    ImageDraw.Draw(frame).rounded_rectangle((left, top, right - 1, bottom - 1), s * 0.09, fill=255)
    picture.paste('white', mask=ImageChops.multiply(hills, frame))
    ring = max(3, round(size * 0.17)) * zoom / 2
    x, y = s * 0.67, s * 0.345
    draw.ellipse((x - ring, y - ring, x + ring - 1, y + ring - 1), fill=(255, 122, 26, 255))
    return picture.resize((size, size), Image.LANCZOS)


def film(size):
    """A white strip of film with an orange arrow on the suite's dark square."""
    zoom = 8
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    left, top, right, bottom = (round(size * part) * zoom for part in (0.2, 0.22, 0.8, 0.78))
    draw.rounded_rectangle((left, top, right - 1, bottom - 1), s * 0.09, fill='white')
    hole, count = max(1, round(size * 0.065)) * zoom, 4 if size >= 32 else 3
    for i in range(count):
        y = top + (bottom - top) * (i + 0.5) / count
        for x in (left + s * 0.075, right - s * 0.075):
            draw.rounded_rectangle((x - hole / 2, y - hole / 2, x + hole / 2 - 1, y + hole / 2 - 1), hole * 0.3, fill=(29, 29, 31, 255))
    x, y, reach = s * 0.515, (top + bottom) / 2, s * 0.13
    corners = [(x - reach * 0.75, y - reach), (x + reach, y), (x - reach * 0.75, y + reach)]
    draw.polygon(corners, fill=(255, 122, 26, 255))
    draw.line(corners + corners[:2], fill=(255, 122, 26, 255), width=round(s * 0.045), joint='curve')
    return picture.resize((size, size), Image.LANCZOS)


def chat(size):
    """A white speech bubble with three orange dots on the suite's dark square."""
    zoom = 8
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    left, top, right, bottom = (round(size * part) * zoom for part in (0.19, 0.22, 0.81, 0.67))
    draw.rounded_rectangle((left, top, right - 1, bottom - 1), (bottom - top) * 0.42, fill='white')
    draw.polygon([(left + s * 0.09, bottom - s * 0.09), (left + s * 0.26, bottom - 1), (left + s * 0.07, bottom + s * 0.105)], fill='white')
    dot, middle = max(2, round(size * 0.085)) * zoom / 2, (top + bottom) / 2
    for i in (-1, 0, 1):
        x = (left + right) / 2 + i * max(3, round(size * 0.135)) * zoom
        draw.ellipse((x - dot, middle - dot, x + dot - 1, middle + dot - 1), fill=(255, 122, 26, 255))
    return picture.resize((size, size), Image.LANCZOS)


def levels(size):
    """Three sliders on the suite's dark square, the middle one orange."""
    zoom = 8
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    left, wide = round(size * 0.22), size - 2 * round(size * 0.22)
    thick, knob = max(1, round(size * 0.055)), max(3, round(size * 0.155))
    step = max(knob + 1, round(size * 0.205))
    for i, at in enumerate((0.72, 0.28, 0.58)):
        middle = size / 2 + (i - 1) * step
        ink = (255, 122, 26, 255) if i == 1 else (255, 255, 255, 255)
        top = round(middle - thick / 2)
        draw.rounded_rectangle((left * zoom, top * zoom, (left + wide) * zoom - 1, (top + thick) * zoom - 1), thick * zoom / 2, fill=(110, 110, 118, 255))
        x, y = left + round((wide - knob) * at), top + thick / 2 - knob / 2
        draw.ellipse((x * zoom, y * zoom, (x + knob) * zoom - 1, (y + knob) * zoom - 1), fill=ink)
    return picture.resize((size, size), Image.LANCZOS)


def fruit(size):
    """The orange, as the browser's and the installer's own code draws it."""
    drawn = subprocess.run(['cargo', 'run', '-q', '-p', 'fruit', '--example', 'raw', '--', str(size)], cwd=os.path.dirname(os.path.dirname(os.path.abspath(__file__))), stdout=subprocess.PIPE, check=True)
    return Image.frombytes('RGBA', (size, size), drawn.stdout)


def aligned(data):
    return data + bytes(-len(data) % 4)


def resource(kind, name, data):
    head = struct.pack('<HHHH', 0xFFFF, kind, 0xFFFF, name) + struct.pack('<IHHII', 0, 0x1030, 1033, 0, 0)
    return aligned(struct.pack('<II', len(data), len(head) + 8) + head + data)


def text(value):
    return (value + '\0').encode('utf-16-le')


def block(key, value=b'', children=b'', is_text=True):
    body = aligned(struct.pack('<HHH', 0, 0, 0) + text(key))
    body = aligned(body + value) + children
    length = len(value) // 2 if is_text else len(value)
    return aligned(struct.pack('<HHH', len(body), length, int(is_text)) + body[6:])


def dial(size):
    """A white clock face on the suite's dark square, with one orange hand."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    middle, round_ = s / 2, s * 0.31
    draw.ellipse((middle - round_, middle - round_, middle + round_, middle + round_), fill='white')
    thick = max(zoom, s * 0.055)
    for (x, y), color in (((-0.13, -0.1), (29, 29, 31, 255)), ((0, -0.225), (255, 122, 26, 255))):
        end = (middle + x * s, middle + y * s)
        draw.line((middle, middle, *end), fill=color, width=round(thick))
        for at in ((middle, middle), end):
            draw.ellipse((at[0] - thick / 2, at[1] - thick / 2, at[0] + thick / 2, at[1] + thick / 2), fill=color)
    return picture.resize((size, size), Image.LANCZOS)


def book(size):
    """An open book with an orange page, on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    dark, white, orange, pale = (29, 29, 31, 255), (255, 255, 255, 255), (255, 148, 61, 255), (186, 186, 192, 255)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=dark)
    for side, fill in ((-1, white), (1, orange)):
        at = lambda x, y: (s * (0.5 + side * x), s * y)
        draw.polygon([at(0.02, 0.34), at(0.14, 0.26), at(0.31, 0.26), at(0.31, 0.68), at(0.14, 0.68), at(0.02, 0.76)], fill=fill)
        if size >= 24 and side < 0:
            for y in (0.36, 0.46, 0.56):
                draw.line([at(0.25, y), at(0.1, y + 0.03)], fill=pale, width=int(s * 0.04))
    return picture.resize((size, size), Image.LANCZOS)


def stick(size):
    """A note on the suite's dark square, with a corner that comes off."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    left, right, corner = s * 0.24, s * 0.76, s * 0.19
    paper = Image.new('L', (s, s))
    shape = ImageDraw.Draw(paper)
    shape.rounded_rectangle((left, left, right, right), s * 0.06, fill=255)
    shape.polygon([(right + 1, right - corner), (right + 1, right + 1), (right - corner, right + 1)], fill=0)
    picture.paste((255, 211, 92, 255), mask=paper)
    draw.polygon([(right, right - corner), (right - corner, right - corner), (right - corner, right)], fill=(255, 148, 61, 255))
    if size >= 24:
        thick = max(1, round(size * 0.045)) * zoom
        for i, long in enumerate((0.36, 0.28)):
            top = round(size * (0.35 + i * 0.12)) * zoom
            draw.rounded_rectangle((s * 0.32, top, s * (0.32 + long), top + thick), thick / 2, fill=(29, 29, 31, 255))
    return picture.resize((size, size), Image.LANCZOS)


def voice(size):
    """A wave that is recorded, on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    tall = (0.16, 0.36, 0.56, 0.28, 0.14) if size >= 24 else (0.24, 0.56, 0.24)
    thick = max(1, round(size * (0.07 if size >= 24 else 0.12))) * zoom
    step = max(2, round(size * (0.125 if size >= 24 else 0.2))) * zoom
    for i, long in enumerate(tall):
        x = s / 2 + (i - len(tall) // 2) * step
        colour = (255, 84, 73, 255) if i == len(tall) // 2 else (255, 255, 255, 255)
        draw.rounded_rectangle((x - thick / 2, s * (0.5 - long / 2), x + thick / 2, s * (0.5 + long / 2)), thick / 2, fill=colour)
    return picture.resize((size, size), Image.LANCZOS)


def lens(size):
    """A camera on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    draw.rounded_rectangle((s * 0.38, s * 0.26, s * 0.62, s * 0.42), s * 0.05, fill=(255, 255, 255, 255))
    draw.rounded_rectangle((s * 0.2, s * 0.33, s * 0.8, s * 0.73), s * 0.08, fill=(255, 255, 255, 255))
    for reach, colour in ((0.155, (29, 29, 31, 255)), (0.105, (64, 156, 255, 255))):
        draw.ellipse((s * (0.5 - reach), s * (0.53 - reach), s * (0.5 + reach), s * (0.53 + reach)), fill=colour)
    return picture.resize((size, size), Image.LANCZOS)


def letter(size):
    """Two letters on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    white, orange = (255, 255, 255, 255), (255, 148, 61, 255)
    thick = s * 0.085
    top, low, left, right = s * 0.27, s * 0.73, s * 0.17, s * 0.55
    middle = (left + right) / 2
    draw.polygon([(middle - thick * 0.55, top), (middle + thick * 0.55, top), (right, low), (right - thick * 1.1, low), (middle, top + s * 0.13), (left + thick * 1.1, low), (left, low)], fill=white)
    draw.rectangle((left + s * 0.09, s * 0.56, right - s * 0.09, s * 0.56 + thick * 0.85), fill=white)
    bowl = (s * 0.57, s * 0.43, s * 0.81, low + s * 0.005)
    draw.ellipse(bowl, fill=orange)
    draw.ellipse((bowl[0] + thick, bowl[1] + thick * 0.95, bowl[2] - thick * 0.75, bowl[3] - thick * 0.95), fill=(29, 29, 31, 255))
    draw.rectangle((bowl[2] - thick * 0.85, s * 0.44, bowl[2] + thick * 0.15, low), fill=orange)
    return picture.resize((size, size), Image.LANCZOS)


def far(size):
    """A screen with another one inside, on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    white, orange, dark = (255, 255, 255, 255), (255, 148, 61, 255), (29, 29, 31, 255)
    thick = s * 0.065
    draw.rounded_rectangle((s * 0.18, s * 0.23, s * 0.76, s * 0.62), s * 0.06, fill=white)
    draw.rounded_rectangle((s * 0.18 + thick, s * 0.23 + thick, s * 0.76 - thick, s * 0.62 - thick), s * 0.02, fill=dark)
    draw.rounded_rectangle((s * 0.32, s * 0.70, s * 0.50, s * 0.70 + thick), thick / 2, fill=white)
    draw.rounded_rectangle((s * 0.44, s * 0.41, s * 0.86, s * 0.76), s * 0.07, fill=dark)
    draw.rounded_rectangle((s * 0.48, s * 0.45, s * 0.82, s * 0.72), s * 0.05, fill=orange)
    return picture.resize((size, size), Image.LANCZOS)


def handed(size):
    """A phone with an arrow into it, on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    white, orange, dark = (255, 255, 255, 255), (255, 148, 61, 255), (29, 29, 31, 255)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=dark)
    thick = s * 0.06
    draw.rounded_rectangle((s * 0.42, s * 0.19, s * 0.78, s * 0.81), s * 0.08, fill=white)
    draw.rounded_rectangle((s * 0.42 + thick, s * 0.19 + thick, s * 0.78 - thick, s * 0.81 - thick), s * 0.03, fill=dark)
    draw.rectangle((s * 0.40, s * 0.29, s * 0.50, s * 0.71), fill=dark)
    for more, color in ((s * 0.04, dark), (0, orange)):
        y, half = s * 0.5, s * 0.045
        draw.rounded_rectangle((s * 0.18 - more, y - half - more, s * 0.52, y + half + more), half + more, fill=color)
        draw.polygon([(s * 0.47 - more, y - s * 0.14 - more * 1.6), (s * 0.64 + more * 1.5, y), (s * 0.47 - more, y + s * 0.14 + more * 1.6)], fill=color)
    return picture.resize((size, size), Image.LANCZOS)


def crew(size):
    """Three people, one of them lit, on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    dark = (29, 29, 31, 255)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=dark)
    gap = s * 0.035
    for x, y, zoomed, color in ((0.32, 0.50, 0.85, (255, 255, 255, 255)), (0.68, 0.50, 0.85, (255, 255, 255, 255)), (0.50, 0.44, 1.1, (255, 148, 61, 255))):
        head, wide, tall = s * 0.095 * zoomed, s * 0.165 * zoomed, s * 0.17 * zoomed
        x, y = s * x, s * y
        for more, paint in ((gap, dark), (0, color)):
            draw.ellipse((x - head - more, y - head * 2 - more, x + head + more, y + more), fill=paint)
            draw.rounded_rectangle((x - wide - more, y + s * 0.045 - more, x + wide + more, y + s * 0.045 + tall + more), tall * 0.62 + more, fill=paint)
    return picture.resize((size, size), Image.LANCZOS)


def parcel(size):
    """A parcel with an arrow into it, on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=(29, 29, 31, 255))
    white, orange = (255, 255, 255, 255), (255, 148, 61, 255)
    thick = s * 0.075
    for x in (0.22, 0.78):
        draw.rounded_rectangle((s * x - thick / 2, s * 0.50, s * x + thick / 2, s * 0.76), thick / 2, fill=white)
    draw.rounded_rectangle((s * 0.22 - thick / 2, s * 0.76 - thick, s * 0.78 + thick / 2, s * 0.76), thick / 2, fill=white)
    draw.rounded_rectangle((s * 0.5 - thick * 0.55, s * 0.22, s * 0.5 + thick * 0.55, s * 0.52), thick / 2, fill=orange)
    draw.polygon([(s * 0.35, s * 0.44), (s * 0.65, s * 0.44), (s * 0.5, s * 0.61)], fill=orange)
    return picture.resize((size, size), Image.LANCZOS)


def pen(size):
    """An orange pen on a white sheet, on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    dark, white, orange, pale = (29, 29, 31, 255), (255, 255, 255, 255), (255, 148, 61, 255), (186, 186, 192, 255)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=dark)
    draw.rounded_rectangle((s * 0.22, s * 0.2, s * 0.68, s * 0.8), s * 0.075, fill=white)
    if size >= 24:
        for y, right in ((0.32, 0.58), (0.43, 0.5), (0.54, 0.42)):
            draw.rounded_rectangle((s * 0.3, s * y, s * right, s * (y + 0.045)), s * 0.022, fill=pale)

    def stick(start, end, half, fill):
        """A bar on the rising diagonal; places are shares of the way from its tip to its top."""
        (x0, y0), (x1, y1) = (0.41, 0.69), (0.82, 0.28)
        at = lambda t, side: (s * (x0 + (x1 - x0) * t + side * half), s * (y0 + (y1 - y0) * t + side * half))
        draw.polygon([at(start, -1), at(end, -1), at(end, 1), at(start, 1)], fill=fill)

    edge = 0.035 if size >= 24 else 0.05
    stick(-0.02, 1.08, 0.065 + edge, dark)
    draw.polygon([(s * 0.41, s * 0.69), (s * (0.492 - 0.065), s * (0.608 - 0.065)), (s * (0.492 + 0.065), s * (0.608 + 0.065))], fill=orange)
    stick(0.2, 0.78, 0.065, orange)
    stick(0.84, 1, 0.065, orange)
    return picture.resize((size, size), Image.LANCZOS)


def sweep(size):
    """A white sheet with the orange light of a scanner across it, on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    dark, white, orange, pale = (29, 29, 31, 255), (255, 255, 255, 255), (255, 148, 61, 255), (186, 186, 192, 255)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=dark)
    draw.rounded_rectangle((s * 0.27, s * 0.19, s * 0.73, s * 0.81), s * 0.075, fill=white)
    if size >= 24:
        for y, right in ((0.3, 0.63), (0.4, 0.55)):
            draw.rounded_rectangle((s * 0.36, s * y, s * right, s * (y + 0.045)), s * 0.022, fill=pale)
    edge = 0.045 if size >= 24 else 0.06
    draw.rectangle((s * 0.2, s * (0.54 - edge), s * 0.8, s * (0.62 + edge)), fill=dark)
    draw.rounded_rectangle((s * 0.16, s * 0.54, s * 0.84, s * 0.62), s * 0.04, fill=orange)
    return picture.resize((size, size), Image.LANCZOS)


def bag(size):
    """A white bag with an orange arrow into it, on the suite's dark square."""
    zoom = 16
    s = size * zoom
    picture = Image.new('RGBA', (s, s))
    draw = ImageDraw.Draw(picture)
    dark, white, orange = (29, 29, 31, 255), (255, 255, 255, 255), (255, 148, 61, 255)
    draw.rounded_rectangle((s * 0.06, s * 0.06, s * 0.94, s * 0.94), s * 0.22, fill=dark)
    thick = s * (0.05 if size >= 24 else 0.07)
    draw.arc((s * 0.36, s * 0.17, s * 0.64, s * 0.49), 180, 360, fill=white, width=round(thick))
    draw.rounded_rectangle((s * 0.22, s * 0.34, s * 0.78, s * 0.82), s * 0.085, fill=white)
    half = s * (0.036 if size >= 24 else 0.05)
    draw.rounded_rectangle((s * 0.5 - half, s * 0.43, s * 0.5 + half, s * 0.62), half, fill=orange)
    draw.polygon([(s * 0.37, s * 0.57), (s * 0.63, s * 0.57), (s * 0.5, s * 0.72)], fill=orange)
    return picture.resize((size, size), Image.LANCZOS)


def version(name, description):
    fixed = struct.pack('<13I', 0xFEEF04BD, 0x10000, 0x10000, 0, 0x10000, 0, 0x3F, 0, 0x40004, 1, 0, 0, 0)
    fields = {'CompanyName': 'K Suite', 'FileDescription': description, 'FileVersion': '1.0', 'InternalName': name, 'ProductName': 'K Suite', 'ProductVersion': '1.0'}
    strings = b''.join(block(k, text(v)) for k, v in fields.items())
    table = block('StringFileInfo', children=block('040904b0', children=strings))
    language = block('VarFileInfo', children=block('Translation', struct.pack('<HH', 0x409, 0x4B0), is_text=False))
    return block('VS_VERSION_INFO', fixed, table + language, is_text=False)


def icon(number, images):
    """The installer may exchange the first icon of a program; the numbers of others have to stay clear of it."""
    blobs, first = [encode(i) for i in images], (number - 1) * 100 + 1
    group = struct.pack('<HHH', 0, 1, len(blobs)) + b''.join(e + struct.pack('<H', i) for i, e in enumerate(entries(images, blobs), first))
    return b''.join(resource(3, i, blob) for i, blob in enumerate(blobs, first)) + resource(14, number, group)


def write(name, description, *icons):
    pictures = b''.join(icon(number, images) for number, images in enumerate(icons, 1))
    save(name, pictures + resource(16, 1, version(name, description)) + resource(24, 1, MANIFEST))


def write_library(name, description):
    save(name, resource(16, 1, version(name, description)))


def save(name, resources):
    start = struct.pack('<II', 0, 32) + struct.pack('<HHHH', 0xFFFF, 0, 0xFFFF, 0) + bytes(16)
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), name + '.res'), 'wb') as f:
        f.write(start + resources)


write('kshell', 'Bar and Start menu', [glyph(0xE8A9, n) for n in SIZES])
write('ktask', 'Task Manager', [glyph(0xEEA1, n) for n in SIZES])
write('kwrite', 'Write', [pen(n) for n in SIZES])
write('kread', 'Reader', [book(n) for n in SIZES])
write('knote', 'Notepad', [note(n) for n in SIZES])
write('kcalc', 'Calculator', [glyph(0xE8EF, n) for n in SIZES])
write('kclock', 'Clock', [dial(n) for n in SIZES])
write('kfont', 'Font', [letter(n) for n in SIZES])
write('kremote', 'Remote Desktop', [far(n) for n in SIZES])
write('khelp', 'Quick Help', [crew(n) for n in SIZES])
write('ksend', 'Quick Send', [handed(n) for n in SIZES])
write('kapp', 'App Installer', [parcel(n) for n in SIZES])
write('kget', 'Get', [bag(n) for n in SIZES])
write('kpage', 'Scan', [sweep(n) for n in SIZES])
write('kcam', 'Camera', [lens(n) for n in SIZES])
write('krec', 'Recorder', [voice(n) for n in SIZES])
write('kstick', 'Sticky Notes', [stick(n) for n in SIZES])
write('kterm', 'Terminal', [terminal(n) for n in SIZES])
write('kcord', 'Kcord', [chat(n) for n in SIZES])
write('kpaint', 'Paint', [paint(n) for n in SIZES])
write('kfiles', 'Files', [folder(n) for n in SIZES], [folder(n) for n in SIZES])
write('kmusic', 'Kify', [glyph(0xEC4F, n) for n in SIZES])
write('ksettings', 'Settings', [glyph(0xE713, n) for n in SIZES])
write('kcontrol', 'Control Panel', [levels(n) for n in SIZES])
write('ksound', 'Soundboard', [sound(n) for n in SIZES])
write('kprint', 'Print', [glyph(0xE749, n) for n in SIZES])
# It stands in many places, and nobody looks at it for long.
write('kway', 'K Suite in place of Windows', [glyph(0xE713, n) for n in SIZES if n <= 48])
write('kview', 'Photos', [photo(n) for n in SIZES])
write('kplay', 'Player', [film(n) for n in SIZES])
write('ksnip', 'Snipping Tool', [glyph(0xE8C6, n) for n in SIZES])
write('kwall', 'Wallpaper', [glyph(0xE91B, n) for n in SIZES])
write('kguard', 'K Suite Guard', [glyph(0xEA18, n) for n in SIZES])
write('kscan', 'Reader of K Suite Guard', [glyph(0xEA18, n) for n in SIZES])
write('ksetup', 'K Suite', [fruit(n) for n in SIZES])
write_library('kdesk', "Files for the desktop's menu")
write_library('kpick', 'Files for opening and saving')
write_library('kmic', 'Soundboard for the microphone')
write_library('kamsi', 'Scripts for K Suite Guard')
write_library('tangerine', 'Tangerine')
