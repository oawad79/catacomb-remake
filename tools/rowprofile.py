"""Row luminance profile of a vertical band."""
import sys
sys.path.insert(0, "tools")
from shotstat import read_ppm

path = sys.argv[1]
x0 = int(sys.argv[2]); x1 = int(sys.argv[3])
w, h, px = read_ppm(path)
print(f"{w}x{h} cols {x0}..{x1}")
for y in range(h):
    acc = 0
    for x in range(x0, min(x1, w)):
        r, g, b = px[y][x]
        acc += (r * 299 + g * 587 + b * 114) // 1000
    print(f"{y:4d} {acc // max(1, min(x1, w) - x0):3d}")
