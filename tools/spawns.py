import struct, os

WIDTH = 64
HEIGHT = 64
SIZE = WIDTH * HEIGHT

def decompress(data, outsize=SIZE):
    out = bytearray()
    i = 0
    n = len(data)
    while len(out) < outsize:
        if i >= n:
            raise ValueError("truncated RLE stream")
        b = data[i]; i += 1
        if b < 0x80:
            count = b + 3
            v = data[i]; i += 1
            out.extend(bytes([v]) * count)
        else:
            count = b - 0x7F
            out.extend(data[i:i + count]); i += count
    return bytes(out[:outsize])

here = os.path.dirname(os.path.abspath(__file__))
for i in range(1, 11):
    raw = open(os.path.join(here, "..", f"LEVEL{i}.CAT"), "rb").read()
    size = struct.unpack("<H", raw[0:2])[0]
    tiles = decompress(raw[4:], size)
    exits = [(x, y) for y in range(HEIGHT) for x in range(WIDTH) if tiles[y*WIDTH+x] == 0xE7]
    start = [(x, y) for y in range(HEIGHT) for x in range(WIDTH) if tiles[y*WIDTH+x] == 0xE6]
    mons = [(x, y) for y in range(HEIGHT) for x in range(WIDTH) if tiles[y*WIDTH+x] >= 0xE8]
    print(f"L{i}: start={start} exits={exits} monsters={len(mons)}")
