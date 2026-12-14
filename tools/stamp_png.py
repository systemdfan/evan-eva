# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
#!/usr/bin/env python3
"""Render 'b' resource blobs several ways and write one contact sheet.

    python tools/stamp_png.py EVA_FILE OUT_PREFIX

The plug-in only skips 'b' payloads, so the only way to learn what 9VAe wrote in
them is to draw them.  Each blob is ``ff ff 'N' 00`` + u32be size + 31-byte
header + ``width*height`` 4-byte pixels, with width/height as big-endian u16 at
header+8/+10.  Candidate pixel orders are drawn side by side so the right one
stands out.
"""

from __future__ import annotations

import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src"))

from PIL import Image  # noqa: E402

from eva.reader import parse  # noqa: E402

HEADER = 31
ORDERS = {
    "0,1,2=RGB,3=A": (0, 1, 2, 3),
    "3=RGB?,0=A": (3, 2, 1, 0),
    "1,2,3=RGB,0=A": (1, 2, 3, 0),
    "2,1,0=RGB,3=A": (2, 1, 0, 3),
}


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    path, prefix = sys.argv[1], sys.argv[2]
    stream = parse(open(path, "rb").read())
    blobs = []
    for rec in stream.records:
        if rec.tag != ord("b"):
            continue
        body = rec.body
        size = int.from_bytes(body[4:8], "big")
        blobs.append(body[8:8 + size])
    print(f"{len(blobs)} 'b' blobs in {path}")

    tiles = []
    for index, blob in enumerate(blobs[:4]):
        width = int.from_bytes(blob[8:10], "big")
        height = int.from_bytes(blob[10:12], "big")
        pixels = blob[HEADER:]
        print(f"  [{index}] blob={len(blob)} {width}x{height} "
              f"header={blob[:HEADER].hex(' ')} body={len(pixels)}")
        if len(pixels) != width * height * 4:
            print("      pixel count != width*height*4, skipped")
            continue
        for name, order in ORDERS.items():
            flat = bytearray()
            for offset in range(0, len(pixels), 4):
                px = pixels[offset:offset + 4]
                r, g, b, a = (px[i] for i in order)
                # alpha is often 0x80 everywhere; boost so a shape is visible
                flat += bytes((r, g, b, min(255, a * 2)))
            image = Image.frombytes("RGBA", (width, height), bytes(flat))
            image = image.resize((width * 10, height * 10), Image.NEAREST)
            target = f"{prefix}-{index:02d}-{order[0]}{order[1]}{order[2]}{order[3]}.png"
            image.save(target)
            tiles.append((name, target, image))
            print(f"      wrote {target}")

    for name, target, _image in tiles:
        print(f"   {name:22} {target}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
