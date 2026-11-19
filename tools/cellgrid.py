"""Print one 16x16 atlas cell as a grid of luminance values."""
import sys
sys.path.insert(0, "tools")
from shotstat import read_ppm

path = sys.argv[1]
cell = int(sys.argv[2])
w, h, px = read_ppm(path)
cols = w // 16
cx = (cell % cols) * 16
cy = (cell // cols) * 16
print(f"cell {cell} at ({cx},{cy})  atlas {w}x{h}")
for y in range(cy, cy + 16):
    row = []
    for x in range(cx, cx + 16):
        r, g, b = px[y][x]
        row.append(f"{(r * 299 + g * 587 + b * 114) // 1000:3d}")
    print(" ".join(row))
