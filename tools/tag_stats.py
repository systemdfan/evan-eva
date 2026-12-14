# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Report what the sample corpus actually contains, per tag byte.

    python tools/tag_stats.py [GLOB ...] [--top 12]

The dispatcher in `npeva32.dll` is a switch over the tag byte, so the corpus is
the other half of the evidence: a tag that never appears in any real file is a
tag whose semantics only the plug-in knows.  This prints counts, payload-length
distributions and the record sizes each tag uses, which is what `docs/format/`
cites when it says a record is common or rare.
"""

from __future__ import annotations

import argparse
import collections
import glob
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src"))

from eva.reader import EVAError, parse  # noqa: E402

DEFAULT = os.path.join("research", "samples", "*.eva")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("pattern", nargs="*", default=None)
    ap.add_argument("--top", type=int, default=0, help="show only the N busiest tags")
    ap.add_argument("--files", action="store_true", help="list the files that use a tag")
    args = ap.parse_args()

    paths = sorted(args.pattern or [DEFAULT])
    files = []
    for pattern in paths:
        files += sorted(glob.glob(pattern)) if any(c in pattern for c in "*?[") else [pattern]

    counts: dict[int, int] = collections.Counter()
    attrs: dict[int, collections.Counter] = collections.defaultdict(collections.Counter)
    sizes: dict[int, collections.Counter] = collections.defaultdict(collections.Counter)
    users: dict[int, set[str]] = collections.defaultdict(set)
    pages = 0
    total = 0

    for path in files:
        try:
            stream = parse(open(path, "rb").read())
        except EVAError as exc:
            print(f"! {path}: {exc}")
            continue
        total += len(stream.records)
        pages += len(stream.find(ord("P")))
        for rec in stream.records:
            counts[rec.tag] += 1
            attrs[rec.tag][rec.attr] += 1
            sizes[rec.tag][rec.size] += 1
            users[rec.tag].add(os.path.basename(path))

    tags = sorted(counts, key=lambda t: (-counts[t], t))
    if args.top:
        tags = tags[: args.top]
    print(f"{len(files)} files, {total} records, {pages} 'P' page records")
    print(f"{'tag':4}{'byte':6}{'count':>7}{'files':>7}  sizes / attributes")
    for tag in tags:
        name = chr(tag) if 0x20 <= tag < 0x7F else "?"
        where = len(users[tag]) if args.files else ""
        size_line = ", ".join(f"{s}B x{n}" for s, n in sizes[tag].most_common(4))
        attr_line = ", ".join(f"0x{a:02x} x{n}" for a, n in attrs[tag].most_common(6))
        print(f"{name:4}{tag:#06x}{counts[tag]:>7}{where:>7}  {size_line}")
        print(f"{'':19}attr: {attr_line}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
