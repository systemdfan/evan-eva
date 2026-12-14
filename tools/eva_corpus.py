# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""List FlashPoint's EVA entries with the content hash the Archive used.

    python tools/eva_corpus.py [--limit 40] [--json]

FlashPoint keeps 713 EVA titles in its catalogue but ships none of the content
(``game_data.presentOnDisk`` is 0).  ``game_data.sha256`` plus the launcher's
cache servers are enough to fetch a file by hash, which is how this script's
output is meant to be used.
"""

import argparse
import io
import json
import sqlite3
import sys

sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", errors="replace")

DB = r"C:\Flashpoint\Data\flashpoint.sqlite"


def cache_servers() -> list[str]:
    """The mirrors FlashPoint itself would download from."""
    out = []
    for path in (r"C:\Flashpoint\Data\services.json",
                 r"C:\Flashpoint\extConfig.json",
                 r"C:\Flashpoint\preferences.json"):
        try:
            blob = json.load(open(path, encoding="utf-8"))
        except OSError:
            continue
        for key, value in _walk(blob):
            if "url" in key.lower() or "server" in key.lower():
                if isinstance(value, str) and value.startswith("http"):
                    out.append(value)
    return sorted(set(out))


def _walk(node):
    if isinstance(node, dict):
        for key, value in node.items():
            yield key, value
            yield from _walk(value)
    elif isinstance(node, list):
        for item in node:
            yield from _walk(item)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--limit", type=int, default=40)
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()

    db = sqlite3.connect(f"file:{DB}?mode=ro", uri=True)
    rows = db.execute(
        """
        select g.title, g.source, gd.launchCommand, gd.path, gd.size,
               gd.sha256, gd.presentOnDisk
          from game g
          left join game_data gd on gd.id = g.activeDataId
         where lower(g.platformId) = 'eva'
         order by g.title
         limit ?
        """,
        (args.limit,),
    ).fetchall()

    if args.json:
        print(json.dumps([dict(zip(
            ("title", "source", "launchCommand", "path", "size", "sha256",
             "presentOnDisk"), r)) for r in rows],
            ensure_ascii=False, indent=1))
    else:
        for title, source, launch, path, size, sha, on_disk in rows:
            target = launch or source or ""
            print(f"{(title or '')[:30]:30} {str(path)[:44]:44} "
                  f"{size or 0:>8} {str(sha)[:16]}")
            print(f"    {str(target)[:120]}")
    print(f"--- {len(rows)} rows")
    print("cache servers:", ", ".join(cache_servers()) or "none found")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
