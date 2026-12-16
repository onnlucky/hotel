#!/usr/bin/env python3
# Writes the live editor's lock font as base64: a TrueType font with one glyph, a padlock, at
# U+1F512 (🔒). index.html puts it first in its monospace fonts (@font-face hotel-lock, with that
# unicode-range only), so a value another task holds (🔒<MutableList>, see lockedText in server.tl)
# shows its lock as text in the color around it, not as a color emoji. No dependencies:
#   python3 modules/live/lockfont.py > /tmp/lock.b64
import base64, struct, sys

EM, ADVANCE = 1000, 602  # a monospace cell, as Menlo (1233/2048)

def arc(cx, cy, r, steps=10):
    import math
    # from the left (180°) over the top to the right (0°)
    return [(round(cx + r * math.cos(math.pi * (1 - i / steps))), round(cy + r * math.sin(math.pi * (1 - i / steps))))
            for i in range(steps + 1)]

def lock():
    # clockwise outer contours, a counter-clockwise keyhole (y up, the baseline at 0)
    body = [(80, 0), (80, 360), (522, 360), (522, 0)]
    outer, inner = arc(301, 470, 165), arc(301, 470, 105)
    shackle = [(136, 360)] + outer + [(466, 360), (406, 360)] + inner[::-1] + [(196, 360)]
    keyhole = [(276, 110), (326, 110), (326, 240), (276, 240)]
    return [body, shackle, keyhole]

def glyph(contours):
    pts = [p for c in contours for p in c]
    xs, ys = [p[0] for p in pts], [p[1] for p in pts]
    out = struct.pack(">hhhhh", len(contours), min(xs), min(ys), max(xs), max(ys))
    end = -1
    for c in contours:
        end += len(c)
        out += struct.pack(">H", end)
    out += struct.pack(">H", 0)  # no instructions
    out += bytes([0x01] * len(pts))  # on curve, x and y as 16 bit deltas
    for axis in (0, 1):
        last = 0
        for p in pts:
            out += struct.pack(">h", p[axis] - last)
            last = p[axis]
    return out, pts

def checksum(data):
    data += b"\0" * (-len(data) % 4)
    return sum(struct.unpack(">%dI" % (len(data) // 4), data)) & 0xFFFFFFFF

def font():
    g1, pts = glyph(lock())
    g1 += b"\0" * (-len(g1) % 4)
    xs, ys = [p[0] for p in pts], [p[1] for p in pts]
    xmin, ymin, xmax, ymax = min(xs), min(ys), max(xs), max(ys)
    t = {}
    t["head"] = struct.pack(">IIIIHHqqhhhhHHhhh", 0x00010000, 0x00010000, 0, 0x5F0F3CF5, 0x000B, EM, 0, 0,
                            xmin, ymin, xmax, ymax, 0, 8, 2, 1, 0)
    t["hhea"] = struct.pack(">IhhhHhhhhhhhhhhhH", 0x00010000, 800, -200, 0, ADVANCE, 0, ADVANCE - xmax, xmax,
                            1, 0, 0, 0, 0, 0, 0, 0, 2)
    t["hmtx"] = struct.pack(">HhHh", ADVANCE, 0, ADVANCE, xmin)
    t["maxp"] = struct.pack(">IHHHHHHHHHHHHHH", 0x00010000, 2, len(pts), 3, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0)
    # cmap: (3, 10) format 12, one group: U+1F512 -> glyph 1; (3, 1) format 4 with only the end
    fmt4 = struct.pack(">HHHHHHHHHHHH", 4, 24, 0, 2, 2, 0, 0, 0xFFFF, 0, 0xFFFF, 1, 0)
    fmt12 = struct.pack(">HHIIIIII", 12, 0, 28, 0, 1, 0x1F512, 0x1F512, 1)
    t["cmap"] = struct.pack(">HHHHIHHI", 0, 2, 3, 1, 20, 3, 10, 20 + len(fmt4)) + fmt4 + fmt12
    names = {1: "hotel-lock", 2: "Regular", 3: "hotel-lock", 4: "hotel-lock", 5: "Version 1.0", 6: "hotel-lock"}
    recs, strs = b"", b""
    for nid, s in names.items():
        b = s.encode("utf-16-be")
        recs += struct.pack(">HHHHHH", 3, 1, 0x409, nid, len(b), len(strs))
        strs += b
    t["name"] = struct.pack(">HHH", 0, len(names), 6 + len(recs)) + recs + strs
    t["OS/2"] = (struct.pack(">HhHHHhhhhhhhhhhhh", 4, ADVANCE, 400, 5, 0, 650, 700, 0, 140, 650, 700, 0, 480, 50, 250, 0, 0)
                 + bytes(10) + struct.pack(">IIII", 0, 0, 0, 0) + b"NONE" + struct.pack(">HHH", 0x40, 0xFFFF, 0xFFFF)
                 + struct.pack(">hhhHH", 800, -200, 0, 800, 200) + struct.pack(">II", 1, 0)
                 + struct.pack(">hhHHH", 500, 700, 0, 0x20, 0))
    t["post"] = struct.pack(">IIhhIIIII", 0x00030000, 0, -100, 50, 1, 0, 0, 0, 0)
    t["glyf"] = g1
    t["loca"] = struct.pack(">III", 0, 0, len(g1))
    tags = sorted(t)
    n = len(tags)
    entry = 2 ** (n.bit_length() - 1)
    head = struct.pack(">IHHHH", 0x00010000, n, entry * 16, n.bit_length() - 1, n * 16 - entry * 16)
    offset = 12 + 16 * n
    dirs, body = b"", b""
    for tag in tags:
        data = t[tag]
        dirs += struct.pack(">4sIII", tag.encode(), checksum(data), offset + len(body), len(data))
        body += data + b"\0" * (-len(data) % 4)
    out = bytearray(head + dirs + body)
    # checkSumAdjustment, in head
    at = 12 + 16 * n + sum(len(t[x]) + (-len(t[x]) % 4) for x in tags[:tags.index("head")]) + 8
    out[at:at + 4] = struct.pack(">I", (0xB1B0AFBA - checksum(bytes(out))) & 0xFFFFFFFF)
    return bytes(out)

if __name__ == "__main__":
    sys.stdout.write(base64.b64encode(font()).decode())
