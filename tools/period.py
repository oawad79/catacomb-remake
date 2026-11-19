"""Column luminance profile of a horizontal band, to expose periodic artefacts."""
import sys
sys.path.insert(0, "tools")
from shotstat import read_ppm

path = sys.argv[1]
y0 = int(sys.argv[2]); y1 = int(sys.argv[3])
step = int(sys.argv[4]) if len(sys.argv) > 4 else 1
w, h, px = read_ppm(path)
cols = []
for x in range(w):
    acc = 0
    for y in range(y0, min(y1, h)):
        r, g, bl = px[y][x]
        acc += (r * 299 + g * 587 + bl * 114) // 1000
    cols.append(acc // max(1, min(y1, h) - y0))
print("mean", sum(cols) // len(cols))
for x in range(0, w, step):
    print(f"{x:4d} {cols[x]:3d}")
