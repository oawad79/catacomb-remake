"""Crop regions of a capture and print them as ASCII art.

usage: crop.py capture.ppm x0 y0 x1 y1 cols [...]   (repeatable groups)
Or with no coordinates it prints a canned set of game regions.
"""
import sys

from shotstat import read_ppm

RAMP = " .:-=+*#%@"


def main():
    path = sys.argv[1]
    w, h, px = read_ppm(path)
    args = sys.argv[2:]
    regions = []
    if args:
        for i in range(0, len(args), 5):
            x0, y0, x1, y1, cols = map(int, args[i:i + 5])
            regions.append((f"{x0},{y0}-{x1},{y1}", x0, y0, x1, y1, cols))
    else:
        regions = [
            ("hud row one", 0, 2, 640, 24, 160),
            ("hud row two", 0, 26, 460, 48, 120),
            ("hud counters", 660, 2, 1280, 24, 155),
        ]
    for name, x0, y0, x1, y1, cols in regions:
        rows = max(1, int(cols * (y1 - y0) / (x1 - x0) / 2.1))
        print(f"== {name}  ({x0},{y0})-({x1},{y1})  {cols}x{rows}")
        for ry in range(rows):
            line = []
            for rx in range(cols):
                a = x0 + rx * (x1 - x0) // cols
                b = x0 + max(rx + 1, (rx + 1) * (x1 - x0) // cols)
                c = y0 + ry * (y1 - y0) // rows
                d = y0 + max(ry + 1, (ry + 1) * (y1 - y0) // rows)
                acc = n = 0
                for y in range(max(0, c), min(h, d)):
                    for x in range(max(0, a), min(w, b)):
                        r, g, bb = px[y][x]
                        acc += (r * 299 + g * 587 + bb * 114) // 1000
                        n += 1
                line.append(RAMP[min(9, (acc // max(1, n)) * 10 // 256)])
            print("".join(line))


if __name__ == "__main__":
    main()
