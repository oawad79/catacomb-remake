"""Turn a PPM/BMP screenshot into a coarse text rendering plus palette stats.

Lets us eyeball the game without an image viewer.
"""
import struct
import sys
from collections import Counter


def read_ppm(path):
    d = open(path, "rb").read()
    if d[:2] != b"P6":
        raise SystemExit("not a P6 PPM")
    parts = []
    i = 2
    while len(parts) < 3:
        while d[i:i + 1].isspace():
            i += 1
        if d[i:i + 1] == b"#":
            while d[i:i + 1] not in (b"\n", b"\r"):
                i += 1
            continue
        j = i
        while not d[j:j + 1].isspace():
            j += 1
        parts.append(int(d[i:j]))
        i = j
    i += 1
    w, h, _ = parts
    px = []
    for y in range(h):
        row = []
        base = i + y * w * 3
        for x in range(w):
            k = base + x * 3
            row.append((d[k], d[k + 1], d[k + 2]))
        px.append(row)
    return w, h, px


def read_bmp(path):
    d = open(path, "rb").read()
    if d[:2] != b"BM":
        raise SystemExit("not a BMP")
    off = struct.unpack_from("<I", d, 10)[0]
    w = struct.unpack_from("<i", d, 18)[0]
    h = struct.unpack_from("<i", d, 22)[0]
    bpp = struct.unpack_from("<H", d, 28)[0]
    flip = h > 0
    h = abs(h)
    stride = ((w * bpp + 31) // 32) * 4
    step = bpp // 8
    px = []
    for y in range(h):
        base = off + (h - 1 - y) * stride if flip else off + y * stride
        row = []
        for x in range(w):
            k = base + x * step
            row.append((d[k + 2], d[k + 1], d[k]))
        px.append(row)
    return w, h, px


def main():
    path = sys.argv[1]
    cols = int(sys.argv[2]) if len(sys.argv) > 2 else 96
    if path.lower().endswith((".ppm", ".pnm")):
        w, h, px = read_ppm(path)
    else:
        w, h, px = read_bmp(path)
    rows = max(1, int(cols * h / w / 2.1))

    hist = Counter()
    for y in range(0, h, 3):
        for x in range(0, w, 3):
            hist[px[y][x]] += 1
    total = sum(hist.values())
    nonblack = sum(c for p, c in hist.items() if sum(p) > 40)

    ramp = " .:-=+*#%@"
    out = []
    for ry in range(rows):
        line = []
        for rx in range(cols):
            x0 = rx * w // cols
            x1 = max(x0 + 1, (rx + 1) * w // cols)
            y0 = ry * h // rows
            y1 = max(y0 + 1, (ry + 1) * h // rows)
            acc = n = 0
            for y in range(y0, y1):
                for x in range(x0, x1):
                    r, g, b = px[y][x]
                    acc += (r * 299 + g * 587 + b * 114) // 1000
                    n += 1
            v = acc // max(1, n)
            line.append(ramp[min(len(ramp) - 1, v * len(ramp) // 256)])
        out.append("".join(line))

    print("size %dx%d  sampled %d px  non-black %.1f%%" % (w, h, total, nonblack * 100.0 / total))
    print("top colours:")
    for c, n in hist.most_common(14):
        print("   #%02x%02x%02x  %5.2f%%" % (c[0], c[1], c[2], n * 100.0 / total))
    print()
    for line in out:
        print(line)


if __name__ == "__main__":
    main()
