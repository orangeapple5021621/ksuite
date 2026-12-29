"""Draws the white folder and archive icons and packs them for Explorer and the icon mod."""
import colorsys
import ctypes as C
import ctypes.wintypes as W
import io
import os
import struct
import sys
from PIL import Image, ImageChops, ImageDraw, ImageFilter

SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)
THEME = os.path.expanduser(r'~\ExplorerBlackTheme')
SCALE = 4


def gradient(size, top, bottom):
    strip = Image.new('RGBA', (1, size[1]))
    for y in range(size[1]):
        t = y / max(1, size[1] - 1)
        strip.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(top, bottom)) + (255,))
    return strip.resize(size)


def folder(size):
    s = size * SCALE
    u = s / 256
    line = max(SCALE * 0.9, 1.5 * u)

    def shape(draw_into):
        mask = Image.new('L', (s, s))
        draw_into(ImageDraw.Draw(mask))
        return mask

    def box(d, x0, y0, x1, y1, r):
        d.rounded_rectangle((x0 * u, y0 * u, x1 * u, y1 * u), r * u, fill=255)

    def back_shape(d):
        box(d, 18, 40, 118, 120, 14)
        box(d, 18, 62, 238, 190, 14)
        d.polygon([(100 * u, 41 * u), (112 * u, 43 * u), (136 * u, 63 * u), (100 * u, 70 * u)], fill=255)

    back = shape(back_shape)
    front = shape(lambda d: box(d, 18, 88, 238, 220, 14))
    picture = Image.new('RGBA', (s, s))

    if size >= 32:
        shadow = Image.new('RGBA', (s, s), (20, 22, 30, 0))
        shadow.putalpha(ImageChops.offset(ImageChops.lighter(back, front), 0, round(4 * u)).filter(ImageFilter.GaussianBlur(6 * u)).point(lambda a: a * 70 // 255))
        picture.alpha_composite(shadow)

    def layer(mask, top, bottom, edge):
        grown = mask.filter(ImageFilter.MaxFilter(int(line) // 2 * 2 + 1))
        rim = Image.new('RGBA', (s, s), edge[:3] + (0,))
        rim.putalpha(grown.point(lambda a: a * edge[3] // 255))
        picture.alpha_composite(rim)
        fill = gradient((s, s), top, bottom)
        fill.putalpha(mask)
        picture.alpha_composite(fill)

    edge = (110, 114, 126, 150 if size >= 48 else 190)
    layer(back, (214, 216, 223), (222, 224, 230), edge)
    layer(front, (255, 255, 255), (240, 241, 245), edge)
    return picture.resize((size, size), Image.LANCZOS)


def books():
    """The archive books in white, shaded like the original."""
    source = Image.open(os.path.join(THEME, r'WinRAR\original-books.png')).convert('RGBA')
    cover, strap = Image.new('L', source.size), Image.new('L', source.size)
    is_strap = Image.new('L', source.size)
    for y in range(source.height):
        for x in range(source.width):
            r, g, b, a = source.getpixel((x, y))
            hue, colour, value = colorsys.rgb_to_hsv(r / 255, g / 255, b / 255)
            colour = min(1, colour * 1.6)
            tone = lambda base: round(255 * min(1, (base + 0.30 * value) * colour + value * (1 - colour)))
            cover.putpixel((x, y), tone(0.75))
            strap.putpixel((x, y), tone(0.52))
            is_strap.putpixel((x, y), 255 if a and 0.03 < hue < 0.19 else 0)
    tones = Image.composite(strap, cover, is_strap.filter(ImageFilter.MedianFilter(5)).filter(ImageFilter.GaussianBlur(0.8)))
    return Image.merge('RGBA', (tones, tones, tones.point(lambda t: min(255, t + 2)), source.getchannel('A')))


def archive(source, size):
    s = size * SCALE
    inner = round(s * 0.96)
    picture = Image.new('RGBA', (s, s))
    picture.paste(source.resize((inner, inner), Image.LANCZOS), ((s - inner) // 2,) * 2)
    solid = picture.getchannel('A').point(lambda a: 255 if a > 150 else 0)
    line = max(SCALE, round(1.5 * s / 256))
    rim = Image.new('RGBA', (s, s), (110, 114, 126, 0))
    rim.putalpha(solid.filter(ImageFilter.MaxFilter(line // 2 * 2 + 1)).point(lambda a: a * 170 // 255))
    rim.alpha_composite(picture)
    return rim.resize((size, size), Image.LANCZOS)


def encode(image):
    data = io.BytesIO()
    if image.width >= 256:
        image.save(data, 'PNG')
        return data.getvalue()
    w, h = image.size
    pixels = image.transpose(Image.FLIP_TOP_BOTTOM).tobytes('raw', 'BGRA')
    mask = bytes((w + 31) // 32 * 4 * h)
    return struct.pack('<IiiHHIIiiII', 40, w, h * 2, 1, 32, 0, len(pixels), 0, 0, 0, 0) + pixels + mask


def entries(images, blobs):
    return [struct.pack('<BBBBHHI', i.width % 256, i.height % 256, 0, 0, 1, 32, len(b)) for i, b in zip(images, blobs)]


def save_ico(path, images):
    blobs = [encode(i) for i in images]
    offset = 6 + 16 * len(blobs)
    with open(path, 'wb') as f:
        f.write(struct.pack('<HHH', 0, 1, len(blobs)))
        for entry, blob in zip(entries(images, blobs), blobs):
            f.write(entry + struct.pack('<I', offset))
            offset += len(blob)
        f.writelines(blobs)


kernel = C.WinDLL('kernel32', use_last_error=True)
kernel.LoadLibraryExW.restype = C.c_void_p
kernel.LoadLibraryExW.argtypes = [W.LPCWSTR, C.c_void_p, W.DWORD]
kernel.FreeLibrary.argtypes = [C.c_void_p]
Found = C.WINFUNCTYPE(W.BOOL, C.c_void_p, C.c_void_p, C.c_void_p, C.c_void_p)
kernel.EnumResourceNamesW.argtypes = [C.c_void_p, C.c_void_p, Found, C.c_void_p]
kernel.BeginUpdateResourceW.restype = C.c_void_p
kernel.BeginUpdateResourceW.argtypes = [W.LPCWSTR, W.BOOL]
kernel.UpdateResourceW.argtypes = [C.c_void_p, C.c_void_p, C.c_void_p, W.WORD, C.c_char_p, W.DWORD]
kernel.EndUpdateResourceW.argtypes = [C.c_void_p, W.BOOL]


def pack_dll(source, target, images):
    """Copies a resource-only library, with every icon group showing `images`."""
    groups = []
    library = kernel.LoadLibraryExW(source, None, 2)
    kernel.EnumResourceNamesW(library, 14, Found(lambda m, t, name, p: groups.append(name) or True), None)
    kernel.FreeLibrary(library)
    with open(source, 'rb') as f, open(target, 'wb') as t:
        t.write(f.read())
    blobs = [encode(i) for i in images]
    header = struct.pack('<HHH', 0, 1, len(blobs))
    group = header + b''.join(e + struct.pack('<H', i) for i, e in enumerate(entries(images, blobs), 1))
    update = kernel.BeginUpdateResourceW(target, True)
    done = all([kernel.UpdateResourceW(update, 3, i, 1033, b, len(b)) for i, b in enumerate(blobs, 1)])
    done &= all([kernel.UpdateResourceW(update, 14, name, 1033, group, len(group)) for name in groups])
    if not (done and kernel.EndUpdateResourceW(update, False)):
        raise C.WinError(C.get_last_error())
    return len(groups)


def main(out):
    os.makedirs(out, exist_ok=True)
    folders = [folder(size) for size in SIZES]
    white_books = books()
    save_ico(os.path.join(out, 'folder.ico'), folders)
    save_ico(os.path.join(out, 'archive.ico'), [archive(white_books, size) for size in SIZES])
    black = os.path.join(THEME, 'Automatic Black Folders')
    for name in ('imageres-folders.dll', 'shell32-folders.dll'):
        print(name, pack_dll(os.path.join(black, name), os.path.join(out, name), folders), 'groups')
    with open(os.path.join(black, 'theme.ini'), 'rb') as f, open(os.path.join(out, 'theme.ini'), 'wb') as t:
        t.write(f.read())


if __name__ == "__main__":
    main(sys.argv[1])
