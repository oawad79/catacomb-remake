"""Print a level map with a distinct character per tile value, plus a legend."""
import sys
sys.path.insert(0, "tools")
from catformat import load, WIDTH, HEIGHT

path = sys.argv[1]
out, _, _ = load(path)
counts = {}
for v in out:
    counts[v] = counts.get(v, 0) + 1

# Stable character allocation in tile order.
chars = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ@#$%&*+=~^`'\"<>/\\|;:!?"
values = sorted(counts)
sym = {v: (chars[i] if i < len(chars) else "?") for i, v in enumerate(values)}
print("    " + "".join(str(x % 10) for x in range(WIDTH)))
for y in range(HEIGHT):
    print(f"{y:02d}  " + "".join(sym[out[y * WIDTH + x]] for x in range(WIDTH)))
print()
for v in values:
    print(f"  0x{v:02X} {sym[v]}  {counts[v]}")
