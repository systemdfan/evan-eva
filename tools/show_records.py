# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
#!/usr/bin/env python3
"""Print selected records of an EVA file in hex and text.

    python tools/show_records.py [-t TAG]... [-n COUNT] FILE [FILE...]

Tags are given as characters or numbers: ``O`` or ``0x4f``.  Handy when a handler
in the plug-in reads a record as several fields and the plain record dump hides
that.  ``-n`` caps how many matching records are printed per file.
"""

from __future__ import annotations

import argparse
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src"))

from eva.reader import EVAError, parse  # noqa: E402


def as_tag(text: str) -> int:
    if text.lower().startswith("0x"):
        return int(text, 0)
    if len(text) == 1:
        return ord(text)
    raise SystemExit(f"cannot read {text!r} as a tag byte")


def printable(blob: bytes) -> str:
    return "".join(chr(c) if 0x20 <= c < 0x7F else "." for c in blob)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("files", nargs="+")
    ap.add_argument("-t", "--tag", action="append", type=as_tag, dest="tags")
    ap.add_argument("-n", "--limit", type=int, default=12)
    ap.add_argument("--width", type=int, default=24, help="payload bytes per line")
    args = ap.parse_args()
    if not args.tags:
        ap.error("give at least one -t TAG")

    wanted = set(args.tags)
    for path in args.files:
        try:
            stream = parse(open(path, "rb").read())
        except (OSError, EVAError) as exc:
            print(f"== {path}: {exc}")
            continue
        hits = [r for r in stream.records if r.tag in wanted]
        print(f"== {path}  showing {min(len(hits), args.limit)} of {len(hits)} records")
        for rec in hits[: args.limit]:
            print(f"   0x{rec.offset:06x} {rec.tag:c} attr=0x{rec.attr:02x} "
                  f"size={rec.size}")
            body = rec.body
            for off in range(0, max(len(body), 1), args.width):
                chunk = body[off:off + args.width]
                print(f"           {chunk.hex(' '):<{args.width * 3}} |{printable(chunk)}|")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
