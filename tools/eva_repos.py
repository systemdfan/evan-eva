# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Enumerate GitHub repositories that are likely to hold EVA samples.

    python tools/eva_repos.py [--user dnjiro]

GitHub's own search API is rate limited from a shared IP, but jsDelivr will list
the files of any public repository on demand:

    https://data.jsdelivr.com/v1/packages/gh/<user>/<repo>@<branch>?structure=flat

so the workflow is: read the user's repository page, then ask jsDelivr which of
those repositories actually carry .eva/.evd data.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import io
import json
import re
import sys
import urllib.request

sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", errors="replace")

UA = {"User-Agent": "Mozilla/5.0 (eva-format-research)"}
DATA = "https://data.jsdelivr.com/v1/packages/gh/{repo}@{branch}?structure=flat"
EXTENSIONS = (".eva", ".evd", ".evm", ".evh")


def get(url: str, timeout: float = 25.0) -> bytes:
    return urllib.request.urlopen(
        urllib.request.Request(url, headers=UA), timeout=timeout).read()


def repos(user: str) -> list[str]:
    try:
        html = get(f"https://github.com/{user}?tab=repositories&sort=pushed").decode(
            "utf-8", "replace")
    except Exception as exc:  # noqa: BLE001
        print(f"cannot list {user}: {type(exc).__name__} {exc}")
        return []
    found = sorted(set(re.findall(rf"/{re.escape(user)}/([A-Za-z0-9._-]+)\"", html)))
    return [r for r in found if r not in {"tab", "repositories"}]


def probe(item: tuple[str, str]) -> str | None:
    repo, branch = item
    try:
        listing = json.loads(get(DATA.format(repo=repo, branch=branch)))
    except Exception as exc:  # noqa: BLE001
        return None
    hits = [f["name"] for f in listing.get("files", [])
            if f["name"].lower().endswith(EXTENSIONS)]
    if not hits:
        return None
    lines = [f"{repo}@{branch}: {len(hits)} EVA data file(s)"]
    lines += [f"    {h} ({next(f['size'] for f in listing['files'] if f['name'] == h)} B)"
              for h in hits[:20]]
    return "\n".join(lines)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--user", action="append", default=["dnjiro"])
    ap.add_argument("--branches", default="master,main")
    args = ap.parse_args()

    work: list[tuple[str, str]] = []
    for user in args.user:
        names = repos(user)
        print(f"{user}: {len(names)} repositories {names}")
        for name in names:
            for branch in args.branches.split(","):
                work.append((f"{user}/{name}", branch))

    seen: set[str] = set()
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        for result in pool.map(probe, work):
            if result and result.split(":")[0] not in seen:
                seen.add(result.split(":")[0])
                print(result)
    print(f"--- {len(seen)} repositories carry EVA data")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
