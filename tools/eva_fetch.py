# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Collect real .eva samples for the corpus.

    python tools/eva_fetch.py [--out research/samples/incoming] [--tries 3]
                              [--url URL ...] [--direct]
    python tools/eva_fetch.py --prior-art      # refetch the cited format notes

Sample URLs come from FlashPoint's catalogue (its `launchCommand`/`source` fields
often point straight at an `.eva` file) plus anything passed with `--url`.  Each
candidate is tried directly and, by default, through the Internet Archive's
copy, because the original Japanese personal sites from the early 2000s are
mostly gone.  Every download is parsed with `eva.reader` before it is kept, so
only files the framing model accepts land in the corpus.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import io
import os
import re
import sqlite3
import sys
import urllib.error
import urllib.request

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src"))
sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", errors="replace")

from eva import reader  # noqa: E402

DB = r"C:\Flashpoint\Data\flashpoint.sqlite"
UA = "eva-research/0.1 (format research; contact: local)"

#: The external descriptions ``docs/`` quotes, with the sha256 of the bytes that
#: were archived while this work was done.  ``--prior-art`` refetches and compares.
PRIOR_ART = (
    ("https://web.archive.org/web/20231002095701id_/https://difc.sourceforge.io"
     "/eva/struct.htm",
     "difc/struct.html",
     "e163280402060f3c689d9695b135b062ec2a344644f8a4194bf74612c6d21089"),
    ("https://web.archive.org/web/20231002095701id_/https://difc.sourceforge.io"
     "/eva/demo.htm",
     "difc/demo.html",
     "9b24b2d99372a417669c569bae58162793ab7e9d545be0e9247fabb9f6de2ff6"),
    ("https://qiita.com/DaiwaDanjiro/items/8fd10c2c0ac3e2f1049e",
     "qiita/9vae-9svg-format.html",
     "fc38381b03d2c423c6acbc28673518605b5bfd812a1b55107bb475a9a25d691a"),
    ("https://cdn.jsdelivr.net/gh/dnjiro/9VAeLib@master/ios/QvaeLib/QvaeView.m",
     "9VAeLib/QvaeView.m",
     "cfc1f699bef8eeb1082202e90a4b2c95da0f5bc9f28eb0de30716dc7614f8b3f"),
)


def catalogue_urls(limit: int) -> list[tuple[str, str]]:
    """(title, url) pairs from FlashPoint rows that name an .eva file."""
    db = sqlite3.connect(f"file:{DB}?mode=ro", uri=True)
    out: list[tuple[str, str]] = []
    for title, launch, source in db.execute(
        "select g.title, gd.launchCommand, g.source from game g "
        "left join game_data gd on gd.id = g.activeDataId "
        "where lower(g.platformId) = 'eva'"
    ):
        for url in (launch or "", source or ""):
            if url.lower().split("?")[0].endswith(".eva"):
                out.append((title or "", url))
    return out[:limit] if limit else out


def candidates(urls: list[str], limit: int) -> list[tuple[str, str]]:
    pairs = catalogue_urls(limit)
    pairs += [("", u) for u in urls]
    seen: set[str] = set()
    out: list[tuple[str, str]] = []
    for title, url in pairs:
        if url in seen:
            continue
        seen.add(url)
        out.append((title, url))
    return out


def variants(url: str, direct: bool) -> list[str]:
    out = []
    if direct:
        out.append(url)
    wayback = re.sub(r"^https?://", "", url)
    for stamp in ("id_", "2004id_", "2002id_", "0"):
        out.append(f"https://web.archive.org/web/{stamp}/http://{wayback}")
    return out


def name_for(url: str) -> str:
    base = re.sub(r"[^A-Za-z0-9._-]", "_", os.path.basename(url.split("?")[0]))
    return base or "sample.eva"


def fetch(url: str, timeout: float) -> bytes:
    request = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return response.read()


def try_one(title: str, url: str, out_dir: str, direct: bool,
            timeout: float) -> str:
    for probe in variants(url, direct):
        try:
            blob = fetch(probe, timeout)
        except Exception as exc:  # noqa: BLE001 - any network failure is expected
            reason = getattr(exc, "code", None) or type(exc).__name__
            print(f"    miss {reason} {probe[:96]}", flush=True)
            continue
        if not blob[:1] == b"#":
            print(f"    not EVA ({len(blob)} bytes) {probe[:96]}", flush=True)
            continue
        try:
            stream = reader.parse(blob)
        except reader.EVAError as exc:
            print(f"    rejected: {exc} {probe[:96]}", flush=True)
            return f"BAD {url}"
        target = os.path.join(out_dir, name_for(url))
        with open(target, "wb") as handle:
            handle.write(blob)
        print(f"    OK {os.path.basename(target)} {len(blob)} bytes "
              f"records={len(stream.records)} status={stream.status} "
              f"exact={stream.end == len(blob)}  <- {probe[:80]}", flush=True)
        return f"OK {title} {target}"
    return f"FAIL {url}"


def prior_art(timeout: float) -> int:
    """Re-fetch the three external descriptions and check them against the record.

    The archived bytes are deliberately not in git (see
    ``research/prior-art/README.md``); this is how a reader regenerates them and
    confirms the hashes the documents quote.
    """
    root = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                        "research", "prior-art")
    bad = 0
    for url, relative, digest in PRIOR_ART:
        target = os.path.join(root, relative)
        os.makedirs(os.path.dirname(target), exist_ok=True)
        try:
            blob = fetch(url, timeout)
        except (urllib.error.URLError, OSError) as exc:
            print(f"   FAIL {relative}: {exc}")
            bad += 1
            continue
        with open(target, "wb") as handle:
            handle.write(blob)
        got = hashlib.sha256(blob).hexdigest()
        same = got == digest
        print(f"   {'same ' if same else 'DIFFER'} {relative} {len(blob)} bytes")
        if not same:
            print(f"         recorded {digest}\n         received {got}")
            bad += 1
    return 0 if bad == 0 else 1


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=r"research/samples/incoming")
    ap.add_argument("--url", action="append", default=[], help="extra candidate URL")
    ap.add_argument("--limit", type=int, default=0, help="cap catalogue candidates")
    ap.add_argument("--workers", type=int, default=6)
    ap.add_argument("--timeout", type=float, default=25.0)
    ap.add_argument("--direct", action="store_true", help="try the origin first")
    ap.add_argument("--prior-art", action="store_true",
                    help="refetch the external format descriptions and check their hashes")
    args = ap.parse_args()

    if args.prior_art:
        return prior_art(args.timeout)

    os.makedirs(args.out, exist_ok=True)
    pairs = candidates(args.url, args.limit)
    print(f"{len(pairs)} candidate URLs")
    results = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool:
        futures = [pool.submit(try_one, title, url, args.out, args.direct, args.timeout)
                   for title, url in pairs]
        for future in concurrent.futures.as_completed(futures):
            results.append(future.result())
    ok = [r for r in results if r.startswith("OK")]
    print(f"--- kept {len(ok)} of {len(results)}")
    for line in sorted(results):
        if not line.startswith("OK"):
            print("   ", line)
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
