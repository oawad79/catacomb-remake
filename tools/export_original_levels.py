"""Convert the shareware LEVEL*.CAT files into decoded level JSON assets.

Each output mirrors the Watabou asset layout: a small top-level object with a
version, title, dimensions and the raw 64x64 tile-id grid. The RLE container is
fully decoded here, so the Rust side no longer needs the original .CAT files.

Usage:
    python tools/export_original_levels.py [source_dir] [output_dir]

Defaults to the project root and `assets/original`. It processes LEVEL1.CAT
through LEVEL10.CAT and writes level1.json through level10.json.
"""

from __future__ import annotations

import json
import struct
import sys
from pathlib import Path

WIDTH = 64
HEIGHT = 64
SIZE = WIDTH * HEIGHT


def decompress(data: bytes, out_size: int = SIZE) -> list[int]:
    out: list[int] = []
    i = 0
    while len(out) < out_size:
        if i >= len(data):
            raise ValueError("truncated RLE stream")
        token = data[i]
        i += 1
        if token < 0x80:
            if i >= len(data):
                raise ValueError("truncated run value")
            out.extend([data[i]] * (token + 3))
            i += 1
        else:
            count = token - 0x7F
            out.extend(data[i : i + count])
            i += count
    return out[:out_size]


def decode_level(path: Path) -> list[int]:
    raw = path.read_bytes()
    if len(raw) < 4:
        raise ValueError(f"{path.name}: file too short")
    size = struct.unpack("<H", raw[:2])[0]
    if size != SIZE:
        raise ValueError(f"{path.name}: expected payload {SIZE}, got {size}")
    return decompress(raw[4:], size)


def main() -> None:
    source = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(".")
    output = Path(sys.argv[2]) if len(sys.argv) > 2 else Path("assets/original")
    output.mkdir(parents=True, exist_ok=True)

    for number in range(1, 11):
        src = source / f"LEVEL{number}.CAT"
        tiles = decode_level(src)
        document = {
            "version": 1,
            "title": f"LEVEL{number}",
            "width": WIDTH,
            "height": HEIGHT,
            "tiles": tiles,
        }
        dst = output / f"level{number}.json"
        dst.write_text(
            json.dumps(document, separators=(",", ":")) + "\n", encoding="utf-8"
        )
        print(f"{src.name} -> {dst.as_posix()}")


if __name__ == "__main__":
    main()
