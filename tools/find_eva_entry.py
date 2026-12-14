# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Look up a FlashPoint catalogue record by a fragment of any field.

    python tools/find_eva_entry.py m1o47 [--platform EVA] [--limit 5]

FlashPoint's `game` table is the only local index of the 713 known EVA titles,
with the original URL in `applicationPath`; the content itself is not cached.
"""

import argparse
import io
import sqlite3
import sys

sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", errors="replace")

DB = r"C:\Flashpoint\Data\flashpoint.sqlite"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("needle", nargs="?", default=None)
    ap.add_argument("--platform", default=None)
    ap.add_argument("--limit", type=int, default=5)
    args = ap.parse_args()

    db = sqlite3.connect(f"file:{DB}?mode=ro", uri=True)
    cols = [r[1] for r in db.execute("pragma table_info(game)")]
    print("columns:", ",".join(cols))

    sql = "select * from game"
    wants = []
    if args.platform:
        wants.append("lower(platformId)=?")
    if wants:
        sql += " where " + " and ".join(wants)
    params = tuple(a.lower() for a in ([args.platform] if args.platform else []))

    needle = args.needle.lower() if args.needle else None
    shown = 0
    for row in db.execute(sql, params):
        if needle and needle not in " ".join(str(v) for v in row).lower():
            continue
        shown += 1
        if shown > args.limit:
            break
        for name, value in zip(cols, row):
            if value not in (None, "", 0):
                print(f"   {name} = {str(value)[:220]}")
        print("   ---")
    print(f"matched {shown - 1 if needle else shown}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
