# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
#!/usr/bin/env python3
"""Classify the embedded 'b' resources in the corpus.

A 'b' payload is whatever the paired 'O' record named, so this groups the blobs
by what they look like: a known file magic, the plug-in's own
``31 + width * height * 4`` bitmap, or neither.

    python tools/blob_stats.py
"""

from __future__ import annotations

import collections
import glob
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "src"))

from eva.decoder import FILE_MAGICS  # noqa: E402
from eva.reader import parse  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent / "research" / "samples"


def classify(blob: bytes) -> str:
    for magic, kind in FILE_MAGICS.items():
        if blob.startswith(magic):
            return f"{kind} file"
    if len(blob) >= 12:
        width = (blob[8] << 8) | blob[9]
        height = (blob[10] << 8) | blob[11]
        if width and height and len(blob) == 31 + width * height * 4:
            return f"flat {width}x{height} bitmap"
    return "unclassified"


def main() -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    totals: collections.Counter = collections.Counter()
    for path in sorted(glob.glob(str(ROOT / "*.eva"))):
        with open(path, "rb") as handle:
            stream = parse(handle.read())
        counts: collections.Counter = collections.Counter()
        for record in stream.find(ord("b")):
            size = int.from_bytes(record.body[4:8], "big")
            counts[classify(record.body[8:8 + size])] += 1
            totals["blobs"] += 1
            totals["bytes"] += size
        if not counts:
            continue
        flat = sum(v for k, v in counts.items() if k.startswith("flat"))
        other = sum(counts.values()) - flat
        print(f"{os.path.basename(path):24} blobs={sum(counts.values()):4} "
              f"flat={flat:4} other={other:4}  "
              + ", ".join(f"{k}:{v}" for k, v in counts.most_common(4)
                          if not k.startswith("flat")))
    print(f"\n{kinds_summary()}")
    print(f"{totals['blobs']} blobs, {totals['bytes']} bytes of payload")
    return 0


def kinds_summary() -> str:
    """The distinct unclassified blob shapes, to show what is not understood."""
    shapes: collections.Counter = collections.Counter()
    for path in sorted(glob.glob(str(ROOT / "*.eva"))):
        with open(path, "rb") as handle:
            stream = parse(handle.read())
        for record in stream.find(ord("b")):
            size = int.from_bytes(record.body[4:8], "big")
            blob = record.body[8:8 + size]
            kind = classify(blob)
            if kind == "unclassified":
                shapes[f"size={size} head={blob[:6].hex()}"] += 1
    top = ", ".join(f"{k} (x{v})" for k, v in shapes.most_common(4))
    return f"unclassified shapes: {top}" if top else "nothing unclassified"


if __name__ == "__main__":
    raise SystemExit(main())
