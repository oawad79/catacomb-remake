import struct, os, sys
from collections import deque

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

def passable(v):
    return v == 0x80 or (0xA0 <= v <= 0xBF) or v >= 0xE6

here = os.path.dirname(os.path.abspath(__file__))
for li in range(1, 11):
    raw = open(os.path.join(here, "..", f"LEVEL{li}.CAT"), "rb").read()
    t = decompress(raw[4:], struct.unpack("<H", raw[0:2])[0])
    start = next(((x, y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x] == 0xE6), None)
    exits = [(x, y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x] == 0xE7]
    # component of start (if start exists), else largest component
    def comp(seed):
        seen = {seed}; q = deque([seed])
        while q:
            x, y = q.popleft()
            for dx, dy in ((1,0),(-1,0),(0,1),(0,-1)):
                nx, ny = x+dx, y+dy
                if 0 <= nx < WIDTH and 0 <= ny < HEIGHT and (nx,ny) not in seen and passable(t[ny*WIDTH+nx]):
                    seen.add((nx,ny)); q.append((nx,ny))
        return seen
    allseen = set()
    comps = []
    for y in range(HEIGHT):
        for x in range(WIDTH):
            if passable(t[y*WIDTH+x]) and (x,y) not in allseen:
                c = comp((x,y)); allseen |= c; comps.append(c)
    comps.sort(key=len, reverse=True)
    if start is not None:
        sc = next(c for c in comps if start in c)
    else:
        sc = comps[0]
    exreach = [e for e in exits if e in sc]
    exregion = [next((i for i,c in enumerate(comps) if e in c), None) for e in exits]
    print(f"L{li}: start={start} comp={len(sc)} regions={len(comps)} sizes={[len(c) for c in comps[:5]]} exits={exits} reach={exreach} exit_regions={exregion}")
