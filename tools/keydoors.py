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

here = os.path.dirname(os.path.abspath(__file__))
levels = []
for li in range(1, 11):
    raw = open(os.path.join(here, "..", f"LEVEL{li}.CAT"), "rb").read()
    levels.append(decompress(raw[4:], struct.unpack("<H", raw[0:2])[0]))

def base(v):
    return v == 0x80 or v in (0xA2,0xA3,0xA4,0xA7) or v in (0xE6,0xE7,0xF0)

def bfs(t, seeds, passable):
    seen = set(seeds); q = deque(seeds)
    while q:
        x,y = q.popleft()
        for dx,dy in ((1,0),(-1,0),(0,1),(0,-1)):
            nx,ny=x+dx,y+dy
            if 0<=nx<WIDTH and 0<=ny<HEIGHT and (nx,ny) not in seen and passable(t[ny*WIDTH+nx]):
                seen.add((nx,ny)); q.append((nx,ny))
    return seen

for i,t in enumerate(levels):
    start = next(((x,y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x]==0xE6), None)
    if start is None:
        continue
    goals = [(x,y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x] in (0xE7,0xF0)]
    keys = sum(1 for v in t if v == 0xA4)
    doors = sum(1 for v in t if v in (0xA5,0xA6))
    # doors only (no exploding walls)
    seen_doors = bfs(t,[start], lambda v: base(v) or v in (0xA5,0xA6))
    reach_doors = [g for g in goals if g in seen_doors]
    # doors + exploding
    seen_all = bfs(t,[start], lambda v: base(v) or v in (0xA5,0xA6) or 0x88<=v<=0x91)
    reach_all = [g for g in goals if g in seen_all]
    print(f"L{i+1}: keys={keys} doors={doors} | doors-only reach {len(reach_doors)}/{len(goals)} {reach_doors} | +exploding {len(reach_all)}/{len(goals)}")
