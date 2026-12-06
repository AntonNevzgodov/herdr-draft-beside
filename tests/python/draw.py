"""Test images, made without ImageMagick: shapes on canvases, and GIFs written
exactly as described, for the mascot tests (Python and shell)."""
import os
import struct
import sys

# Nothing compiled lands in the plugin's folder
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "skills", "draft-beside",
                                "scripts"))
import imaging  # noqa: E402


def rgb(colour):
    """'#2e33ff' as (46, 51, 255)"""
    return tuple(int(colour[k:k + 2], 16) for k in (1, 3, 5))


def shape(inside, colour, img=None, size=64):
    """The image (a new transparent size x size one by default) with the pixels
    where inside(x, y) holds painted the colour, opaque"""
    img = img or imaging.Image(size, size)
    paint = bytes(rgb(colour)) + b"\xff"
    for y in range(img.h):
        for x in range(img.w):
            if inside(x, y):
                img.px[(y * img.w + x) * 4:(y * img.w + x) * 4 + 4] = paint
    return img


def circle(colour, img=None, cx=32, cy=32, r=24):
    return shape(lambda x, y: (x - cx) ** 2 + (y - cy) ** 2 <= r * r, colour, img)


def rect(colour, x0, y0, x1, y1, img=None):
    """Inclusive of both corners"""
    return shape(lambda x, y: x0 <= x <= x1 and y0 <= y <= y1, colour, img)


def radial(inner, outer, size=64):
    """An opaque radial gradient: a different colour for nearly every distance
    from the centre"""
    a, b = rgb(inner), rgb(outer)
    img = imaging.Image(size, size)
    reach = (2 * (size / 2) ** 2) ** 0.5
    for y in range(size):
        for x in range(size):
            t = (((x - size / 2) ** 2 + (y - size / 2) ** 2) ** 0.5) / reach
            img.px[(y * size + x) * 4:(y * size + x) * 4 + 4] = bytes(round(a[c] + (b[c] - a[c]) * t)
                                                                     for c in range(3)) + b"\xff"
    return img


# ── GIF ─────────────────────────────────────────────────────────────────────
def lzw_literal(indices):
    """LZW data for 8-bit indices, each sent as its own code: the code table
    is cleared before it grows past 9 bits"""
    clear, end, out, acc, nbits = 256, 257, bytearray(), 0, 0
    codes = []
    for k, index in enumerate(indices):
        if k % 254 == 0:
            codes.append(clear)
        codes.append(index)
    codes.append(end)
    for code in codes:
        acc |= code << nbits
        nbits += 9
        while nbits >= 8:
            out.append(acc & 255)
            acc >>= 8
            nbits -= 8
    if nbits:
        out.append(acc)
    return bytes(out)


def blocks(data):
    return b"".join(bytes((len(data[k:k + 255]),)) + data[k:k + 255] for k in range(0, len(data), 255)) + b"\0"


def table(colours):
    """A colour table of 256 entries"""
    return b"".join(bytes(rgb(c)) for c in colours) + bytes(3 * (256 - len(colours)))


def write_gif(path, w, h, frames, colours=None):
    """frames: dicts with indices (row by row), and optionally box
    (left, top, width, height; the whole canvas), colours (a local table),
    transparent (an index), disposal, delay (1/100 s) and interlace (indices
    given in image order, stored interlaced)"""
    out = bytearray(b"GIF89a" + struct.pack("<HHBBB", w, h, 0xF7 if colours else 0x70, 0, 0))
    if colours:
        out += table(colours)
    for f in frames:
        left, top, fw, fh = f.get("box", (0, 0, w, h))
        transparent = f.get("transparent")
        flags = (f.get("disposal", 0) << 2) | (transparent is not None)
        out += b"\x21\xf9\x04" + struct.pack("<BHB", flags, f.get("delay", 0), transparent or 0) + b"\0"
        indices = f["indices"]
        if f.get("interlace"):
            indices = [v for y in imaging.interlaced_rows(fh) for v in indices[y * fw:(y + 1) * fw]]
        packed = (0x87 if f.get("colours") else 0) | (0x40 if f.get("interlace") else 0)
        out += b"\x2c" + struct.pack("<HHHHB", left, top, fw, fh, packed)
        if f.get("colours"):
            out += table(f["colours"])
        out += b"\x08" + blocks(lzw_literal(indices))
    out += b"\x3b"
    with open(path, "wb") as gif:
        gif.write(out)


def save_gif(path, images, delay=10):
    """Same-sized RGBA images (each pixel fully opaque or fully transparent)
    as an animated GIF, each shown for delay/100 s"""
    colours, frames = [], []
    for img in images:
        indices = []
        for i in range(0, len(img.px), 4):
            if img.px[i + 3] == 0:
                indices.append(255)
                continue
            colour = "#%02x%02x%02x" % tuple(img.px[i:i + 3])
            if colour not in colours:
                colours.append(colour)
            indices.append(colours.index(colour))
        frames.append({"indices": indices, "transparent": 255, "disposal": 2, "delay": delay})
    assert len(colours) < 255, "too many colours for one GIF table"
    write_gif(path, images[0].w, images[0].h, frames, colours)


if __name__ == "__main__":
    # draw.py <out.png|out.gif> <python expression of an image or a list of them>,
    # with this module's names in scope: for shell tests
    path, made = sys.argv[1], eval(sys.argv[2])
    if path.endswith(".gif"):
        save_gif(path, made if isinstance(made, list) else [made])
    else:
        imaging.save_png(made, path)
