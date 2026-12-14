# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
#!/usr/bin/env python3
"""Draw 'b' resource blobs as ASCII so the pixel layout can be read in a terminal.

    python tools/stamp_ascii.py EVA_FILE [-n COUNT] [--plane N]

Each blob is a 31-byte header followed by ``width*height`` 4-byte pixels.  The
plug-in never looks inside, so the byte order has to come from the data itself:
one plane of every pixel is printed as grey-level art.  If the art is a picture,
that plane is the image channel.
"""

from __future__ import annotations

import argparse
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src"))

from eva.reader import parse  # noqa: E402

HEADER = 31
SHADES = " .:-=+*#%@"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("file")
    ap.add_argument("-n", "--count", type=int, default=3)
    ap.add_argument("--plane", type=int, default=3, help="byte index to draw")
    ap.add_argument("--start", type=int, default=0)
    args = ap.parse_args()

    stream = parse(open(args.file, "rb").read())
    blobs = []
    for rec in stream.records:
        if rec.tag == ord("b"):
            size = int.from_bytes(rec.body[4:8], "big")
            blobs.append((rec.offset, rec.body[8:8 + size]))

    print(f"{len(blobs)} 'b' blobs")
    for offset, blob in blobs[args.start:args.start + args.count]:
        width = int.from_bytes(blob[8:10], "big")
        height = int.from_bytes(blob[10:12], "big")
        pixels = blob[HEADER:]
        print(f"\n0x{offset:06x} {width}x{height} header={blob[:HEADER].hex(' ')}")
        if len(pixels) != width * height * 4:
            print("   pixel count mismatch")
            continue
        planes = [set() for _ in range(4)]
        for i in range(0, len(pixels), 4):
            for p in range(4):
                planes[p].add(pixels[i + p])
        print(f"   distinct per plane: {[len(p) for p in planes]}")
        for y in range(height):
            row = ""
            for x in range(width):
                value = pixels[(y * width + x) * 4 + args.plane]
                row += SHADES[min(9, value * 10 // 256)]
            print(f"   |{row}|")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
