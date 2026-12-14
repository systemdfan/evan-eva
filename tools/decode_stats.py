# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Decode every sample and report what the decoder could and could not say.

    python tools/decode_stats.py            # one line per file, then the notes
    python tools/decode_stats.py -v         # also show the note histogram

A "short payload" note means a field sits past the end of the record, which the
plug-in would have read out of its own buffer: on well-formed files there should
be none of those.
"""

from __future__ import annotations

import collections
import glob
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "src"))

from eva.decoder import decode_record, name_for  # noqa: E402
from eva.reader import EVAError, parse  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent / "research" / "samples"


def main(argv: list[str]) -> int:
    verbose = "-v" in argv
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    unknown: collections.Counter = collections.Counter()
    notes: collections.Counter = collections.Counter()
    roles: collections.Counter = collections.Counter()
    total = 0
    for path in sorted(glob.glob(str(ROOT / "*.eva"))):
        with open(path, "rb") as handle:
            data = handle.read()
        try:
            stream = parse(data)
        except EVAError as exc:
            print(f"{os.path.basename(path):26} ERROR {exc}")
            continue
        level = stream.version
        counted: collections.Counter = collections.Counter()
        flagged = 0
        failures = 0
        for record in stream.records:
            total += 1
            try:
                decoded = decode_record(record, level)
            except Exception as exc:                       # noqa: BLE001
                failures += 1
                print(f"{os.path.basename(path)}: {record.tag:c}@{record.offset:x}"
                      f" raised {type(exc).__name__}: {exc}")
                continue
            counted[decoded.role] += 1
            roles[decoded.role] += 1
            if decoded.notes:
                flagged += 1
            for note in decoded.notes:
                notes[note.split(":")[0]] += 1
            if decoded.role == "ignored" and "no operation" not in name_for(
                    record.tag).meaning and "producer" not in name_for(
                    record.tag).meaning:
                unknown[record.tag] += 1
        print(f"{os.path.basename(path):26} {len(stream.records):5} records "
              f"level={level:#07x} "
              f"object={counted['object']:4} attribute={counted['attribute']:4} "
              f"state={counted['state']:3} ignored={counted['ignored']:4} "
              f"resource={counted['resource']:3} noted={flagged:4} "
              f"failed={failures}")
    print(f"\n{total} records, roles: {dict(roles)}")
    print(f"tags with no case in the dispatcher: {dict(unknown.most_common())}")
    if verbose:
        print("\nnote histogram:")
        for note, count in notes.most_common(25):
            print(f"  {count:5}  {note}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
