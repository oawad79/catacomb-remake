"""Reader for Catacomb (1989) .CAT level files.

Format (reverse engineered from CATACOMB.EXE):
  bytes 0..3  : uncompressed size, uint16 LE repeated twice (always 0x1000 = 4096)
  bytes 4..   : RLE stream producing exactly `size` bytes

RLE token semantics:
  token < 0x80 : run length = token + 3, followed by one literal value byte
  token >=0x80 : literal copy length = token - 0x7F, followed by that many bytes

The decompressed payload is a 64x64 byte grid, row major, 64 bytes per row.
"""
import struct

WIDTH = 64
HEIGHT = 64
SIZE = WIDTH * HEIGHT


def decompress(data, outsize=SIZE):
    out = bytearray()
    i = 0
    n = len(data)
    while len(out) < outsize:
        if i >= n:
            raise ValueError("truncated RLE stream at %d, got %d/%d" % (i, len(out), outsize))
        b = data[i]
        i += 1
        if b < 0x80:
            count = b + 3
            if i >= n:
                raise ValueError("truncated run value")
            v = data[i]
            i += 1
            out.extend(bytes([v]) * count)
        else:
            count = b - 0x7F
            out.extend(data[i:i + count])
            i += count
    return bytes(out[:outsize]), i


def load(path):
    raw = open(path, "rb").read()
    size = struct.unpack("<H", raw[0:2])[0]
    out, used = decompress(raw[4:], size)
    return out, used, len(raw) - 4


# Tile classification. The loader copies 0x80..0xE5 verbatim into the map and
# converts 0xE6..0xEC into objects, replacing the cell with plain floor.
FLOOR = 0x80

SPAWN_PLAYER = 0xE6
SPAWN_EXIT = 0xE7


def classify(v):
    if v == 0x80:
        return "floor"
    if 0x81 <= v <= 0x8F:
        return "wall"
    if 0x90 <= v <= 0x9F:
        return "wall_decor"
    if 0xA0 <= v <= 0xA9:
        return "item"
    if 0xAA <= v <= 0xBF:
        return "scenery"
    if v >= 0xE6:
        return "spawn"
    return "unknown"
