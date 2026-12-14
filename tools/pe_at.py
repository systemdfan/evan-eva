# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
#!/usr/bin/env python3
"""Read strings and bytes out of a PE image by virtual address.

    python tools/pe_at.py DLL ORIGIN [ORIGIN ...] [-n BYTES] [--u32] [--table NAME]

Decompiled handlers reference message tables as raw addresses such as
``DAT_1006011c``.  This maps a VA through the section headers so the text next to
a handler can be read without a live debugger.  An origin is a plain ``0x``
address, ``section+rva``, or a Ghidra name such as ``DAT_1006011c``.  ``--u32``
prints the little-endian dwords at the origin and resolves each one that looks
like a pointer, which is how a jump table of strings is read.
"""

from __future__ import annotations

import argparse
import struct
import sys

import pefile


class Image:
    """A PE file plus the section table needed to translate VA to file offset."""

    def __init__(self, path: str) -> None:
        self.path = path
        self.blob = open(path, "rb").read()
        self.pe = pefile.PE(path, fast_load=True)
        self.base = self.pe.OPTIONAL_HEADER.ImageBase
        self.sections = []
        for section in self.pe.sections:
            name = section.Name.rstrip(b"\0").decode("latin-1")
            self.sections.append((name, self.base + section.VirtualAddress,
                                  max(section.Misc_VirtualSize, section.SizeOfRawData),
                                  section.PointerToRawData))

    def offset(self, va: int) -> int | None:
        for _name, start, size, raw in self.sections:
            if start <= va < start + size:
                return raw + va - start
        return None

    def section(self, va: int) -> str:
        for name, start, size, _raw in self.sections:
            if start <= va < start + size:
                return f"{name}+{va - start:#x}"
        return "?"

    def bytes_at(self, va: int, length: int) -> bytes:
        offset = self.offset(va)
        if offset is None:
            raise SystemExit(f"{va:#x} is outside every section of {self.path}")
        return self.blob[offset:offset + length]

    def cstr(self, va: int, limit: int = 256) -> bytes:
        return self.bytes_at(va, limit).split(b"\0")[0]

    def word(self, va: int) -> int:
        return struct.unpack("<I", self.bytes_at(va, 4))[0]

    def resolve(self, text: str) -> int:
        if "+" in text:
            name, rest = text.split("+", 1)
            for sec, start, _size, _raw in self.sections:
                if sec == name:
                    return start + int(rest, 16)
            raise SystemExit(f"no section named {name}")
        if text.lower().startswith(("0x", "-0x")):
            return int(text, 0)
        if text.lower().startswith("dat_") or text.lower().startswith("str_"):
            return int(text.split("_", 1)[1], 16)
        if text.lower().startswith("dat_") or text.lower().startswith("str_"):
            return int(text.split("_", 1)[1], 16)
        raise SystemExit(f"cannot read {text!r} as an address")

    def show_text(self, va: int, length: int) -> None:
        printable = "".join(chr(c) if 0x20 <= c < 0x7F else "|" if c == 0 else "."
                            for c in self.bytes_at(va, length))
        for line in printable.split("|"):
            if line:
                print(f"   |{line}|")

    def show_table(self, va: int, count: int) -> None:
        for index in range(count):
            here = va + 4 * index
            word = self.word(here)
            note = f"{word:#10x} ({word})"
            if self.offset(word) is not None:
                note += f" -> {self.section(word)}"
                text = self.cstr(word)
                if len(text) > 2 and all(0x20 <= c < 0x7F for c in text):
                    note += f" {text.decode('latin-1')!r}"
            print(f"   +{index * 4:#04x} {note}")


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    ap.add_argument("origin", nargs="*", default=[])
    ap.add_argument("-n", "--length", type=int, default=96)
    ap.add_argument("--u32", action="store_true", help="print dwords")
    ap.add_argument("--count", type=int, default=24)
    args = ap.parse_args(argv)

    image = Image(args.image)
    print(f"== {args.image} image base {image.base:#x}")
    for text in args.origin:
        va = image.resolve(text)
        print(f"{va:#x} = {image.section(va)}")
        if args.u32:
            image.show_table(va, args.count)
        else:
            image.show_text(va, args.length)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
