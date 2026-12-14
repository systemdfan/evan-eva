# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
#!/usr/bin/env python3
"""Dump the structure of an EVA file: tools/dump.py FILE... [switches]

    --bytes    show the raw payload hex of every record
    --decode   show what the records mean, grouped into pages
    --check    exit non-zero unless every file tokenizes cleanly to 0xff
"""

from __future__ import annotations

import glob
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "src"))

from eva.reader import EVAError, Record, Stream, parse  # noqa: E402


def describe(rec: Record) -> str:
    """Short human note for the records understood well enough to name inline."""
    try:
        if rec.tag == ord("V"):
            return f"format level=0x{rec.u16(0):04x}"
        if rec.tag == ord("I"):
            return f"page {rec.u16(0)}x{rec.u16(2)} px"
        if rec.tag == ord("P"):
            return f"end page, duration={rec.attr << 8 | rec.u8(0)}cs"
        if rec.tag == ord("S"):
            return f"sticker {rec.body!r}"
        if rec.tag == ord("O"):
            if rec.attr == 0:
                return "external file: none inline"
            return f"file type={rec.u8(0)} name={rec.cstr(1)!r}"
        if rec.tag == ord("L"):
            pts = [(rec.s16(2 + 4 * i), rec.s16(4 + 4 * i)) for i in range(rec.attr)]
            return f"vector link=0x{rec.u16(0):04x} count={rec.attr} pts={pts}"
        if rec.tag == ord("D"):
            return (f"command rect=({rec.s16(2)},{rec.s16(4)},{rec.s16(6)},"
                    f"{rec.s16(8)}) cmd=0x{rec.u8(10):02x}")
        if rec.tag == ord("b"):
            size = int.from_bytes(rec.body[4:8], "big")
            return f"embedded resource size={size}"
    except (IndexError, ValueError):
        return "malformed"
    return ""


def show(path: Path, data: bytes, want_bytes: bool, decode: bool) -> bool:
    print(f"== {path}  {len(data)} bytes")
    try:
        stream = parse(data)
    except EVAError as exc:
        print(f"   ERROR {exc}")
        return False
    print(f"   header  '#' len={stream.header.size} name={stream.header.name!r}")
    print(f"   records start at 0x{stream.header.first_record_offset:x}")
    if decode:
        show_decoded(stream)
    else:
        for rec in stream.records:
            line = (f"   {rec.offset:#08x}  {rec.tag:c}  attr=0x{rec.attr:02x} "
                    f"size={rec.size:3d}  {describe(rec)}")
            if want_bytes:
                line += "  " + rec.body.hex(" ")
            print(line)
    if stream.resyncs:
        print(f"   resync (0x00) at: {', '.join(hex(o) for o in stream.resyncs)}")
    consumed = stream.end
    print(f"   status={stream.status} version={stream.version} "
          f"records={len(stream.records)} consumed={consumed}/{len(data)} "
          f"trailing={len(data) - consumed}")
    return stream.status == "end" and consumed == len(data)


def show_decoded(stream: Stream) -> None:
    """Print the pages the driver would build, one record per line."""
    from eva.decoder import decode_pages

    for page in decode_pages(stream):
        label = page.comment_text
        print(f"   page {page.number}: duration={page.duration}cs "
              f"({page.seconds}s) objects={len(page.objects)}"
              + (f" sticker={label!r}" if label else ""))
        for item in page.records:
            for line in str(item).splitlines():
                print(f"   {line}")


def expand(args: list[str]) -> list[Path]:
    """Accept shells that hand over a wildcard literally (Windows cmd does).

    A pattern that matches nothing is reported, not silently dropped, so a typo in
    a documented command cannot look like a clean run.
    """
    out: list[Path] = []
    for arg in args:
        hits = sorted(glob.glob(arg.replace("\\", "/"))) if any(c in arg for c in "*?[") else []
        if not hits and Path(arg).exists():
            hits = [arg]
        if not hits:
            print(f"   no such file or pattern: {arg}")
            continue
        out.extend(Path(h) for h in hits)
    return out


def main(argv: list[str]) -> int:
    want_bytes = "--bytes" in argv
    check = "--check" in argv
    decode = "--decode" in argv
    files = expand([a for a in argv if not a.startswith("--")])
    if not files:
        print(__doc__)
        return 2
    if hasattr(sys.stdout, "reconfigure"):
        # Records carry Shift-JIS text; never let the console encoding abort a dump.
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ok = True
    for index, path in enumerate(files):
        data = path.read_bytes()
        if index:
            print()
        ok &= show(path, data, want_bytes, decode)
    if check:
        print(f"\n{'all clean' if ok else 'PROBLEMS'}: {len(files)} file(s)")
    return 0 if (ok or not check) else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
