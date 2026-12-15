# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Print what every page of every sample looks like: duration, objects, kinds.

    python tools/page_stats.py [glob]

The plug-in plays a page by handing its container to the draw path, and that
container is a node of the show's chain (``functions/0x1000eaf0.c:17-28``), so how
long a page runs and what it created are the two facts a player needs. The first
``'P'`` stamps its duration on the host's own node and every later one allocates a
fresh node before reading (``functions/0x10004d50.c:141-161``), so ``pages - 1`` is
the frame count. One pairing in the output is worth reading carefully: frame ``j``
holds the duration of page ``j`` and the objects of page ``j + 1``, so a line here
says what page ``j`` ran for *and* created, and those two land on two different
frames. The first page is printed with the others because that is the claim to check
on it: no sample here creates an object on its first page, which is what the
frame-equals-node reading predicts.
"""

import collections
import glob
import io
import sys

sys.path.insert(0, ".")
from src.eva.reader import parse  # noqa: E404

#: tags that create an object, and the letter this project calls their kind
CREATES = {
    0x40: "@f",
    0x41: "A",
    0x44: "D",
    0x46: "F",
    0x47: "G",
    0x4C: "L",
    0x51: "Q",
    0x52: "R",
    0x54: "T",
    0x55: "U",
    0x73: "s",
    0x75: "u",
}


def main() -> int:
    out = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8")
    pattern = sys.argv[1] if len(sys.argv) > 1 else "research/samples/*.eva"
    for path in sorted(glob.glob(pattern)):
        stream = parse(open(path, "rb").read())
        pages = []
        page = collections.Counter()
        for rec in stream.records:
            if rec.tag == 0x50:  # 'P'
                pages.append((rec.attr * 0x100 + (rec.body[0] if rec.body else 0), page))
                page = collections.Counter()
            elif rec.tag in CREATES:
                page[CREATES[rec.tag]] += 1
        pages.append((0, page))
        name = path.replace("\\", "/").split("/")[-1]
        print(f"\n{name}  {len(pages)} page(s)", file=out)
        for at, (duration, kinds) in enumerate(pages):
            total = sum(kinds.values())
            flat = " ".join(f"{k}{v}" for k, v in sorted(kinds.items()))
            print(
                f"  page {at + 1:<4} cs={duration:<6} objects={total:<5} {flat}",
                file=out,
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
