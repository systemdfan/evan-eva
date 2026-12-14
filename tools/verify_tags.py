# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Check the documented reading of a tag's payload against the whole corpus.

Each check is a numeric property the format notes predict, so a prediction can be
falsified without opening a hex editor:

    python tools/verify_tags.py            # every check
    python tools/verify_tags.py X
"""

from __future__ import annotations

import collections
import glob
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(
    os.path.abspath(__file__))), "src"))

from eva.reader import parse  # noqa: E402

PEN_STYLES = [(25, "PS_SOLID"), (76, "PS_DASH"), (127, "PS_DASHDOTDOT"),
              (178, "PS_DASHDOT"), (229, "PS_DOT"), (255, "PS_NULL")]


def corpus():
    root = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                        "research", "samples")
    for path in sorted(glob.glob(os.path.join(root, "*.eva"))):
        with open(path, "rb") as handle:
            yield os.path.basename(path), parse(handle.read())


def pen_style(value: int) -> str:
    for limit, name in PEN_STYLES:
        if value <= limit:
            return name
    return "?"


def check_x(records) -> collections.Counter:
    """difc: 'X' = attr+payload = fill0 RGBA, fill1 RGBA, pen RGBA."""
    styles = collections.Counter()
    for rec in records:
        body = bytes([rec.attr]) + rec.body
        styles[pen_style(body[11])] += 1
    return styles


def check_t(records) -> collections.Counter:
    """difc: 't' = line_style bits (2 close, 4/8 arrows, 32/64 brush, 1/16 bezier)."""
    bits = collections.Counter()
    for rec in records:
        for bit in range(8):
            if rec.attr >> bit & 1:
                bits[1 << bit] += 1
    return bits


def check_d(records) -> collections.Counter:
    """difc: 'd' = gradient direction, a small enum."""
    return collections.Counter(rec.attr for rec in records)


def check_o(records) -> collections.Counter:
    """difc: 'O' attr = 0 midi, 1 bmp, 4 eva; name follows as a C string."""
    seen = collections.Counter()
    for rec in records:
        if rec.body:
            name = rec.body[1:].split(b"\0")[0]
            seen[(rec.body[0], name.decode("cp932", "replace"))] += 1
        else:
            seen[(None, "")] += 1
    return seen


CHECKS = {"X": check_x, "t": check_t, "d": check_d, "O": check_o}


def main(argv: list[str]) -> int:
    wanted = argv or list(CHECKS)
    totals: dict[str, collections.Counter] = {k: collections.Counter() for k in wanted}
    counts: dict[str, int] = {k: 0 for k in wanted}
    for _, stream in corpus():
        for key in wanted:
            hits = stream.find(ord(key))
            counts[key] += len(hits)
            if hits:
                totals[key].update(CHECKS[key](hits))
    for key in wanted:
        print(f"{key}: {counts[key]} records in the corpus")
        for value, count in totals[key].most_common(14):
            print(f"    {value!r:36} x{count}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
