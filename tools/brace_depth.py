# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Print the brace depth of every line of a Ghidra dump, to read the real blocks.

    python tools/brace_depth.py research/ghidra/decompiled/functions/0x100050a0.c 700 800

Ghidra indents by its own idea of the control flow, which is not the same thing as
the block structure: a ``return`` that looks like it belongs to an ``if`` may only
belong to the loop around it, and the difference decides whether a pass runs at all
levels or only below one. Depth counts here are exact - the left column is the depth
the line starts at, the right one the depth it leaves - as long as no string literal
in the range holds a brace.
"""

import sys


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__.strip().splitlines()[0], file=sys.stderr)
        return 2
    path = sys.argv[1]
    start = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    stop = int(sys.argv[3]) if len(sys.argv) > 3 else 1 << 30
    depth = 0
    with open(path, encoding="utf-8", errors="replace") as handle:
        for at, line in enumerate(handle, 1):
            code = line.split("//")[0]
            before = depth
            depth += code.count("{") - code.count("}")
            if start <= at <= stop:
                marker = "-" if before == depth else "+"
                print(f"{at:5} {before:3}|{depth:3} {marker} {code.rstrip()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
