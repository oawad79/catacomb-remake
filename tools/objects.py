import struct, os, sys

WIDTH = 64; HEIGHT = 64; SIZE = WIDTH * HEIGHT

def decompress(data, outsize=SIZE):
    out = bytearray(); i = 0; n = len(data)
    while i < n and len(out) < outsize:
        b = data[i]; i += 1
        if b < 0x80:
            out.extend(bytes([data[i]]) * (b + 3)); i += 1
        else:
            c = b - 0x7F; out.extend(data[i:i+c]); i += c
    return bytes(out[:outsize])

here = os.path.dirname(os.path.abspath(__file__))
li = int(sys.argv[1]) if len(sys.argv) > 1 else 1
raw = open(os.path.join(here, "..", f"LEVEL{li}.CAT"), "rb").read()
t = decompress(raw[4:], struct.unpack("<H", raw[0:2])[0])

names = {
 0xA2:"potion",0xA3:"scroll",0xA4:"key",0xA5:"door|",0xA6:"door-",0xA7:"chest",
 0xE6:"PLAYER",0xE7:"TELE",0xF0:"SECRETGATE",
 0xE8:"goblin",0xE9:"skeleton",0xEA:"ogre",0xEB:"gargoyle",0xEC:"dragon",
 0xED:"turbogre",0xEE:"guns",0xEF:"gune",
}
groups = {}
for y in range(HEIGHT):
    for x in range(WIDTH):
        v = t[y*WIDTH+x]
        if 0xA2 <= v <= 0xA7 or v >= 0xE6:
            groups.setdefault(v, []).append((x,y))
for v in sorted(groups):
    label = names.get(v, "TOKEN/obj")
    print(f"0x{v:02X} {label:10s} n={len(groups[v]):3d} {groups[v]}")

print("\nTeleporter warp digits (tile below at y+2):")
for y in range(HEIGHT):
    for x in range(WIDTH):
        if t[y*WIDTH+x] == 0xE7:
            def dig(xx):
                if 0 <= xx < WIDTH and y+2 < HEIGHT:
                    d = t[(y+2)*WIDTH+xx] - 161
                    return chr(d) if 0 <= d <= 9 else None
                return None
            a, b = dig(x), dig(x+1)
            val = None
            if a or b:
                s = (a or "0") + (b or "")
                val = int(s)
            print(f"  tele ({x},{y}) -> digits {a!r},{b!r} raw {t[(y+2)*WIDTH+x]:02X},{t[(y+2)*WIDTH+x+1]:02X} => warp {val}")

print("\nDoors:")
for v in (0xA5, 0xA6):
    pos = [(x,y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x]==v]
    print(f"  0x{v:02X}: {pos}")
