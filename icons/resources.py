"""Writes the .res files that give each program its icon, version text and manifest."""
import os
import struct
import subprocess
import sys
from PIL import Image, ImageDraw, ImageFont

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


def version(name, description):
    fixed = struct.pack('<13I', 0xFEEF04BD, 0x10000, 0x10000, 0, 0x10000, 0, 0x3F, 0, 0x40004, 1, 0, 0, 0)
    fields = {'CompanyName': 'K Suite', 'FileDescription': description, 'FileVersion': '1.0', 'InternalName': name, 'ProductName': 'K Suite', 'ProductVersion': '1.0'}
    strings = b''.join(block(k, text(v)) for k, v in fields.items())
    table = block('StringFileInfo', children=block('040904b0', children=strings))
    language = block('VarFileInfo', children=block('Translation', struct.pack('<HH', 0x409, 0x4B0), is_text=False))
    return block('VS_VERSION_INFO', fixed, table + language, is_text=False)


def write(name, description, images):
    blobs = [encode(i) for i in images]
    group = struct.pack('<HHH', 0, 1, len(blobs)) + b''.join(e + struct.pack('<H', i) for i, e in enumerate(entries(images, blobs), 1))
    save(name, b''.join(resource(3, i, blob) for i, blob in enumerate(blobs, 1)) + resource(14, 1, group) + resource(16, 1, version(name, description)) + resource(24, 1, MANIFEST))


def write_library(name, description):
    save(name, resource(16, 1, version(name, description)))


def save(name, resources):
    start = struct.pack('<II', 0, 32) + struct.pack('<HHHH', 0xFFFF, 0, 0xFFFF, 0) + bytes(16)
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), name + '.res'), 'wb') as f:
        f.write(start + resources)


write('kshell', 'Bar and Start menu', [glyph(0xE8A9, n) for n in SIZES])
write('ktask', 'Task Manager', [glyph(0xEEA1, n) for n in SIZES])
write('knote', 'Notepad', [note(n) for n in SIZES])
write('kcalc', 'Calculator', [glyph(0xE8EF, n) for n in SIZES])
write('kterm', 'Terminal', [terminal(n) for n in SIZES])
write('kcord', 'Kcord', [chat(n) for n in SIZES])
write('kpaint', 'Paint', [paint(n) for n in SIZES])
write('kfiles', 'Files', [folder(n) for n in SIZES])
write('kmusic', 'Kify', [glyph(0xEC4F, n) for n in SIZES])
write('ksettings', 'Settings', [glyph(0xE713, n) for n in SIZES])
write('kcontrol', 'Control Panel', [levels(n) for n in SIZES])
write('ksound', 'Soundboard', [sound(n) for n in SIZES])
write('kprint', 'Print', [glyph(0xE749, n) for n in SIZES])
# It stands in many places, and nobody looks at it for long.
write('kway', 'K Suite in place of Windows', [glyph(0xE713, n) for n in SIZES if n <= 48])
write('ksnip', 'Snipping Tool', [glyph(0xE8C6, n) for n in SIZES])
write('kwall', 'Wallpaper', [glyph(0xE91B, n) for n in SIZES])
write('ksetup', 'K Suite', [fruit(n) for n in SIZES])
write_library('kdesk', "Files for the desktop's menu")
write_library('kpick', 'Files for opening and saving')
write_library('kmic', 'Soundboard for the microphone')
write_library('tangerine', 'Tangerine')
