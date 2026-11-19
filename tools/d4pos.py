import struct, os, sys

WIDTH = 64; HEIGHT = 64; SIZE = WIDTH * HEIGHT

def decompress(data, outsize=SIZE):
    out = bytearray(); i = 0; n = len(data)
    while len(out) < outsize:
        b = data[i]; i += 1
        if b < 0x80:
            out.extend(bytes([data[i]]) * (b + 3)); i += 1
        else:
            c = b - 0x7F; out.extend(data[i:i+c]); i += c
    return bytes(out[:outsize])

here = os.path.dirname(os.path.abspath(__file__))
raw = open(os.path.join(here, "..", "LEVEL1.CAT"), "rb").read()
tiles = decompress(raw[4:], struct.unpack("<H", raw[0:2])[0])
for v in [0xD4, 0xD6, 0xD8, 0xDA]:
    pos = [(x, y) for y in range(HEIGHT) for x in range(WIDTH) if tiles[y*WIDTH+x] == v]
    print(f"0x{v:02X}: {pos}")
    for (x, y) in pos:
        print(f"   neighbours around ({x},{y}):")
        for yy in range(y-2, y+3):
            row = " ".join("%02X" % tiles[yy*WIDTH+xx] if 0 <= xx < WIDTH and 0 <= yy < HEIGHT else "  " for xx in range(x-2, x+3))
            print(f"     y={yy}: {row}")
