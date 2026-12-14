# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
#!/usr/bin/env python3
"""Find the function that contains an address, from the Ghidra export index.

    python tools/find_fn.py ADDRESS [ADDRESS ...]

The decompiled files are named after their entry point, but Ghidra labels some
targets indirectly (a `TIMERPROC &LAB_100228e0`, a jump-table slot).  This reads
``decompile-index.json`` and answers "which function's body covers 0x100228e0",
which is how a callback found only by address gets opened.
"""

from __future__ import annotations

import argparse
import json
import os

INDEX = os.path.join("research", "ghidra", "decompiled", "decompile-index.json")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("address", nargs="+")
    ap.add_argument("--index", default=INDEX)
    ap.add_argument("--callers", action="store_true",
                    help="also list functions whose text mentions the address")
    args = ap.parse_args()

    raw = json.load(open(args.index, encoding="utf-8"))
    entries = raw["functions"] if isinstance(raw, dict) else raw
    print(f"{len(entries)} functions from {args.index}")
    targets = [int(a, 16) for a in args.address]
    for target in targets:
        hits = []
        for entry in entries:
            address = entry.get("address", "")
            if ":" in address:
                address = address.rsplit(":", 1)[-1]
            try:
                start = int(address, 16)
            except ValueError:
                continue
            for body in entry.get("body", {}).get("ranges", []):
                if int(body["start"], 16) <= target <= int(body["end"], 16):
                    hits.append(entry)
        print(f"0x{target:08x}")
        for entry in hits:
            print(f"   {entry['name']}  {entry['relative_path']}")
        if not hits:
            print("   no function body covers this address")

    if args.callers:
        root = os.path.dirname(args.index)
        for target in targets:
            needle = hex(target).lower().replace("0x", "0x")
            print(f"\nreferences to {needle}:")
            for name in sorted(os.listdir(os.path.join(root, "functions"))):
                text = open(os.path.join(root, "functions", name), encoding="utf-8").read()
                if needle in text.lower():
                    print(f"   {name}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
