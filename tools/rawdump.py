import struct, os, sys

WIDTH = 64
HEIGHT = 64
SIZE = WIDTH * HEIGHT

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
fn = sys.argv[1] if len(sys.argv) > 1 else "LEVEL1.CAT"
x0 = int(sys.argv[2]) if len(sys.argv) > 2 else 0
x1 = int(sys.argv[3]) if len(sys.argv) > 3 else 63
y0 = int(sys.argv[4]) if len(sys.argv) > 4 else 0
y1 = int(sys.argv[5]) if len(sys.argv) > 5 else 63
raw = open(os.path.join(here, "..", fn), "rb").read()
tiles = decompress(raw[4:], struct.unpack("<H", raw[0:2])[0])
print("     " + "".join(str(x // 10) if x % 10 == 0 else " " for x in range(x0, x1 + 1)))
print("     " + "".join(str(x % 10) for x in range(x0, x1 + 1)))
for y in range(y0, y1 + 1):
    row = []
    for x in range(x0, x1 + 1):
        v = tiles[y*WIDTH+x]
        row.append("%02X " % v)
    print("%02d  %s" % (y, "".join(row)))
