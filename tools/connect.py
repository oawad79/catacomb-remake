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

BASE_EXTRA = {0x8B, 0x8C, 0x8D, 0x8E}

def make_passable(extra):
    def p(v):
        return v == 0x80 or (0xA0 <= v <= 0xBF) or v >= 0xE6 or v in extra
    return p

def reachable_exits(t, p):
    start = next(((x, y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x] == 0xE6), None)
    if start is None:
        # largest region
        best = None
        seen_all = set()
        for y in range(HEIGHT):
            for x in range(WIDTH):
                if p(t[y*WIDTH+x]) and (x,y) not in seen_all:
                    seen = { (x,y) }; q = deque([(x,y)])
                    while q:
                        a,b = q.popleft()
                        for da,db in ((1,0),(-1,0),(0,1),(0,-1)):
                            na,nb = a+da,b+db
                            if 0<=na<WIDTH and 0<=nb<HEIGHT and (na,nb) not in seen and p(t[nb*WIDTH+na]):
                                seen.add((na,nb)); q.append((na,nb))
                    seen_all |= seen
                    if best is None or len(seen) > len(best):
                        best = seen
        seed = best
    else:
        seed = {start}; q = deque([start])
        while q:
            a,b = q.popleft()
            for da,db in ((1,0),(-1,0),(0,1),(0,-1)):
                na,nb = a+da,b+db
                if 0<=na<WIDTH and 0<=nb<HEIGHT and (na,nb) not in seed and p(t[nb*WIDTH+na]):
                    seed.add((na,nb)); q.append((na,nb))
    exits = [(x, y) for y in range(HEIGHT) for x in range(WIDTH) if t[y*WIDTH+x] == 0xE7]
    return [e for e in exits if e in seed]

cands = [0x81,0x82,0x83,0x84,0x85,0x86,0x87,0x88,0x89,0x8A,0x8F,0x90,0x91]
base = make_passable(BASE_EXTRA)
print("baseline:")
for i,t in enumerate(levels):
    print(f"  L{i+1}: {reachable_exits(t, base)}")
for c in cands:
    extra = BASE_EXTRA | {c}
    p = make_passable(extra)
    res = [reachable_exits(t, p) for t in levels]
    ok = all(len(r) > 0 for r in res)
    print(f"+0x{c:02X}: ok={ok} " + " ".join(f"{len(r)}" for r in res))
