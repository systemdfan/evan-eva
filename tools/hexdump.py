# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
#!/usr/bin/env python3
"""Hex dump helper for EVA research: tools/hexdump.py FILE [LENGTH]."""
import sys


def dump(path: str, length: int = 0) -> None:
    data = open(path, "rb").read()
    print(f"== {path} size={len(data)} (0x{len(data):x})")
    view = data[:length] if length else data
    for off in range(0, len(view), 16):
        chunk = view[off:off + 16]
        hexpart = " ".join(f"{b:02x}" for b in chunk)
        text = "".join(chr(b) if 0x20 <= b < 0x7F else "." for b in chunk)
        print(f"{off:08x}  {hexpart:<47}  |{text}|")


if __name__ == "__main__":
    dump(sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 0)
