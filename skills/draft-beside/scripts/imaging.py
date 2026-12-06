"""Just enough image handling for the mascots, on Python's standard library.

Reads PNG (any colour type, 1 to 16 bits, interlaced or not; the first image
of an APNG) and GIF (still or animated: transparency, local palettes,
interlacing and every disposal method); edits RGBA images (crop, pad, scale,
recolour, compare, stack); writes RGBA PNG.
"""
import struct
import zlib


class Image:
    """w x h pixels, RGBA, 8 bits each, row by row"""

    def __init__(self, w, h, px=None):
        self.w, self.h = w, h
        self.px = px if px is not None else bytearray(w * h * 4)

    def copy(self):
        return Image(self.w, self.h, bytearray(self.px))


def load(path):
    """The image's frames and their delays in ms (None for a PNG)"""
    with open(path, "rb") as f:
        data = f.read()
    if data[:8] == b"\x89PNG\r\n\x1a\n":
        return [read_png(data)], [None]
    if data[:6] in (b"GIF87a", b"GIF89a"):
        return read_gif(data)
    raise ValueError("%s: not a PNG or GIF" % path)


# ── PNG ─────────────────────────────────────────────────────────────────────
ADAM7 = ((0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2))
CHANNELS = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}


def read_png(data):
    pos, idat, palette, trns = 8, [], None, None
    while pos < len(data):
        size, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + size]
        pos += size + 12
        if kind == b"IHDR":
            w, h, depth, ctype, _, _, interlace = struct.unpack(">IIBBBBB", body)
        elif kind == b"PLTE":
            palette = body
        elif kind == b"tRNS":
            trns = body
        elif kind == b"IDAT":
            idat.append(body)
        elif kind == b"IEND":
            break
    if ctype not in CHANNELS:
        raise ValueError("unknown PNG colour type %d" % ctype)
    raw = zlib.decompress(b"".join(idat))
    img = Image(w, h)
    passes = ADAM7 if interlace else ((0, 0, 1, 1),)
    pos = 0
    for x0, y0, dx, dy in passes:
        pw, ph = (w - x0 + dx - 1) // dx, (h - y0 + dy - 1) // dy
        if pw <= 0 or ph <= 0:
            continue
        rows, pos = unfilter(raw, pos, pw, ph, CHANNELS[ctype] * depth)
        for r, row in enumerate(rows):
            for c, rgba in enumerate(png_pixels(row, pw, depth, ctype, palette, trns)):
                i = ((y0 + r * dy) * w + x0 + c * dx) * 4
                img.px[i:i + 4] = rgba
    return img


def unfilter(raw, pos, w, h, bits):
    """The pass's h rows of w pixels (bits each), unfiltered, and the position after them"""
    stride, bpp = (w * bits + 7) // 8, max(1, bits // 8)
    prev, rows = bytearray(stride), []
    for _ in range(h):
        kind, row = raw[pos], bytearray(raw[pos + 1:pos + 1 + stride])
        pos += 1 + stride
        for i in range(stride):
            a = row[i - bpp] if i >= bpp else 0
            b = prev[i]
            if kind == 1:
                row[i] = (row[i] + a) & 255
            elif kind == 2:
                row[i] = (row[i] + b) & 255
            elif kind == 3:
                row[i] = (row[i] + (a + b) // 2) & 255
            elif kind == 4:
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                row[i] = (row[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(row)
        prev = row
    return rows, pos


def png_pixels(row, w, depth, ctype, palette, trns):
    """A row's pixels as RGBA tuples"""
    n = CHANNELS[ctype]
    if depth == 16:
        samples = [((row[k] << 8 | row[k + 1]) * 255 + 32767) // 65535 for k in range(0, w * n * 2, 2)]
    elif depth == 8:
        samples = row
    else:
        per, mask = 8 // depth, (1 << depth) - 1
        samples = [(row[k // per] >> (8 - depth * (k % per + 1))) & mask for k in range(w * n)]
    if depth < 8 and ctype == 0:
        samples = [s * 255 // ((1 << depth) - 1) for s in samples]
    key = None
    if trns and ctype == 0:
        key = struct.unpack(">H", trns[:2])[0]
    elif trns and ctype == 2:
        key = struct.unpack(">HHH", trns[:6])
    out = []
    for k in range(w):
        s = samples[k * n:k * n + n]
        if ctype == 3:
            i = s[0]
            rgb = tuple(palette[i * 3:i * 3 + 3])
            out.append(rgb + ((trns[i] if trns and i < len(trns) else 255),))
            continue
        if ctype == 0:
            rgba = (s[0], s[0], s[0], 255)
        elif ctype == 4:
            rgba = (s[0], s[0], s[0], s[1])
        elif ctype == 2:
            rgba = (s[0], s[1], s[2], 255)
        else:
            rgba = tuple(s)
        if key is not None and key_matches(row, k, depth, ctype, key):
            rgba = rgba[:3] + (0,)
        out.append(rgba)
    return out


def key_matches(row, k, depth, ctype, key):
    """Whether pixel k is tRNS's transparent colour, compared at full depth"""
    if ctype == 0:
        if depth == 16:
            return struct.unpack(">H", row[k * 2:k * 2 + 2])[0] == key
        if depth == 8:
            return row[k] == key
        per = 8 // depth
        return (row[k // per] >> (8 - depth * (k % per + 1))) & ((1 << depth) - 1) == key
    if depth == 16:
        return struct.unpack(">HHH", row[k * 6:k * 6 + 6]) == key
    return tuple(row[k * 3:k * 3 + 3]) == key


def save_png(img, path):
    raw = b"".join(b"\0" + bytes(img.px[y * img.w * 4:(y + 1) * img.w * 4]) for y in range(img.h))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", img.w, img.h, 8, 6, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


# ── GIF ─────────────────────────────────────────────────────────────────────
def read_gif(data):
    """Every frame as the whole canvas, composited the way the GIF is shown,
    and the frames' delays in ms (as written, 0 when unset)"""
    w, h, packed = struct.unpack("<HHB", data[6:11])
    pos = 13
    global_table = None
    if packed & 0x80:
        size = 3 << ((packed & 7) + 1)
        global_table, pos = data[pos:pos + size], pos + size
    canvas = Image(w, h)
    frames, delays = [], []
    transparent, disposal, delay = None, 0, 0
    while pos < len(data):
        block = data[pos]
        if block == 0x3B:
            break
        if block == 0x21:
            label = data[pos + 1]
            pos += 2
            if label == 0xF9:
                flags, delay, index = struct.unpack("<BHB", data[pos + 1:pos + 5])
                disposal = (flags >> 2) & 7
                transparent = index if flags & 1 else None
            pos = skip_blocks(data, pos)
            continue
        if block != 0x2C:
            raise ValueError("broken GIF at byte %d" % pos)
        left, top, fw, fh, flags = struct.unpack("<HHHHB", data[pos + 1:pos + 10])
        pos += 10
        table = global_table
        if flags & 0x80:
            size = 3 << ((flags & 7) + 1)
            table, pos = data[pos:pos + size], pos + size
        min_size = data[pos]
        body, pos = read_blocks(data, pos + 1)
        indices = lzw_decode(body, min_size, fw * fh)
        saved = canvas.copy() if disposal == 3 else None
        rows = interlaced_rows(fh) if flags & 0x40 else range(fh)
        for r, y in enumerate(rows):
            if not 0 <= top + y < h:
                continue
            for x in range(fw):
                k = r * fw + x
                if k >= len(indices) or not 0 <= left + x < w:
                    continue
                index = indices[k]
                if index == transparent or table is None or index * 3 + 2 >= len(table):
                    continue
                i = ((top + y) * w + left + x) * 4
                canvas.px[i:i + 4] = bytes(table[index * 3:index * 3 + 3]) + b"\xff"
        frames.append(canvas.copy())
        delays.append(delay * 10)
        if disposal == 2:
            clear(canvas, left, top, left + fw, top + fh)
        elif saved is not None:
            canvas = saved
        transparent, disposal, delay = None, 0, 0
    if not frames:
        raise ValueError("a GIF without images")
    return frames, delays


def clear(img, x0, y0, x1, y1):
    """Makes the box's pixels transparent, where it lies on the image"""
    x0, y0, x1, y1 = max(0, x0), max(0, y0), min(img.w, x1), min(img.h, y1)
    for y in range(y0, y1):
        img.px[(y * img.w + x0) * 4:(y * img.w + x1) * 4] = bytes((x1 - x0) * 4)


def skip_blocks(data, pos):
    while data[pos]:
        pos += data[pos] + 1
    return pos + 1


def read_blocks(data, pos):
    out = bytearray()
    while data[pos]:
        out += data[pos + 1:pos + 1 + data[pos]]
        pos += data[pos] + 1
    return out, pos + 1


def interlaced_rows(h):
    """The image rows of an interlaced GIF's rows, in the order they're stored"""
    return [y for start, step in ((0, 8), (4, 8), (2, 4), (1, 2)) for y in range(start, h, step)]


def lzw_decode(body, min_size, count):
    clear, end = 1 << min_size, (1 << min_size) + 1
    table = [bytes((k,)) for k in range(clear)] + [b"", b""]
    size, bits, nbits, prev = min_size + 1, 0, 0, None
    out = bytearray()
    for byte in body:
        bits |= byte << nbits
        nbits += 8
        while nbits >= size:
            code = bits & ((1 << size) - 1)
            bits >>= size
            nbits -= size
            if code == clear:
                table = table[:clear + 2]
                size, prev = min_size + 1, None
                continue
            if code == end:
                return out
            if prev is None:
                entry = table[code]
            elif code < len(table):
                entry = table[code]
                table.append(prev + entry[:1])
            else:
                entry = prev + prev[:1]
                table.append(entry)
            out += entry
            prev = entry
            if len(table) == 1 << size and size < 12:
                size += 1
            if len(out) >= count:
                return out
    return out


# ── editing ─────────────────────────────────────────────────────────────────
def bbox(frames):
    """(x0, y0, x1, y1) around every pixel that isn't fully transparent in
    any of the frames; the whole canvas when all are"""
    w, h = frames[0].w, frames[0].h
    x0, y0, x1, y1 = w, h, 0, 0
    for img in frames:
        alpha = img.px[3::4]
        for y in range(h):
            row = alpha[y * w:(y + 1) * w]
            if not any(row):
                continue
            first = next(k for k, a in enumerate(row) if a)
            last = w - next(k for k, a in enumerate(reversed(row)) if a)
            x0, x1, y0, y1 = min(x0, first), max(x1, last), min(y0, y), max(y1, y + 1)
    return (x0, y0, x1, y1) if x1 > x0 else (0, 0, w, h)


def crop(img, x0, y0, x1, y1):
    out = Image(x1 - x0, y1 - y0)
    for y in range(y0, y1):
        out.px[(y - y0) * out.w * 4:(y - y0 + 1) * out.w * 4] = img.px[(y * img.w + x0) * 4:(y * img.w + x1) * 4]
    return out


def pad(img, w, h):
    """The image centred on a transparent w x h canvas"""
    out = Image(w, h)
    left, top = (w - img.w) // 2, (h - img.h) // 2
    for y in range(img.h):
        i = ((top + y) * w + left) * 4
        out.px[i:i + img.w * 4] = img.px[y * img.w * 4:(y + 1) * img.w * 4]
    return out


def snap(img, rgb, fuzz):
    """Opaque pixels within fuzz (0 to 1, of the distance across the colour
    cube) of rgb take exactly that colour"""
    limit = (fuzz * 255) ** 2 * 3
    r0, g0, b0 = rgb
    px = img.px
    for i in range(0, len(px), 4):
        if px[i + 3] == 255 and (px[i] - r0) ** 2 + (px[i + 1] - g0) ** 2 + (px[i + 2] - b0) ** 2 <= limit:
            px[i:i + 3] = bytes(rgb)


def weights(src, dst):
    """For each of dst cells over src cells: [(src index, share of it)]"""
    ratio = src / dst
    out = []
    for k in range(dst):
        a, b = k * ratio, (k + 1) * ratio
        cell = []
        for s in range(int(a), min(src, int(b) + 1)):
            share = min(b, s + 1) - max(a, s)
            if share > 1e-9:
                cell.append((s, share / ratio))
        out.append(cell)
    return out


def scale(img, w, h):
    """The image at w x h, each pixel the average of the area it covers, its
    colour weighted by alpha"""
    cols, rows = weights(img.w, w), weights(img.h, h)
    # Premultiplied rows, scaled across first
    across = []
    for y in range(img.h):
        src = img.px[y * img.w * 4:(y + 1) * img.w * 4]
        row = []
        for cell in cols:
            r = g = b = a = 0.0
            for s, share in cell:
                alpha = src[s * 4 + 3] * share
                r += src[s * 4] * alpha
                g += src[s * 4 + 1] * alpha
                b += src[s * 4 + 2] * alpha
                a += alpha
            row.append((r, g, b, a))
        across.append(row)
    out = Image(w, h)
    for y, cell in enumerate(rows):
        for x in range(w):
            r = g = b = a = 0.0
            for s, share in cell:
                pr, pg, pb, pa = across[s][x]
                r, g, b, a = r + pr * share, g + pg * share, b + pb * share, a + pa * share
            i = (y * w + x) * 4
            if a > 0:
                out.px[i:i + 4] = bytes((round(r / a), round(g / a), round(b / a), min(255, round(a))))
    return out


def difference(a, b):
    """Root mean square difference of two same-sized images, colours weighted
    by alpha: 0 (the same) to 1"""
    total = 0.0
    for i in range(0, len(a.px), 4):
        aa, ba = a.px[i + 3], b.px[i + 3]
        total += (aa - ba) ** 2
        for c in range(3):
            total += ((a.px[i + c] * aa - b.px[i + c] * ba) / 255) ** 2
    return (total / len(a.px)) ** 0.5 / 255


def stack(images):
    """The images one below the other, all as wide as the first"""
    out = Image(images[0].w, sum(img.h for img in images))
    pos = 0
    for img in images:
        out.px[pos:pos + len(img.px)] = img.px
        pos += len(img.px)
    return out
