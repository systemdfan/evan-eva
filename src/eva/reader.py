# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Tokenizer for Sharp EVA streams.

The record framing implemented here is a direct transcription of the plug-in's
record reader, Ghidra function ``FUN_10006110`` in ``npeva32.dll`` Ver. 2.81
(``research/ghidra/decompiled/functions/0x10006110.c``).

How the plug-in reads a stream (all line numbers are that file):

* It never peeks with ``Seek``.  Each iteration of the driver
  (``FUN_10004d50``) calls ``FUN_10006110`` once, and one call consumes exactly
  one record.  The state is a two-byte window (a pointer stored at ``doc+0x12a0``)
  that always sits on the *next* record's tag byte and its attribute byte:
  ``tag = window[0]``, ``attr = window[1]`` (lines 70-73).
* The reader then calls ``FUN_10019340(buffer, length + 2)`` -- zero the target,
  ``ReadFile``, fail unless all of it arrived -- reading ``length + 2`` bytes into
  ``doc+0x81a`` (line 110).  Those bytes are the payload, and the final two are
  the *next* record's tag and attr, which is how the window is refilled.  So the
  window is the tail of the payload buffer, and every record's attribute byte is
  read twice: once as the tail of the previous record and once as the head of
  this one.  A stream is self-delimiting, and a well-formed file ends exactly
  after the terminator's two bytes -- there are no trailing bytes.
* The header is read by ``FUN_10004a90`` before the first record: ``'#'``, a
  length byte, and ``length + 2`` bytes of which the first ``length`` must be
  ``"EVA"``.  The two extra bytes are the first window, which is why the first
  record is the ``'V'`` version record and its ``attr`` (major version) still
  lives inside the header read.

Wire layout, as recovered:

    file     := header record* end
    header   := '#' n:u8 name:n          ; name starts with "EVA"
    record   := tag:u8 attr:u8 payload:length(tag, attr)
    end      := 0xff:u8 0xff:u8          ; only the tag is looked at

    length(tag, attr):
        tag >= 0x61   -> 0        (the value is the attr byte itself)
        'b'           -> attr is followed by an inline resource block, see below
        'F','G','U'   -> 2
        'P'           -> 1
        'R'           -> 5
        'X'           -> 11
        'L'           -> attr * 4 + 2    (attr = point count, then a 2-byte id)
        otherwise     -> attr            (so the common form is tag,len,payload)

An embedded resource block, the only payload whose length is not taken from the
attribute byte, is ``0xff 0xff 'N' 0x00 size:u32be name_and_data:size``; the
plug-in copies it in chunks of ``0x7ff0`` bytes (lines 118-153).

A tag byte of 0x00 is not a record: the window slides forward one byte and one
byte is refilled, so the stream resynchronises one byte later (lines 77-88).
Treat that as the plug-in's recovery path for a damaged stream.  A tag of 0xff
ends the stream (line 1063); it returns status 2 to the driver, while a
``'P'`` page record returns 1 to close the current page.
"""

from __future__ import annotations

from dataclasses import dataclass, field

TAG_END = 0xFF
TAG_RESYNC = 0x00
TAG_BINARY = 0x62  # 'b'
MAGIC_TAG = 0x23  # '#'
EMBEDDED_MAGIC = b"\xff\xffN\x00"
#: Chunk size the plug-in uses while copying an embedded resource.
EMBEDDED_CHUNK = 0x7FF0

#: Payload lengths that do not come from the attr byte.
FIXED_PAYLOAD = {
    ord("F"): 2,
    ord("G"): 2,
    ord("U"): 2,
    ord("P"): 1,
    ord("R"): 5,
    ord("X"): 11,
}

LOWERCASE = 0x61


class EVAError(Exception):
    """Raised when a stream cannot be tokenized as EVA."""


class TruncatedError(EVAError):
    """The stream ended in the middle of a record."""


@dataclass(frozen=True)
class Header:
    """The ``#``-prefixed product name; ``'V'`` already belongs to the records."""

    name: str
    size: int

    @property
    def first_record_offset(self) -> int:
        return 2 + self.size


@dataclass
class Record:
    """One tagged record, with the raw bytes that were consumed."""

    offset: int
    tag: int
    attr: int
    payload: bytes = field(repr=False, default=b"")
    #: Bytes following ``attr`` that the record occupies (payload plus extras).
    extra: bytes = field(repr=False, default=b"")

    @property
    def end(self) -> int:
        return self.offset + 2 + len(self.payload) + len(self.extra)

    @property
    def size(self) -> int:
        return self.end - self.offset

    @property
    def body(self) -> bytes:
        """All bytes after ``attr``, including what ``'b'`` carries inline."""
        return self.payload + self.extra

    def __str__(self) -> str:
        return f"{self.tag:c} attr=0x{self.attr:02x} size={self.size}"

    # --- little helpers used by the decoders -------------------------------
    def u8(self, index: int = 0) -> int:
        return self.body[index]

    def u16(self, index: int = 0) -> int:
        """Big-endian 16-bit value, the plug-in's ``FUN_100043a0``."""
        return (self.body[index] << 8) | self.body[index + 1]

    def s16(self, index: int = 0) -> int:
        value = self.u16(index)
        return value - 0x10000 if value & 0x8000 else value

    def cstr(self, index: int = 0) -> str:
        end = self.body.find(b"\0", index)
        if end < 0:
            end = len(self.body)
        return self.body[index:end].decode("latin-1")


@dataclass
class Stream:
    """A tokenized EVA stream."""

    header: Header
    records: list[Record]
    #: ``"end"`` when a 0xff tag closed the stream cleanly.
    status: str = "unterminated"
    #: Offset just past the terminator, i.e. what the plug-in consumed.
    end: int = 0
    #: Offsets of the bytes skipped by 0x00 resynchronisation.
    resyncs: list[int] = field(repr=False, default_factory=list)

    def find(self, tag: int) -> list[Record]:
        return [r for r in self.records if r.tag == tag]

    @property
    def version(self) -> int:
        """The ``'V'`` record's format level; the plug-in gates features on it."""
        for rec in self.records:
            if rec.tag == ord("V"):
                return rec.u16(0)
        return 0


def parse_header(data: bytes) -> Header:
    """Read the ``#`` header.  Records start at ``name`` length + 2."""
    if len(data) < 2:
        raise TruncatedError("file is shorter than the EVA header")
    if data[0] != MAGIC_TAG:
        raise EVAError(f"bad magic 0x{data[0]:02x}, expected 0x23 ('#')")
    size = data[1]
    if len(data) < Header(name="", size=size).first_record_offset:
        raise TruncatedError("header truncated")
    name = data[2:2 + size].decode("latin-1")
    if not name.startswith("EVA"):
        raise EVAError(f"not EVA: header name is {name!r}")
    return Header(name=name, size=size)


def _payload_length(tag: int, attr: int) -> int:
    if tag >= LOWERCASE:
        return 0
    if tag == ord("L"):
        return attr * 4 + 2
    return FIXED_PAYLOAD.get(tag, attr)


def iter_records(data: bytes, offset: int) -> tuple[list[Record], str, int, list[int]]:
    """Walk records exactly like the plug-in's reader does."""
    records: list[Record] = []
    resyncs: list[int] = []
    status = "unterminated"
    end = offset
    while True:
        if offset + 1 >= len(data):
            raise TruncatedError(f"truncated while reading a tag at 0x{offset:x}")
        start = offset
        tag = data[offset]
        if tag == TAG_END:
            # The plug-in reads the tag and its attribute byte before the switch,
            # so a clean file ends exactly here.
            status = "end"
            end = offset + 2
            break
        if tag == TAG_RESYNC:
            # The window slides one byte forward and is refilled.
            resyncs.append(offset)
            offset += 1
            continue
        attr = data[offset + 1]
        length = _payload_length(tag, attr)
        if tag >= LOWERCASE:
            # The handler consumes only attr, except for embedded resources.
            consumed = 2
            if tag == TAG_BINARY:
                block = data[offset + 2:offset + 10]
                if len(block) != 8:
                    raise TruncatedError(f"truncated embedded resource at 0x{offset:x}")
                if block[:4] != EMBEDDED_MAGIC:
                    raise EVAError(
                        f"embedded resource magic mismatch at 0x{offset:x}: {block[:4]!r}"
                    )
                size = int.from_bytes(block[4:8], "big")
                blob = data[offset + 10:offset + 10 + size]
                if len(blob) != size:
                    raise TruncatedError(f"truncated embedded blob at 0x{offset:x}")
                consumed = 10 + size
            payload = b""
            extra = data[offset + 2:offset + consumed]
        else:
            payload = data[offset + 2:offset + 2 + length]
            if len(payload) != length:
                raise TruncatedError(f"truncated payload for {tag:c} at 0x{offset:x}")
            extra = b""
            consumed = 2 + length
        records.append(Record(offset=start, tag=tag, attr=attr,
                              payload=payload, extra=extra))
        offset += consumed
    return records, status, end, resyncs


def parse(data: bytes) -> Stream:
    """Tokenize a whole EVA file."""
    header = parse_header(data)
    records, status, end, resyncs = iter_records(data, header.first_record_offset)
    return Stream(header=header, records=records, status=status, end=end,
                  resyncs=resyncs)
