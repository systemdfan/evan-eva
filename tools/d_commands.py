# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
#!/usr/bin/env python3
"""Decode every ``'D'`` command record in the corpus.

    python tools/d_commands.py [GLOB ...]

``'D'`` carries a 2-byte id, four big-endian coordinates, a command byte and
command-specific arguments; see ``docs/format/scene-records.md``.  This prints
the command-code histogram with one worked example each, because the plug-in's
builder (``FUN_10008170``) branches on that byte and the corpus is what shows
which branches are real.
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
    ap.add_argument("pattern", nargs="*")
    args = ap.parse_args()
    files = []
    for pattern in args.pattern or [DEFAULT]:
        files += sorted(glob.glob(pattern)) if any(c in pattern for c in "*?[") else [pattern]

    seen: dict[int, list] = {}
    count: collections.Counter = collections.Counter()
    pages_of: dict[int, set] = collections.defaultdict(set)
    for path in files:
        try:
            stream = parse(open(path, "rb").read())
        except EVAError as exc:
            print(f"! {path}: {exc}")
            continue
        for rec in stream.records:
            if rec.tag != ord("D"):
                continue
            head = rec.body[:11]
            if len(head) < 11:
                print(f"! {path}: short 'D' at 0x{rec.offset:x}")
                continue
            x1, y1, x2, y2 = (head[i] << 8 | head[i + 1] for i in (2, 4, 6, 8))
            cmd = head[10]
            count[cmd] += 1
            pages_of[cmd].add(os.path.basename(path))
            seen.setdefault(cmd, []).append(
                (os.path.basename(path), rec, (x1, y1, x2, y2)))

    total = sum(count.values())
    print(f"{total} 'D' records over {len(files)} files")
    for cmd in sorted(count):
        files_with = len(pages_of[cmd])
        name, rec, rect = seen[cmd][0]
        tail = rec.body[11:]
        print(f"  cmd {cmd:#04x} ({cmd:3d})  x{count[cmd]:<5} in {files_with} file(s)"
              f"   id=0x{rec.u16(0):04x} rect={rect}")
        if tail:
            text = "".join(chr(c) if 0x20 <= c < 0x7F else "." for c in tail)
            print(f"        args {tail.hex(' ')}  |{text}|")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
