# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""What the two terminator bytes actually are in the corpus.

    python tools/terminator_stats.py

`docs/format/framing.md` claims the terminator is `ff ff` in the real files and
the shipped test helper writes `ff 00`, which is only what the plug-in tolerates
(it reads the attribute byte and never looks at it). This prints the truth per
file so the sentence can say "all 14" instead of "all five".
"""

from __future__ import annotations

import glob
import io
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src"))
sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", errors="replace")

from eva import reader  # noqa: E402


def main() -> int:
    paths = sorted(glob.glob(os.path.join("research", "samples", "*.eva")))
    counts: dict[str, int] = {}
    for path in paths:
        data = open(path, "rb").read()
        stream = reader.parse(data)
        pair = data[stream.end - 2:stream.end]
        counts[pair.hex()] = counts.get(pair.hex(), 0) + 1
        extra = len(data) - stream.end
        print(f"{os.path.basename(path):<32} terminator={pair.hex()} trailing={extra}")
    print("\nterminator pairs:", counts)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
