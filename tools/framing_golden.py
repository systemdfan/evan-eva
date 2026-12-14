# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Golden framing fingerprints, for the Rust core's differential test.

    python tools/framing_golden.py            # rewrite crates/evan/tests/golden
    python tools/framing_golden.py --check    # fail if the file is out of date

`crates/evan/tests/corpus.rs` compares its own walk of every sample against this
table.  The Python tokenizer in `src/eva` is the oracle: the goldens are how a
machine with neither Python nor the corpus can still check the same claims, which
is why they are committed even though the samples mostly are not.

Only facts go into the table - offsets, counts, tag bytes, the header string -
never pixel data or text, so a fingerprint of someone else's animation is not a
copy of it.
"""

from __future__ import annotations

import argparse
import glob
import io
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src"))
sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", errors="replace")

from eva import reader  # noqa: E402

HEADER = ("name", "size", "header", "status", "records", "resyncs", "consumed", "tags")
COMMENT = (
    "# EVA framing goldens; regenerate with `python tools/framing_golden.py`.\n"
    "# One row per sample: name, file size, header name as hex, status, record\n"
    "# count, resynchronisation count, bytes consumed, and the tag histogram as\n"
    "# `<hex tag>:<count>` sorted by tag. Facts about the files, not their data.\n"
)


def row(path: str) -> str:
    data = open(path, "rb").read()
    stream = reader.parse(data)
    counts: dict[int, int] = {}
    for record in stream.records:
        counts[record.tag] = counts.get(record.tag, 0) + 1
    tags = ",".join(f"{tag:x}:{counts[tag]}" for tag in sorted(counts))
    return "\t".join((
        os.path.basename(path),
        str(len(data)),
        # `reader` decodes the name as latin-1; encode it back to get the bytes.
        stream.header.name.encode("latin-1").hex(),
        stream.status,
        str(len(stream.records)),
        str(len(stream.resyncs)),
        str(stream.end),
        tags,
    ))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=os.path.join(
        "crates", "evan", "tests", "golden", "framing.tsv"))
    ap.add_argument("--samples", default=os.path.join("research", "samples"))
    ap.add_argument("--check", action="store_true", help="compare, do not write")
    args = ap.parse_args()

    paths = sorted(p for p in glob.glob(os.path.join(args.samples, "*.eva")))
    if not paths:
        print(f"   no samples under {args.samples}")
        return 2

    if not args.check:
        # Rewriting the whole table is how the corpus is recorded, so it is only
        # honest when the corpus is here; see research/samples/README.md.
        want = COMMENT + "\t".join(HEADER) + "\n" + "".join(
            row(path) + "\n" for path in paths)
        os.makedirs(os.path.dirname(args.out), exist_ok=True)
        with open(args.out, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(want)
        print(f"   wrote {args.out}: {len(paths)} files")
        return 0

    # Checking compares row by row: a checkout without the third-party samples
    # still has the committed synthetic ones, and must not look like a failure
    # merely because rows it cannot recompute are present.
    recorded = {}
    if os.path.exists(args.out):
        with open(args.out, encoding="utf-8") as handle:
            for line in handle:
                if line.startswith(("#", "name\t", "\n")):
                    continue
                recorded[line.split("\t", 1)[0]] = line.rstrip("\n")
    bad = 0
    for path in paths:
        got = row(path)
        name = os.path.basename(path)
        if name not in recorded:
            print(f"   no golden for {name}: run `python tools/framing_golden.py`")
            bad += 1
        elif recorded[name] != got:
            print(f"   DIFFERS {name}\n         recorded {recorded[name]}\n"
                  f"         computed {got}")
            bad += 1
    unchecked = sorted(set(recorded) - {os.path.basename(p) for p in paths})
    print(f"   {len(paths) - bad} of {len(recorded)} golden row(s) verified, "
          f"{len(unchecked)} sample(s) not on this machine")
    return 1 if bad else 0


if __name__ == "__main__":
    raise SystemExit(main())
