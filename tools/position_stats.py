# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Measure the list positions the samples put in their create records.

    python tools/position_stats.py

The plug-in splices a new object into the keyframe chain of whoever stands at
that 1-based position of its type list (`FUN_10003b50`), so whether real files
ever use a non-zero position decides how much of that machinery a reader has to
model.  Position 0 means "no positional insert" (`functions/0x10003b50.c:24`).
"""

import collections
import glob
import io
import sys

sys.path.insert(0, ".")
from src.eva.reader import parse  # noqa: E404

#: tags whose list position is the b16 at payload[0]
BY_B16 = (0x4C, 0x54, 0x51, 0x41, 0x40, 0x44, 0x47)
#: tags whose list position is the attribute byte itself
BY_ATTR = (0x52, 0x46, 0x73, 0x55, 0x75)


def main() -> int:
    out = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8")
    hist: dict[str, collections.Counter] = collections.defaultdict(collections.Counter)
    for path in sorted(glob.glob("research/samples/*.eva")):
        stream = parse(open(path, "rb").read())
        for rec in stream.records:
            if rec.tag in BY_B16:
                name = f"{rec.tag:c}"
                hist[name][rec.u16(0) if len(rec.body) >= 2 else "short"] += 1
            elif rec.tag in BY_ATTR:
                hist[f"{rec.tag:c}"][rec.attr] += 1
    for name, counter in hist.items():
        total = sum(counter.values())
        print(
            f"{name:>2} n={total:<6} zero={counter[0]:<6} "
            + " ".join(f"{v}:{c}" for v, c in counter.most_common(8)),
            file=out,
        )
    print(file=out)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
