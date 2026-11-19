import struct, os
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

here = os.path.dirname(os.path.abspath(__file__))
levels = []
for li in range(1, 11):
    raw = open(os.path.join(here, "..", f"LEVEL{li}.CAT"), "rb").read()
    levels.append(decompress(raw[4:], struct.unpack("<H", raw[0:2])[0]))

def p(v):
    return v == 0x80 or (0xA0 <= v <= 0xBF) or v >= 0xE6 or (0x8B <= v <= 0x8E)

def comp_from(t, seeds):
    seen = set(seeds); q = deque(seeds)
    while q:
        x,y = q.popleft()
        for dx,dy in ((1,0),(-1,0),(0,1),(0,-1)):
            nx,ny = x+dx,y+dy
            if 0<=nx<WIDTH and 0<=ny<HEIGHT and (nx,ny) not in seen and p(t[ny*WIDTH+nx]):
                seen.add((nx,ny)); q.append((nx,ny))
    return seen

def report(t, label):
    start = next(((x, y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x] == 0xE6), None)
    exits = [(x, y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x] == 0xE7]
    if start is None:
        # pick region containing the exit
        seed = comp_from(t, [exits[0]]) if exits else set()
    else:
        seed = comp_from(t, [start])
    reach = [e for e in exits if e in seed]
    print(f"{label}: start={start} exits={exits} reach={reach} size={len(seed)}")

for i,t in enumerate(levels):
    report(t, f"L{i+1} rowmajor")
    tr = bytes(t[x*WIDTH+y] for y in range(HEIGHT) for x in range(WIDTH))
    report(tr, f"L{i+1} colmajor")
