import struct, os
from collections import deque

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

TOK = {0xE6:"player",0xE7:"teleporter",0xE8:"goblin",0xE9:"skeleton",
       0xEA:"ogre",0xEB:"gargoyle",0xEC:"dragon",0xED:"turbogre",
       0xEE:"guns",0xEF:"gune",0xF0:"secretgate"}

here = os.path.dirname(os.path.abspath(__file__))
levels = []
for li in range(1, 11):
    raw = open(os.path.join(here, "..", f"LEVEL{li}.CAT"), "rb").read()
    levels.append(decompress(raw[4:], struct.unpack("<H", raw[0:2])[0]))

def base_pass(v):
    # walkable / usable without shooting
    return v == 0x80 or v in (0xA2, 0xA3, 0xA4, 0xA7) or v in (0xE6, 0xE7, 0xF0)

def bfs(t, seeds, passable):
    seen = set(seeds); q = deque(seeds)
    while q:
        x, y = q.popleft()
        for dx, dy in ((1,0),(-1,0),(0,1),(0,-1)):
            nx, ny = x+dx, y+dy
            if 0 <= nx < WIDTH and 0 <= ny < HEIGHT and (nx,ny) not in seen and passable(t[ny*WIDTH+nx]):
                seen.add((nx,ny)); q.append((nx,ny))
    return seen

def report(t, label, passable):
    start = next(((x,y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x] == 0xE6), None)
    tele = [(x,y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x] in (0xE7, 0xF0)]
    if start is None:
        return None
    seen = bfs(t, [start], passable)
    reach = [e for e in tele if e in seen]
    return (start, tele, reach, seen)

print("=== base walkable only (items passable, walls/doors/exploding solid) ===")
for i,t in enumerate(levels):
    r = report(t, "", base_pass)
    if r:
        s, tele, reach, seen = r
        print(f"L{i+1}: start={s} tele={tele} reach={reach} region={len(seen)}")

print()
print("=== + exploding walls 0x88..0x91 passable (can shoot them) ===")
pw = lambda v: base_pass(v) or (0x88 <= v <= 0x91)
for i,t in enumerate(levels):
    r = report(t, "", pw)
    if r:
        s, tele, reach, seen = r
        print(f"L{i+1}: start={s} tele={tele} reach={reach} region={len(seen)}")

print()
print("=== + doors 0xA5/0xA6 passable (keys) ===")
pd = lambda v: pw(v) or v in (0xA5, 0xA6)
for i,t in enumerate(levels):
    r = report(t, "", pd)
    if r:
        s, tele, reach, seen = r
        print(f"L{i+1}: start={s} tele={tele} reach={reach} region={len(seen)}")
