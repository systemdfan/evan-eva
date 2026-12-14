# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Find EVA content that FlashPoint actually has on disk.

    python tools/eva_unpack.py [--out research/samples] [--limit N] [--list]

FlashPoint keeps archived content as zip files under ``Active/content`` named by
the game's ``activeDataId``; ``game_data.path`` gives the file name and
``game_data.presentOnDisk`` says whether it was fetched.  This copies every
``.eva`` found in those zips into a corpus directory and prints a manifest, so
the parser can be validated against real files instead of hand-built ones.
"""

from __future__ import annotations

import argparse
import io
import os
import shutil
import sqlite3
import sys
import zipfile

sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", errors="replace")

DB = r"C:\Flashpoint\Data\flashpoint.sqlite"
ROOTS = (r"C:\Flashpoint\Active\content", r"C:\Flashpoint\Data\content",
         r"C:\Flashpoint\Legacy\archives", r"C:\Flashpoint")


def zip_index() -> dict[str, str]:
    """Map a zip file name to its full path, for every zip under ROOTS."""
    index: dict[str, str] = {}
    for root in ROOTS:
        for dirpath, _dirs, files in os.walk(root):
            for name in files:
                if name.lower().endswith((".zip", ".7z")):
                    index.setdefault(name.lower(), os.path.join(dirpath, name))
        if index:
            break
    return index


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=r"research/samples")
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--list", action="store_true", help="only report, do not copy")
    args = ap.parse_args()

    db = sqlite3.connect(f"file:{DB}?mode=ro", uri=True)
    rows = db.execute(
        """
        select g.title, gd.path, gd.sha256, gd.size, gd.launchCommand
          from game g left join game_data gd on gd.id = g.activeDataId
         where lower(g.platformId) = 'eva' and gd.presentOnDisk = 1
           and coalesce(gd.path, '') <> ''
         order by g.title
        """
    ).fetchall()
    print(f"{len(rows)} EVA entries claim content on disk")

    index = zip_index()
    print(f"{len(index)} archives indexed under {ROOTS[0]}")
    if args.limit:
        rows = rows[: args.limit]

    found = kept = 0
    manifest: list[str] = []
    for title, path, sha, size, launch in rows:
        archive = index.get(path.lower())
        if not archive:
            continue
        found += 1
        try:
            zf = zipfile.ZipFile(archive)
            names = [n for n in zf.namelist() if n.lower().endswith(".eva")]
        except (OSError, zipfile.BadZipFile) as exc:
            print(f"  ! {path}: {exc}")
            continue
        if not names:
            print(f"  - {os.path.basename(archive)}: no .eva, has {zf.namelist()[:4]}")
            continue
        for name in names:
            safe = os.path.basename(name)
            manifest.append(f"{title}\t{safe}\t{zf.getinfo(name).file_size}\t"
                            f"{os.path.basename(archive)}\t{sha}")
            if args.list:
                continue
            target = os.path.join(args.out, safe)
            if os.path.exists(target):
                continue
            with zf.open(name) as src, open(target, "wb") as dst:
                shutil.copyfileobj(src, dst)
            kept += 1
        zf.close()

    print(f"archives present: {found}/{len(rows)}")
    for line in manifest:
        print("   ", line)
    if not args.list:
        print(f"copied {kept} .eva files into {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
