"""Compare a captured frame against the level data tile by tile.

The game renders a 640x400 virtual screen (doubled to 1280x800 in the capture)
with the camera clamped to the map. For every visible map cell we sample the
capture near the cell centre and print the measured brightness next to the
symbol the level data says should be there. Anywhere the bright/dark pattern
does not track the expected wall/floor pattern is a rendering bug.

usage: tileprobe.py capture.ppm LEVEL1.CAT [scale]
"""
import sys

from catformat import load, WIDTH, HEIGHT
from shotstat import read_ppm

VW, VH = 640, 400
TILE = 16


def symfor(v):
    if v == 0x80:
        return "."
    if 0x81 <= v <= 0x8F:
        return "#"
    if 0x90 <= v <= 0x9F:
        return "="
    if 0xA0 <= v <= 0xA9:
        return "i"
    if 0xAA <= v <= 0xBF:
        return "o"
    if v == 0xE6:
        return "@"
    if v == 0xE7:
        return "X"
    if v >= 0xE8:
        return chr(ord("a") + (v - 0xE8))
    return "?"


def main():
    shot, level_file = sys.argv[1], sys.argv[2]
    w, h, px = read_ppm(shot)
    scale = w / VW
    out, _, _ = load(level_file)

    start = [(i % WIDTH, i // WIDTH) for i, v in enumerate(out) if v == 0xE6][0]
    sx, sy = start
    px_x, px_y = sx + 0.5, sy + 0.5
    cam_x = min(max(px_x * TILE - VW / 2, 0.0), WIDTH * TILE - VW)
    cam_y = min(max(px_y * TILE - VH / 2, 0.0), HEIGHT * TILE - VH)
    print(f"player {sx},{sy}  camera {cam_x:.0f},{cam_y:.0f}  capture scale {scale:g}")

    def lum(x, y):
        r, g, b = px[y][x]
        return (r * 299 + g * 587 + b * 114) // 1000

    chars = " .:-=+*#%@"

    def bucket(v):
        return chars[min(len(chars) - 1, v * len(chars) // 256)]

    x0 = int(cam_x // TILE)
    y0 = int(cam_y // TILE)
    print("map x from %d to %d, y from %d to %d" % (x0, x0 + 41, y0, y0 + 26))
    print("     expected " + " " * 32 + "   measured")
    for ty in range(y0, min(HEIGHT, y0 + 26)):
        exp, got = [], []
        for tx in range(x0, min(WIDTH, x0 + 41)):
            exp.append(symfor(out[ty * WIDTH + tx]))
            cx = int((tx * TILE + TILE / 2 + 4 - cam_x) * scale)
            cy = int((ty * TILE + TILE / 2 + 4 - cam_y) * scale)
            if 0 <= cx < w and 0 <= cy < h:
                acc = n = 0
                for yy in range(cy - 2, cy + 3):
                    for xx in range(cx - 2, cx + 3):
                        if 0 <= xx < w and 0 <= yy < h:
                            acc += lum(xx, yy)
                            n += 1
                got.append(bucket(acc // max(1, n)))
            else:
                got.append("?")
        print("%02d   %s   %s" % (ty, "".join(exp), "".join(got)))


if __name__ == "__main__":
    main()
