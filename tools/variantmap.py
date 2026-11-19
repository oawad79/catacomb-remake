"""Visualise the floor-variant hash distribution over the 64x64 map."""

def h32(x, y, seed):
    M = 0xFFFFFFFF
    v = ((x & M) * 0x27d4_eb2d) & M
    v ^= ((y & M) * 0x1656_67b1) & M
    v ^= ((seed & M) * 0x85eb_ca6b) & M
    v ^= v >> 15
    v = (v * 0x2545_f491) & M
    v ^= v >> 13
    return v

def variant(x, y):
    return (h32(x, y, 0x51ed) >> 4) & 3

counts = [0, 0, 0, 0]
for y in range(64):
    for x in range(64):
        counts[variant(x, y)] += 1
print("counts", counts)
print("    " + "".join(str(x % 10) for x in range(64)))
for y in range(64):
    print(f"{y:3d} " + "".join(".123"[variant(x, y) - 0] if variant(x, y) else "0" for x in range(64)))
