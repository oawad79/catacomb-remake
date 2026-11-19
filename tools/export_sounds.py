"""Convert the original SOUNDS.CAT PC-speaker table into a JSON asset.

The SPK container stores 18 records. Each record has a data offset, priority
and sample period byte in a 16-byte header, followed by a stream of 16-bit
8253 PIT divisors. The Rust mixer needs only those decoded values, so this
script writes them as plain JSON and lets the binary drop the .CAT file.

Usage:
    python tools/export_sounds.py [source] [output]

Defaults to `SOUNDS.CAT` and `assets/audio/sounds.json`.
"""

from __future__ import annotations

import json
import struct
import sys
from pathlib import Path

SOUND_COUNT = 18
HEADER_SIZE = 0x10
RECORD_SIZE = 16
MAGIC = b"SPK\0"

NAMES = [
    "Blocked",
    "Item",
    "Treasure",
    "BigShot",
    "Shot",
    "TagWall",
    "TagMon",
    "TagPlayer",
    "KillMon",
    "KillPlayer",
    "OpenDoor",
    "Potion",
    "Spell",
    "NoItem",
    "NoName",
    "HighScore",
    "LevelDone",
    "FoundSound",
]


def decode(data: bytes) -> dict:
    if len(data) < HEADER_SIZE + SOUND_COUNT * RECORD_SIZE:
        raise ValueError("SOUNDS.CAT header is truncated")
    if data[:4] != MAGIC:
        raise ValueError(f"expected SPK header, got {data[:4]!r}")

    starts = [
        struct.unpack_from("<H", data, HEADER_SIZE + i * RECORD_SIZE)[0]
        for i in range(SOUND_COUNT)
    ]
    bounds = starts[1:] + [len(data)]

    sounds = []
    for i, (start, end) in enumerate(zip(starts, bounds)):
        record = HEADER_SIZE + i * RECORD_SIZE
        priority = data[record + 2]
        samples = data[record + 3]
        if start >= end or end > len(data) or (end - start) % 2 != 0:
            raise ValueError(f"sound {i} has an invalid data range {start}..{end}")
        words = list(struct.unpack_from(f"<{(end - start) // 2}H", data, start))
        sounds.append(
            {
                "id": i,
                "name": NAMES[i],
                "priority": priority,
                "samples": samples,
                "data": words,
            }
        )

    return {
        "version": 1,
        "title": "SOUNDS",
        "count": SOUND_COUNT,
        "sounds": sounds,
    }


def main() -> None:
    source = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("SOUNDS.CAT")
    output = Path(sys.argv[2]) if len(sys.argv) > 2 else Path("assets/audio/sounds.json")
    document = decode(source.read_bytes())
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(
        json.dumps(document, separators=(",", ":")) + "\n", encoding="utf-8"
    )
    print(f"{source.name} -> {output.as_posix()} ({document['count']} sounds)")


if __name__ == "__main__":
    main()
