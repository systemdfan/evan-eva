# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Count the ``'S'`` records of every sample and the page each one lands on.

    python tools/label_stats.py

The plug-in stores the label on the container, and a container belongs to one
page (`docs/format/records.md`), so how often a file says ``'S'`` more than once
decides whether "a label per page" is a claim the samples can even test.
"""

import glob
import io
import sys

sys.path.insert(0, ".")
from src.eva.reader import parse  # noqa: E404


def main() -> int:
    out = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8")
    total = 0
    files = 0
    for path in sorted(glob.glob("research/samples/*.eva")):
        stream = parse(open(path, "rb").read())
        files += 1
        page = 1
        labels = []
        for rec in stream.records:
            if rec.tag == 0x50:  # 'P'
                page += 1
            elif rec.tag == 0x53:  # 'S'
                labels.append((page, bytes(rec.body)))
        total += len(labels)
        print(
            f"{path.split('/')[-1]:<28} pages={page:<4} labels={len(labels):<3} "
            + " ".join(f"p{p}:{text!r}" for p, text in labels[:3]),
            file=out,
        )
    print(f"\n{total} labels in {files} files", file=out)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
