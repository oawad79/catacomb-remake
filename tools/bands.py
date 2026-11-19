"""Render a capture as a structural ASCII map: characters by luminance band."""
import sys
sys.path.insert(0, "tools")
from shotstat import read_ppm

path = sys.argv[1]
cols = int(sys.argv[2]) if len(sys.argv) > 2 else 120
w, h, px = read_ppm(path)
rows = max(1, int(cols * h / w / 2.1))
bands = [(  0, " "), ( 30, "."), ( 55, ":"), ( 80, "-"),
         (110, "="), (140, "+"), (175, "*"), (210, "#"), (240, "@")]
print(f"{w}x{h} -> {cols}x{rows}")
half = 0
for ry in range(rows):
    line = []
    for rx in range(cols):
        x0 = rx * w // cols; x1 = max(x0 + 1, (rx + 1) * w // cols)
        y0 = ry * h // rows; y1 = max(y0 + 1, (ry + 1) * h // rows)
        acc = n = 0
        for y in range(y0, y1):
            for x in range(x0, x1):
                r, g, b = px[y][x]
                acc += (r * 299 + g * 587 + b * 114) // 1000
                n += 1
        v = acc // max(1, n)
        ch = " "
        for t, c in bands:
            if v >= t:
                ch = c
        line.append(ch)
    print(f"{ry:02d} " + "".join(line))
