import sys
from catformat import load, classify, WIDTH, HEIGHT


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
    fn = sys.argv[1] if len(sys.argv) > 1 else "LEVEL1.CAT"
    out, used, total = load(fn)
    print("%s: %d/%d bytes used, %d distinct tiles" % (fn, used, total, len(set(out))))
    for y in range(HEIGHT):
        row = "".join(symfor(out[y * WIDTH + x]) for x in range(WIDTH))
        print("%02d %s" % (y, row))
    counts = {}
    for v in out:
        counts[v] = counts.get(v, 0) + 1
    for v in sorted(counts):
        print("  0x%02X %-11s %5d" % (v, classify(v), counts[v]))


if __name__ == "__main__":
    main()
