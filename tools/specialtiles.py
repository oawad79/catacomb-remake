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
for i in range(1, 11):
    raw = open(os.path.join(here, "..", f"LEVEL{i}.CAT"), "rb").read()
    tiles = decompress(raw[4:], struct.unpack("<H", raw[0:2])[0])
    counts = {}
    for v in tiles:
        counts[v] = counts.get(v, 0) + 1
    print(f"--- LEVEL{i} ---")
    for v in sorted(counts):
        if v >= 0xA0 and v < 0xE6 or v >= 0xED:
            print(f"  0x{v:02X} x{counts[v]}")
