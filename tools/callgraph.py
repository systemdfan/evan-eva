# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
#!/usr/bin/env python3
"""Query the call graph of the exported Ghidra pseudocode.

    python tools/callgraph.py [--callers FN] [--callees FN] [--window LO HI]
                             [--count N] [--index research/ghidra/decompiled]

Every decompiled file under ``research/ghidra/decompiled/functions`` names the
``FUN_`` symbols it calls, so the whole plug-in's call graph can be rebuilt
offline instead of clicking through a GUI.  Typical use while reverse engineering
EVA is to ask who reads a document field: grep the field's offset, then ask which
function the interesting hits belong to and where that function sits in the call
hierarchy.

``--callers``/``--callees`` take a name (``FUN_10008170``) or an address
(``0x10008170``).  ``--window`` lists functions whose body overlaps an address
range, which is how a label such as ``LAB_100228e0`` gets traced to the routine
that contains it.
"""

from __future__ import annotations

import argparse
import collections
import json
import os
import re

CALL = re.compile(r"\bFUN_[0-9a-f]{8}\b")


class Graph:
    """Call edges recovered from Ghidra pseudocode text."""

    def __init__(self, root: str) -> None:
        self.root = root
        self.functions: dict[str, dict] = {}
        self.calls: dict[str, collections.Counter] = {}
        self.called_by: dict[str, collections.Counter] = collections.defaultdict(
            collections.Counter)
        index = os.path.join(root, "decompile-index.json")
        raw = json.load(open(index, encoding="utf-8"))
        entries = raw["functions"] if isinstance(raw, dict) else raw
        for entry in entries:
            if entry.get("status") != "written":
                continue
            name = entry["name"]
            self.functions[name] = entry
            text = self.text(name)
            callees = collections.Counter(CALL.findall(text))
            callees.pop(name, None)
            self.calls[name] = callees
            for callee in callees:
                self.called_by[callee][name] += 1

    def path(self, name: str) -> str:
        return os.path.join(self.root, self.functions[name]["relative_path"])

    def text(self, name: str) -> str:
        return open(self.path(name), encoding="utf-8", errors="replace").read()

    def resolve(self, token: str) -> str | None:
        if token.startswith("FUN_"):
            return token if token in self.functions else None
        address = int(token, 16)
        for name, entry in self.functions.items():
            for body in entry.get("body", {}).get("ranges", []):
                if int(body["start"], 16) <= address <= int(body["end"], 16):
                    return name
        return None

    def window(self, low: int, high: int) -> list[tuple[str, int, int]]:
        out = []
        for name, entry in self.functions.items():
            for body in entry.get("body", {}).get("ranges", []):
                start, end = int(body["start"], 16), int(body["end"], 16)
                if start <= high and end >= low:
                    out.append((name, start, end))
        return sorted(out, key=lambda item: item[1])

    def size(self, name: str) -> int:
        entry = self.functions[name]
        return sum(int(b["end"], 16) - int(b["start"], 16)
                   for b in entry.get("body", {}).get("ranges", []))


def show(graph: Graph, name: str, direction: str, limit: int) -> None:
    entry = graph.functions[name]
    start = entry["body"]["ranges"][0]["start"]
    print(f"{name} @ {start}  {graph.size(name):#x} bytes")
    print(f"   {os.path.relpath(graph.path(name), graph.root)}")
    if direction in ("callers", "both"):
        print(f"  called by {len(graph.called_by[name])} function(s):")
        for other, n in graph.called_by[name].most_common(limit):
            print(f"    {other}  x{n}")
    if direction in ("callees", "both"):
        print(f"  calls {len(graph.calls[name])} function(s):")
        for other, n in graph.calls[name].most_common(limit):
            mark = "" if other in graph.functions else "  (library/unresolved)"
            print(f"    {other}  x{n}{mark}")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--index", default=os.path.join("research", "ghidra", "decompiled"))
    ap.add_argument("--callers")
    ap.add_argument("--callees")
    ap.add_argument("--both")
    ap.add_argument("--window", nargs=2, metavar=("LO", "HI"))
    ap.add_argument("--count", type=int, default=40)
    args = ap.parse_args()

    graph = Graph(args.index)
    print(f"# {len(graph.functions)} functions, "
          f"{sum(len(v) for v in graph.calls.values())} edges")
    if args.window:
        for name, start, end in graph.window(int(args.window[0], 16), int(args.window[1], 16)):
            print(f"  {start:#x}..{end:#x}  {name}  "
                  f"{len(graph.calls[name])} callees")
        return 0
    for direction, token in (("callers", args.callers), ("callees", args.callees),
                             ("both", args.both)):
        if not token:
            continue
        name = graph.resolve(token)
        if name is None:
            print(f"  {token}: not inside any recovered function body")
            continue
        show(graph, name, direction if direction != "both" else "both", args.count)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
