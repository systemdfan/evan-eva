# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright 2026 evan authors
"""Semantic layer over the EVA tokenizer.

``reader.py`` knows the framing only.  This module knows what the tags *mean*, as
recovered from the plug-in's record dispatcher (``FUN_10006110`` in
``npeva32.dll`` Ver. 2.81) and its per-record builders, and cross-checked against
the two surviving external descriptions of the format:

``difc``  https://difc.sourceforge.io/eva/struct.htm  (archive copy in
          ``research/prior-art/difc/``) — a byte table written against
          evaViewer/acvi.dll 1.7.
``9VAe``  Danjiro Daiwa, "9VAe / 9svg data format" (``research/prior-art/qiita/``)
          — the tag list of 9VAe, the editor that writes the samples here.

Where the binary and the external notes disagree, the binary wins and the note
says so.  ``docs/format/records.md`` carries the evidence for every line below.

    >>> from eva.reader import parse
    >>> from eva.decoder import decode_pages
    >>> pages = decode_pages(parse(open("file.eva", "rb").read()))
    >>> pages[0].duration / 100.0
    1.0
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Callable

from .reader import Record, Stream, parse

#: Level at or above which an angle unit is 1/4000 of a degree (1 440 000 a turn);
#: below it the unit is 1/8192 of a degree (2 949 120 a turn).
ANGLE_LEVEL_SPLIT = 0x91
#: Below this level the 'D' command codes are remapped (``0x10008170.c:46-63``).
LEGACY_LEVEL = 1
#: Everything the plug-in accepts as a coordinate or duration, in its own units.
LIMIT = 32000

#: The list an object joins, named after the tags that fill it.
LISTS = {
    0xE8F: "commands",   # 'D'
    0xE93: "text",       # 'T' 'U' 'u'
    0xE9B: "vectors",    # 'L' 'R' 'F' 's' 'r'
    0xEA3: "graphs",     # 'Q'
    0xEA7: "casts",      # 'A'
    0xEAB: "members",    # '@'
}

#: ``'G'``'s attribute byte selects the list (``dispatcher:361-389``); ``difc``
#: gives the same numbers as object types.
GROUP_TYPES = {
    0x02: "vectors", 0x03: "text", 0x06: "commands", 0x07: "graphs",
    0x08: "commands", 0x0B: "commands", 0x0C: "commands", 0x0D: "commands",
    0x0E: "casts", 0x13: "commands",
}

#: ``'D'`` command codes.  ``difc`` numbers them in decimal; they are hex here.
#: "para" is the b16 at ``payload[11]``, the field the builder stores at S+0x21.
COMMANDS = {
    0x01: ("repeat", "cycle: replay the page para times"),
    0x02: ("repeat-pendulum", "replay the page forwards and back, para times"),
    0x03: ("jump", "go to the sticker named by the trailing text"),
    0x04: ("play-file", "start the para-th file loaded by 'O'/'b' (midi)"),
    0x05: ("stop-file", "stop that file"),
    0x06: ("play-sound", "start the para-th file as a sound"),
    0x07: ("stop-sound", "stop it"),
    0x0A: ("new-object-12", "an object of type 12 in the four coordinates"),
    0x0B: ("zoom", "zoom the display to the record's rectangle"),
    0x0C: ("page-option", "an option of the current page"),
    0x0D: ("timed-jump", "after a delay, jump to the named sticker"),
    0x0E: ("cancel-zoom", ""),
    0x0F: ("background-begin", "start a background layer"),
    0x10: ("frame-tick", "set the frame tick to para"),
    0x11: ("background-end", "end the background layer"),
    0x12: ("play-wav", "obsolete"),
    0x13: ("stop-wav", "obsolete"),
    0x14: ("button-jump", "jump when the rectangle is clicked"),
    0x15: ("stop-play", "obsolete"),
    0x16: ("image-stretch", "draw the para-th file stretched into the rectangle"),
    0x17: ("image-tile", "tile the para-th file into the rectangle"),
    0x18: ("wait-midi", "obsolete"),
    0x19: ("wait-wave", "obsolete"),
    0x1A: ("unknown-1a", ""),
    0x1B: ("repeat-n", "repeat the page n times, n parsed from the text"),
    0x1E: ("unknown-1e", ""),
    0x1F: ("pause", "pause the show"),
    0x21: ("datum-frame", "the reference frame an 'A' cast maps from"),
    0x22: ("set-kind", "set the object's type from payload[11]"),
    0x23: ("unknown-23", ""),
    0x24: ("skip", "the code is above the builder's switch"),
}
#: Codes ``0x10008170.c:46-63`` rewrites when the level is below ``LEGACY_LEVEL``.
LEGACY_COMMAND_MAP = {0x08: 0x24, 0x09: 0x06, 0x17: 0x04, 0x18: 0x06,
                      0x19: 0x06, 0x1A: 0x00, 0x1B: 0x00}
#: Codes that carry a b16 argument at ``payload[11]`` (``cmds:95-106``).
PARA_COMMANDS = {0x01, 0x02, 0x04, 0x06, 0x16, 0x17, 0x1F, 0x23}
#: Codes whose payload tail is text rather than bytes.
TEXT_COMMANDS = {0x0D, 0x1B}

#: GDI pen style for the pen colour's 4th byte (``difc``'s ``'X'`` note).
PEN_STYLES = ((25, "PS_SOLID"), (76, "PS_DASH"), (127, "PS_DASHDOTDOT"),
              (178, "PS_DASHDOT"), (229, "PS_DOT"), (255, "PS_NULL"))

#: ``'t'``'s attribute byte: line style bits, from ``difc``.
LINE_STYLE_BITS = ((0x01, "bezier-3x0"), (0x02, "closed"), (0x04, "arrow-start"),
                   (0x08, "arrow-end"), (0x10, "bezier-3x1"),
                   (0x20, "brush-normal"), (0x40, "brush-centred"),
                   (0x80, "gradient"))

#: ``'H'``'s first byte: ``difc`` names it ``abiu``.
HINTING_BITS = ((0x01, "align-left"), (0x02, "align-right"), (0x10, "bold"),
                (0x20, "italic"), (0x40, "underline"))

#: ``'H'``'s second byte: ``difc`` names it ``box``.  ``difc`` prints the shadow
#: value as 33, which is not a distinct bit; 0x20 is the only sensible reading.
BOX_BITS = ((0x01, "box-brush"), (0x08, "box-pen"), (0x10, "text-shadow"),
            (0x20, "box-shadow"))

#: ``'O'``'s file-type byte; ``difc`` lists 0/1/4, 9VAe puts a PNG in slot 0.
FILE_TYPES = {0: "midi/png", 1: "bmp", 2: "wav", 4: "eva"}

#: ``'f'``'s attribute byte, GDI font families (``difc``).
FONT_FAMILIES = {1: "FF_ROMAN", 2: "FF_SWISS", 3: "FF_MODERN",
                 4: "FF_SCRIPT", 5: "FF_DECORATIVE"}

#: ``'o'``'s attribute byte (``difc``, valid for version <= 3).
TEXT_BOXES = {1: "text-shadow", 2: "box-brush", 3: "box-shadow", 4: "underline"}

#: ``'B'``'s first b16: a GDI brush style, and the hatch index it uses (``difc``).
BRUSHES = {0: "BS_SOLID", 1: "BS_NULL", 2: "BS_HATCHED", 3: "BS_PATTERN",
           5: "BS_DIB"}
HATCHES = {0: "HS_HORIZONTAL", 1: "HS_VERTICAL", 2: "HS_FDIAGONAL",
           3: "HS_BDIAGONAL", 4: "HS_CROSS", 5: "HS_DIAGCROSS"}

#: Tags this build has no case for.  The first group is named by 9VAe, which
#: added them after this plug-in was frozen; ``difc`` notes that ``g``/``k``
#: "disappear in evaViewer & acvi.dll (version 1.7)".
IGNORED = {
    0x23: "# producer name (the header, read before the record loop)",
    0x4E: "N no operation", 0x59: "Y no operation", 0x6A: "j no operation",
    0x6E: "n no operation", 0x78: "x no operation",
    0x4D: "M unused", 0x57: "W unused", 0x67: "g group number (qva-grpNo)",
    0x68: "h unused", 0x6B: "k group number, 16-bit", 0x6C: "l unused",
    0x6D: "m main version", 0x70: "p unused", 0x7B: "{ unused",
    0x7C: "| unused", 0x7D: "} unused",
}


@dataclass(frozen=True)
class TagInfo:
    """What the plug-in does with a tag, and what the format calls it."""

    name: str
    role: str            # state | object | attribute | resource | ignored
    meaning: str


TAGS: dict[int, TagInfo] = {}


def _tag(letter: str, name: str, role: str, meaning: str) -> None:
    TAGS[ord(letter)] = TagInfo(name=name, role=role, meaning=meaning)


_tag("V", "format level", "state", "'V' b16 level at doc+0x16c; gates most field meanings")
_tag("v", "format level (old)", "state", "level < 2: the level itself; else a page byte")
_tag("I", "page size", "state", "'I' width,height in px, stored shifted <<4 (1/16 px)")
_tag("B", "brush", "state", "'B' brush and hatch, or two page defaults")
_tag("Z", "page colour", "state", "'Z' 1, r, g, b -> the page's colour slot")
_tag("P", "end page", "state", "'P' duration = attr*0x100 + payload[0] centiseconds")
_tag("S", "sticker", "state", "the page's label, referenced by 'A' and jump commands")
_tag("O", "external file", "state", "'O' type, name; registers a file in doc+0x1a4")
_tag("X", "colours", "attribute", "3 RGBA colourRefs: fill0, fill1, pen")
_tag("K", "gradient points", "attribute", "4 reference points for GradientFill")
_tag("$", "colour 2", "attribute", "'$' selector + colourRef: shadow or box pen")
_tag("J", "string", "attribute", "font name, sticker name or midi path per kind")
_tag("H", "text hinting", "attribute", "align, bold, italic, underline, box, height")
_tag("C", "point flags", "attribute", "one bit per point: round or mitred corner")
_tag("E", "point flags 2", "attribute", "one bit per point: a second per-point flag")
_tag("L", "vector object", "object", "'L' link, n points: a line or polygon")
_tag("R", "translated copy", "object", "'R' link, point: a copy of a shape, panned")
_tag("F", "copy", "object", "'F' link: a copy of a shape at the same place")
_tag("s", "copy", "object", "'s' the same shape, copied to here")
_tag("U", "copy text", "object", "'U' link: a copy of a text object")
_tag("u", "copy text", "object", "'u' the same text, copied to here")
_tag("r", "reuse style", "attribute", "'r' take another shape's line style, width, colours")
_tag("T", "text object", "object", "'T' link, box, text: a string in a rectangle")
_tag("Q", "motion graph", "object", "'Q' link, n points: a time remapping curve")
_tag("A", "animation cast", "object", "'A' a linked page drawn under a transform")
_tag("D", "command", "object", "'D' rectangle, command code and parameter")
_tag("G", "ghost", "object", "'G' type, link: a placeholder carried into a page")
_tag("@", "type-15 member", "object", "'@' link, value: a member of the type-15 queue")
_tag("!", "link", "attribute", "'!' b32 count: link this object to an older one")
_tag("i", "bevy", "attribute", "'i' which bevy (combination) the object belongs to")
_tag("y", "time number", "attribute", "the object's motion-graph number (9VAe timeNo)")
_tag("q", "bevy", "attribute", "the bevy a graph or shape belongs to")
_tag("w", "line width", "attribute", "'w' the shape's stroke width")
_tag("t", "line style", "attribute", "'t' closed, arrows, brush, bezier bits")
_tag("d", "gradient direction", "attribute", "'d' the gradient's direction")
_tag("a", "italic (obsolete)", "attribute", "used as text placement by 9VAe")
_tag("c", "text length", "attribute", "'c' how many bytes of the string to draw")
_tag("e", "text margin", "attribute", "extra margin around text, clamped to 0xfa")
_tag("f", "font family", "attribute", "a GDI font family index")
_tag("o", "text options", "attribute", "shadow, box brush, box shadow, underline")
_tag("z", "hide", "attribute", "show or hide the object")
_tag("b", "embedded resource", "resource", "an external file carried inline")


class ShortPayload(Exception):
    """Raised by a decoder when the plug-in would have read past the payload.

    Nothing raises it: :func:`_get` turns the condition into a note instead,
    because the plug-in reads on past the end of a record's own bytes.
    """


@dataclass
class Decoded:
    """What the plug-in takes out of one record."""

    record: Record
    name: str
    role: str = "state"
    fields: dict[str, Any] = field(default_factory=dict)
    notes: list[str] = field(default_factory=list)

    @property
    def offset(self) -> int:
        return self.record.offset

    @property
    def tag(self) -> int:
        return self.record.tag

    def line(self) -> str:
        parts = [self.name]
        for key, value in self.fields.items():
            parts.append(f"{key}={_text(value)}")
        return "  ".join(parts)

    def __str__(self) -> str:
        out = f"{self.offset:#08x} {self.line()}"
        for note in self.notes:
            out += f"\n{'':10}! {note}"
        return out


@dataclass
class Page:
    """The records between two ``'P'`` records, and what they close out."""

    number: int
    duration: int = 0            # centiseconds
    comment: bytes = b""
    objects: list[int] = field(default_factory=list)
    records: list[Decoded] = field(default_factory=list)

    @property
    def seconds(self) -> float:
        return self.duration / 100.0

    @property
    def comment_text(self) -> str:
        return shift_jis(self.comment)

    def tags(self) -> dict[int, int]:
        counts: dict[int, int] = {}
        for item in self.records:
            counts[item.tag] = counts.get(item.tag, 0) + 1
        return counts


def _text(value: Any) -> str:
    if isinstance(value, bytes):
        return "'" + shift_jis(value) + "'"
    if isinstance(value, float):
        return f"{value:.2f}"
    if isinstance(value, (list, tuple)):
        return ",".join(_text(item) for item in value)
    return str(value)


def shift_jis(data: bytes) -> str:
    """Decode text the way the plug-in shows it: Shift-JIS, forgivingly."""
    for encoding in ("cp932", "latin-1"):
        try:
            return data.split(b"\0")[0].decode(encoding).replace("\r", "")
        except UnicodeDecodeError:
            continue
    return repr(data)


def signed(value: int) -> int:
    return value - 0x10000 if value & 0x8000 else value


def pixels(value: int) -> float:
    """A stored coordinate is 1/16 px (``difc``: "1 pixel = 16 twips")."""
    return value / 16.0


def angle(raw: int, level: int) -> float:
    """Stored angle to degrees.

    ``FUN_100043f0`` multiplies the stored b32 by ``2.1305288720024957e-06`` below
    level ``0x91`` and by ``4.363323129861111e-06`` from it
    (``functions/0x100043f0.c:17-21``).  Both constants are radians: the first is
    ``(pi/180)/8192``, so the old unit is 1/8192 **of a degree** - 2 949 120 of them
    in a turn - and the second is ``2pi/1440000``, the ``difc`` note's "1 degree =
    4000 units".
    """
    return raw * 360.0 / 1440000 if level >= ANGLE_LEVEL_SPLIT else raw / 8192.0


def pen_style(value: int) -> str:
    for limit, name in PEN_STYLES:
        if value <= limit:
            return name
    return "PS_NULL"


class _Reader:
    """Bounds-checked payload reads; a miss becomes a note, as in the plug-in.

    ``notes`` is this reader's own list: :func:`_get` merges it into the
    record's notes afterwards.  Sharing the list would let one read clear the
    warnings another read had raised.
    """

    def __init__(self, record: Record) -> None:
        self.record = record
        self.body = record.body
        self.notes: list[str] = []

    def _need(self, offset: int, size: int) -> bool:
        if offset < 0 or offset + size > len(self.body):
            self.notes.append(f"short payload: needed {size} byte(s) at "
                              f"{offset}, record has {len(self.body)}")
            return False
        return True

    def u8(self, offset: int) -> int | None:
        return self.body[offset] if self._need(offset, 1) else None

    def u16(self, offset: int) -> int | None:
        if not self._need(offset, 2):
            return None
        return (self.body[offset] << 8) | self.body[offset + 1]

    def s16(self, offset: int) -> int | None:
        value = self.u16(offset)
        return None if value is None else signed(value)

    def u32(self, offset: int) -> int | None:
        if not self._need(offset, 4):
            return None
        return int.from_bytes(self.body[offset:offset + 4], "big")

    def block(self, offset: int, size: int) -> bytes | None:
        if size == 0:
            return b""
        if self._need(offset, size):
            return self.body[offset:offset + size]
        return None

    def cstr(self, offset: int) -> bytes | None:
        if not self._need(offset, 1):
            return None
        return self.body[offset:].split(b"\0")[0]

    def points(self, offset: int, count: int) -> list[tuple[int, int]]:
        out: list[tuple[int, int]] = []
        for index in range(count):
            x = self.s16(offset + index * 4)
            y = self.s16(offset + index * 4 + 2)
            if x is None or y is None:
                break
            out.append((x, y))
        return out


def _get(out: Decoded, reader: _Reader, name: str, offset: int,
        kind: str = "u16") -> Any:
    """Read one field; a short payload is reported, never raised, never stored."""
    before = len(reader.notes)
    value = getattr(reader, kind)(offset)
    for note in reader.notes[before:]:
        if note not in out.notes:
            out.notes.append(note)
    if value is None:
        return None
    out.fields[name] = value
    return value


# --- state records ---------------------------------------------------------

def _decode_level(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    value = _get(out, r, "level", 0)
    if value is not None:
        out.fields["hex"] = f"0x{value:04x}"
        if (value & 0xFF00) > 0x100:
            out.notes.append("the plug-in rejects this level (error -6)")


def _decode_level_old(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    out.fields["attr"] = rec.attr
    if level >= 2:
        out.notes.append("level >= 2: this is a page byte, not the level")


def _decode_page_size(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    width = _get(out, r, "width_px", 0)
    height = _get(out, r, "height_px", 2)
    if width is not None and height is not None:
        out.fields["units"] = f"{width << 4}x{height << 4} (1/16 px)"
        if width < 0x10 or height < 0x10:
            out.notes.append("values below 0x10 are forced to 0x10 and 0x100")
        elif level < 4 and (width > 0x10 or height > 0x10):
            out.notes.append("level < 4 rejects sizes above 0x10")


def _decode_brush(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``difc`` gives 'B' two forms: ``attr 4`` = two words, ``attr 5`` = brush.

    The plug-in stores the first b16 at ``doc+0x12e0`` and the third *byte* as
    the high byte of ``doc+0x12e2``, so a byte value of 1 becomes 256.
    """
    word = _get(out, r, "word0", 0)
    if rec.attr == 5:
        brush = _get(out, r, "brush", 0)
        hatch = _get(out, r, "hatch", 2)
        if brush in BRUSHES:
            out.fields["brush"] = BRUSHES[brush]
        if brush == 2 and hatch is not None:
            out.fields["hatch"] = HATCHES.get(hatch, f"HS_{hatch}")
        return
    flag = _get(out, r, "byte2", 2, "u8")
    if flag is not None:
        out.fields["stored"] = f"doc+0x12e0={word} doc+0x12e2={flag << 8}"
    out.notes.append("the attr-4 form; 'difc' leaves both fields unnamed, and "
                     "the brush form is attr 5")


def _decode_page_colour(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    selector = _get(out, r, "selector", 0, "u8")
    colour = r.block(1, 3)
    if colour is not None:
        out.fields["colour"] = "#" + colour.hex()
    if selector != 1:
        out.notes.append("only selector 1 is handled")
    if rec.attr < 4:
        out.notes.append("shorter than the 4 bytes the handler reads")


def _decode_end_page(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'P'``: close the page, its duration in centiseconds.

    ``0x10006110.c:741-756``: ``doc+0x12a4 = attr * 0x100 + payload[0]``, clamped
    to 32000, with zero stored as zero.  The record also clears the current
    object, so attribute records after a ``'P'`` apply to nothing, and it returns
    status 1 to the page driver.
    """
    low = r.u8(0)
    duration = rec.attr * 0x100 + (low or 0)
    if duration > 31999:
        duration = LIMIT
        out.notes.append("clamped to 32000 centiseconds")
    out.fields["duration_cs"] = duration
    out.fields["seconds"] = duration / 100.0
    if duration == 0:
        out.notes.append("a zero duration is stored as zero")


def _decode_sticker(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    out.fields["label"] = rec.body


def _decode_file(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    if not rec.body:
        out.fields["file"] = "(inline, see the 'b' resource)"
        out.notes.append("no type or name: the data arrives in a 'b' record")
        return
    kind = rec.body[0]
    out.fields["type"] = f"{kind} {FILE_TYPES.get(kind, 'unknown')}"
    name = r.cstr(1)
    if name is not None:
        out.fields["file"] = shift_jis(name)


# --- attribute records -----------------------------------------------------

def _decode_colours(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``difc``: attr + 11 payload bytes are three RGBA colourRefs."""
    tail = r.block(0, 11)
    if tail is None:
        return
    block = bytes([rec.attr]) + tail
    if len(block) != 12:
        out.notes.append("'X' needs 12 bytes after the tag")
        return
    names = ("fill0", "fill1", "pen")
    for index, label in enumerate(names):
        rgba = block[index * 4:index * 4 + 4]
        out.fields[label] = "#" + rgba[:3].hex()
        out.fields[label + "_a"] = rgba[3]
    out.fields["pen_style"] = pen_style(block[11])
    if level < 0x101:
        out.notes.append("level < 0x101: the plug-in copies byte 3 over byte 7")


def _decode_gradient_points(rec: Record, out: Decoded, r: _Reader,
                            level: int) -> None:
    """``'K'``: 2, 4 or 8 b16s.  ``difc``/9svg name them ``gp0``..``gp3``.

    The plug-in always reads four b16 pairs into the object's struct, so with a
    short payload the last one lands on bytes past this record
    (``0x10006110.c:600-606``); ``difc`` documents the intent as deriving
    ``gp2`` from ``gp0``/``gp1`` (``:607-615``) and copying ``gp3`` from ``gp2``.
    """
    points = r.points(0, min(rec.attr // 4, 4))
    for index, point in enumerate(points):
        out.fields[f"gp{index}"] = point
    if rec.attr < 0x0C:
        out.notes.append("gp2 is derived as (gp0 + gp1 + 1) / 2, gp3 = gp2")
        if len(rec.body) < 8:
            out.notes.append("the handler reads 8 payload bytes whatever attr says")
    elif rec.attr <= 0x0F:
        out.notes.append("gp3 is copied from gp2")


def _decode_colour2(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'$'``: colour info 2 (``difc``) - a selector plus an optional colour.

    Which field it writes depends on the current object's kind and on the
    selector (``0x10006110.c:189-251``): ``difc`` names selector 0 the shadow
    colour and 1 the box's pen colour.
    """
    selector = _get(out, r, "selector", 0, "u8")
    tail = rec.body[1:]
    if selector is not None and selector <= 2:
        colour = r.block(1, 4)
        if colour is not None:
            out.fields["colour"] = "#" + colour[:3].hex()
            out.fields["alpha"] = colour[3]
        if selector in (0, 1):
            out.fields["what"] = ("shadow colour" if selector == 0
                                  else "box pen colour")
    elif tail:
        out.fields["args"] = tail


def _decode_string(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'J'``: a string for the current object, in Shift-JIS.

    ``0x10006110.c:504-568``.  The plug-in stores ``payload[0]`` as a byte and
    then interns ``payload[1:]`` as the string.  On a text object (kind 3) that
    byte goes to ``struct+0xd`` with no constraint; on an ``'A'`` cast (kind
    ``0x0e``) it must be ``0..2`` and selects which of the cast's three strings to
    replace.  An attribute below 2 stores the byte and clears the string instead.
    """
    index = _get(out, r, "index", 0, "u8")
    out.fields["which"] = ("byte stored on the object" if rec.attr < 2 else
                           "string selector")
    if rec.attr >= 2:
        out.fields["text"] = shift_jis(rec.body[1:])
    elif rec.body:
        out.notes.append("attr < 2: the string is cleared, not set")
    elif index is None:
        out.notes.append("no payload to store")
    if index is not None and index > 2:
        out.fields["note"] = ("0..2 selects the cast's string; a text object "
                             "stores the byte as-is")


def _decode_hinting(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'H'``: font hinting.  Names and bit values follow ``difc``.

    The plug-in only applies it to a text object, and a long ``'H'`` writes the
    shape byte twice (``payload[1]`` and again from ``payload[11]``, which is
    past ``difc``'s 11-byte form).
    """
    abiu = _get(out, r, "abiu", 0, "u8")
    box = _get(out, r, "box", 1, "u8")
    if abiu:
        out.fields["align"] = ("|".join(label for bit, label in HINTING_BITS
                                        if abiu & bit) or "default")
    if box:
        out.fields["box"] = ("|".join(label for bit, label in BOX_BITS
                                      if box & bit) or "none")
    for name, offset, low, high in (
            ("height", 2, 2, 400), ("width", 4, 2, 4000),
            ("external_leading", 6, -100, 2000), ("kern", 8, -100, 2000)):
        if rec.attr <= offset:
            continue
        value = _get(out, r, name, offset, "s16")
        if value is not None and not low <= value <= high:
            out.notes.append(f"{name}={value} is clamped to {low}..{high}")
    if rec.attr > 10:
        _get(out, r, "strikeout", 10, "u8")
    if rec.attr > 12:
        _get(out, r, "shape_again", 11, "u8")
        _get(out, r, "byte12", 12, "u8")
        out.notes.append("past difc's 11-byte form: byte 11 rewrites the shape "
                         "byte and byte 12 goes to struct+0x16")


def _decode_point_flags(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    if rec.body:
        bits = []
        for byte_index, byte in enumerate(rec.body):
            for bit in range(8):
                if byte >> (7 - bit) & 1:
                    bits.append(byte_index * 8 + bit)
        out.fields["bytes"] = len(rec.body)
        out.fields["set"] = bits
    else:
        out.fields["apply_to"] = "all points (flags cleared)"


def _decode_link(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    steps = _get(out, r, "count", 0, "u32")
    if steps:
        out.fields["to"] = f"the {steps}th object after this one"
    else:
        out.notes.append("count 0 leaves the link unset")


def _decode_attr_byte(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    out.fields["attr"] = rec.attr


def _decode_font_family(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    out.fields["family"] = FONT_FAMILIES.get(rec.attr, rec.attr)


def _decode_text_box(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    out.fields["box"] = TEXT_BOXES.get(rec.attr, rec.attr)
    if level > 3:
        out.notes.append("'o' only changes the hinting for version <= 3")


def _decode_text_length(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    out.fields["bytes"] = rec.attr


def _decode_margin(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    out.fields["margin"] = 0 if rec.attr == 0 else min(rec.attr, 0xFA)


def _decode_line_style(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    parts = [label for bit, label in LINE_STYLE_BITS if rec.attr & bit]
    out.fields["style"] = "|".join(parts) or "plain"
    if level < 0x90:
        stored = rec.attr & 0x0E
        if not rec.attr & 0x10 or rec.attr & 0x01:
            stored |= 0xE0
        out.notes.append(f"level < 0x90: stored as {stored:#04x} "
                         "(``0x10006110.c:1008-1025``)")


def _decode_line_width(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    out.fields["width"] = rec.attr
    out.fields["px"] = pixels(rec.attr)


def _decode_gradient_direction(rec: Record, out: Decoded, r: _Reader,
                               level: int) -> None:
    """``'d'`` = direction.  ``difc``: "when direct=6~10, set bit 3,4,5,6,6".

    That is exactly what the plug-in does: for a shape it replaces the top three
    bits of the line-style byte, for text the low three bits of the shape byte.
    """
    out.fields["direct"] = rec.attr
    if rec.attr > 10:
        out.notes.append("attr > 10: the plug-in stores 0 and leaves the "
                         "line-style byte alone")
        return
    shape_line = {6: 0x60, 7: 0x80, 8: 0xA0, 9: 0xC0, 10: 0xC0}.get(rec.attr)
    if shape_line is not None:
        out.fields["also"] = (f"a kind-2 object gets bits of {shape_line:#04x} in "
                              "its line-style byte; a kind-3 object gets the low "
                              "three bits of its shape byte")


def _decode_reuse(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'r'`` reUse (``difc``): copy another shape's line style, width, colours."""
    out.fields["source"] = rec.attr


# --- object records --------------------------------------------------------

def _decode_copy(rec: Record, out: Decoded, r: _Reader, level: int,
                source_from: str) -> None:
    """``'F' 's' 'U' 'u'``: copy an existing object.

    The copy is whole - points, per-point flags and the style block
    (``0x10004020.c:49-71``, ``0x10003e60.c:49-71``) - but not the source's
    bounding rectangle.  The four spellings differ only in where the *source
    index* is read: ``'F'``/``'U'`` take a b16 at ``payload[0]``
    (``0x10006110.c:349-351``), ``'s'``/``'u'`` take the attribute byte
    (``0x10006110.c:993``, ``:1042``).

    That index walks the type list from its head (``0x10004020.c:26-39``).  Every
    new object is pushed at the head (``0x10006110.c:997-998``), so counting from
    the head is exactly ``difc``'s "the Mth from the end": 1 is the newest.  The
    attribute is *also* the 1-based position the new object splices in at
    (``0x10003b50.c:24-37``), so ``'F'`` and ``'U'`` need an attribute of 2 to
    carry their two payload bytes at all.
    """
    out.fields["position"] = rec.attr
    if source_from == "attr":
        out.fields["source"] = f"#{rec.attr} from the newest"
        if rec.body:
            _get(out, r, "extra", 0)
    else:
        value = _get(out, r, "source", 0)
        if value is not None:
            out.fields["source"] = f"#{value} from the newest"
        if rec.attr != 2:
            out.notes.append(f"LENGTH = attr = {rec.attr}, but the handler reads "
                             "a 2-byte source index at payload[0]")


def _decode_translated(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'R'``: a copy of a shape, panned so its first point lands on x,y.

    The two indices swap with the format level (``0x10006110.c:773-790``).  From
    level 2 the attribute is the position the new object splices in at
    (``FUN_10003b50``) and ``p[0]`` is the source object, which ``FUN_100040d0``
    resolves by walking that many nodes from the head of ``doc+0xe9b`` and
    requiring kind 2 (``0x100040d0.c:24-45``); below level 2 the two sources swap.

    A zero position means "join the head", which is what 1101 of the corpus' 1148
    ``'R'`` records do - and the reason the source cannot be the attribute: with
    ``param_3 == 0`` the walk yields no object and the builder returns -1, so under
    the other reading most of the corpus would draw nothing.
    """
    slot = _get(out, r, "slot", 0, "u8")
    if level < 2:
        position, source = slot, rec.attr
    else:
        position, source = rec.attr, slot
    out.fields["position"] = position
    if source is not None:
        out.fields["source"] = f"#{source} from the newest"
    x = _get(out, r, "x", 1, "s16")
    y = _get(out, r, "y", 3, "s16")
    if x is not None and y is not None:
        out.fields["px"] = f"{pixels(x):g},{pixels(y):g}"


def _decode_vector(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'L'``: ``difc`` = "set the Mth-from-end ngon to be this polyline"."""
    _get(out, r, "link", 0)
    points = r.points(2, rec.attr)
    out.fields["count"] = rec.attr
    if points:
        out.fields["first"] = points[0]
        out.fields["last"] = points[-1]
        out.fields["px"] = f"{pixels(points[0][0]):g},{pixels(points[0][1]):g}"
    if len(points) < rec.attr:
        out.notes.append(f"only {len(points)} of {rec.attr} points present")


def _decode_text(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    _get(out, r, "link", 0)
    for name, offset in (("left", 2), ("top", 4), ("right", 6), ("bottom", 8)):
        _get(out, r, name, offset, "s16")
    if len(rec.body) > 10:
        out.fields["text"] = shift_jis(rec.body[10:])


def _decode_graph(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'Q'`` = 2 + 4n bytes: a link and n points, a motion graph."""
    _get(out, r, "link", 0)
    points = r.points(2, (rec.attr - 2) // 4)
    out.fields["count"] = len(points)
    if points:
        out.fields["first"] = points[0]
        out.fields["last"] = points[-1]


def _decode_cast(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'A'``: the animation cast.  Field names follow ``difc``."""
    _get(out, r, "link", 0)
    _get(out, r, "count", 2, "u8")
    _get(out, r, "base", 3)
    _get(out, r, "motion_attr", 5, "u8")
    _get(out, r, "max_layer", 6, "u8")
    _get(out, r, "u0", 7, "s16")
    _get(out, r, "v0", 9, "s16")
    x1 = _get(out, r, "x1", 0x0B, "s16")
    y1 = _get(out, r, "y1", 0x0D, "s16")
    _get(out, r, "r", 0x0F, "s16")
    _get(out, r, "wd", 0x11, "s16")
    _get(out, r, "hd", 0x13, "s16")
    if x1 is not None and y1 is not None:
        out.fields["px"] = f"{pixels(x1):g},{pixels(y1):g}"
    for index, offset in enumerate((0x15, 0x19, 0x1D)):
        raw = r.u32(offset)
        if raw is None:
            continue
        out.fields[("phi", "theta", "psi")[index]] = (
            f"{angle(raw, level):.2f} deg ({raw})")
    if rec.attr < 33:
        out.notes.append(f"'A' needs 33 payload bytes, this one has {rec.attr}")


def _decode_ghost(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    out.fields["type"] = rec.attr
    out.fields["list"] = GROUP_TYPES.get(rec.attr, "none - the record is dropped")
    _get(out, r, "link", 0)


def _decode_member(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'@'``: a member of the type-15 queue (``difc``)."""
    _get(out, r, "link", 0)
    _get(out, r, "value", 2)


def _decode_command(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    _get(out, r, "link", 0)
    for name, offset in (("left", 2), ("top", 4), ("right", 6), ("bottom", 8)):
        _get(out, r, name, offset, "s16")
    code = r.u8(10)
    if code is None:
        out.notes.append("'D' record too short to carry a command byte")
        return
    effective = LEGACY_COMMAND_MAP.get(code, code) if level < LEGACY_LEVEL else code
    info = COMMANDS.get(effective)
    out.fields["cmd"] = f"0x{effective:02x} {info[0] if info else 'unknown'}"
    if info and info[1]:
        out.notes.append(info[1])
    tail = rec.body[11:]
    if effective in TEXT_COMMANDS and tail:
        value, rest = _parse_leading_number(tail)
        out.fields["value"] = value
        if rest:
            out.fields["target"] = rest
    elif effective in PARA_COMMANDS:
        _get(out, r, "para", 11)
    elif tail:
        out.fields["args"] = tail
    if effective == 0x24:
        out.notes.append("outside the builder's switch: no object is built, "
                        "the record is only skipped")


def _parse_leading_number(data: bytes) -> tuple[str, str]:
    """``'D'`` 13/27: a number with an optional fraction, then text.

    ``0x10008170.c:130-184`` reads whole digits, then up to two fraction digits,
    multiplies by 100 (centiseconds) and clamps to ``+-32000``.
    """
    text = shift_jis(data).lstrip(" ")
    index = 0
    while index < len(text) and (text[index].isdigit() or text[index] in ".-+"):
        index += 1
    if index == 0:
        return "", text
    try:
        seconds = float(text[:index])
    except ValueError:
        return text[:index], text[index:].lstrip(" ")
    centis = max(-LIMIT, min(LIMIT, round(seconds * 100)))
    return f"{text[:index]} = {centis} cs", text[index:].lstrip(" ")


#: Magic numbers of the formats a blob may hold.  ``'O'`` names an external file
#: and ``'b'`` carries the same bytes inline, so a blob can be any file format.
FILE_MAGICS = {
    b"\x89PNG\r\n\x1a\n": "png",
    b"\xff\xd8\xff": "jpeg",
    b"GIF8": "gif",
    b"BM": "bmp",
    b"#\x0aEVA": "eva",
}


def _decode_resource(rec: Record, out: Decoded, r: _Reader, level: int) -> None:
    """``'b'``: a file carried inline (``difc``: an ``'O'`` file "can be embed as
    bin resource")."""
    body = rec.body
    size = int.from_bytes(body[4:8], "big")
    blob = body[8:8 + size]
    out.fields["attr"] = f"{rec.attr} {FILE_TYPES.get(rec.attr, 'unknown')}"
    out.fields["size"] = size
    for magic, kind in FILE_MAGICS.items():
        if blob.startswith(magic):
            out.fields["format"] = f"an ordinary {kind} file"
            if kind == "png" and len(blob) >= 24:
                out.fields["width"] = int.from_bytes(blob[16:20], "big")
                out.fields["height"] = int.from_bytes(blob[20:24], "big")
            return
    if len(blob) < 12:
        out.notes.append("blob shorter than a bitmap header")
        return
    width = (blob[8] << 8) | blob[9]
    height = (blob[10] << 8) | blob[11]
    out.fields["width"] = width
    out.fields["height"] = height
    if len(blob) == 31 + width * height * 4:
        out.fields["format"] = ("the plug-in's own bitmap: 31-byte header plus "
                                "4 bytes per pixel")
        out.notes.append("channel order unresolved; see docs/STATUS.md")
    else:
        out.notes.append(f"no flat {width}x{height} 4-byte bitmap fits "
                         f"{len(blob)} bytes; a 'b' payload is opaque to this "
                         "build (docs/STATUS.md)")


_DECODERS: dict[int, Callable[..., None]] = {
    ord("V"): _decode_level, ord("v"): _decode_level_old,
    ord("I"): _decode_page_size, ord("B"): _decode_brush, ord("Z"): _decode_page_colour,
    ord("P"): _decode_end_page, ord("S"): _decode_sticker, ord("O"): _decode_file,
    ord("X"): _decode_colours, ord("K"): _decode_gradient_points,
    ord("$"): _decode_colour2, ord("J"): _decode_string, ord("H"): _decode_hinting,
    ord("C"): _decode_point_flags, ord("E"): _decode_point_flags,
    ord("!"): _decode_link, ord("i"): _decode_attr_byte, ord("y"): _decode_attr_byte,
    ord("q"): _decode_attr_byte, ord("w"): _decode_line_width,
    ord("t"): _decode_line_style, ord("d"): _decode_gradient_direction,
    ord("f"): _decode_font_family, ord("o"): _decode_text_box,
    ord("c"): _decode_text_length, ord("e"): _decode_margin,
    ord("a"): _decode_attr_byte, ord("r"): _decode_reuse, ord("z"): _decode_attr_byte,
    ord("L"): _decode_vector, ord("R"): _decode_translated,
    ord("T"): _decode_text, ord("Q"): _decode_graph, ord("A"): _decode_cast,
    ord("D"): _decode_command, ord("G"): _decode_ghost, ord("@"): _decode_member,
    ord("b"): _decode_resource,
    ord("F"): lambda rec, out, r, level: _decode_copy(rec, out, r, level, "payload"),
    ord("U"): lambda rec, out, r, level: _decode_copy(rec, out, r, level, "payload"),
    ord("s"): lambda rec, out, r, level: _decode_copy(rec, out, r, level, "attr"),
    ord("u"): lambda rec, out, r, level: _decode_copy(rec, out, r, level, "attr"),
}


def name_for(tag: int) -> TagInfo:
    """The tag's name and role, or a labelled placeholder for an unknown one."""
    known = TAGS.get(tag)
    if known is not None:
        return known
    if tag in IGNORED:
        label = IGNORED[tag]
        return TagInfo(label, "ignored",
                       f"{label}: skipped with LENGTH = attr, no handler")
    if 0x30 <= tag <= 0x39:
        return TagInfo(f"{tag:c} clear current object", "state",
                       "attribute records after it apply to nothing")
    if tag == 0xFF:
        return TagInfo("end of stream", "state", "terminates the record loop")
    return TagInfo(f"{tag:#04x} not handled", "ignored",
                   "no case in the dispatcher; skipped on LENGTH = attr")


def decode_record(record: Record, level: int = 0) -> Decoded:
    """Decode one record against a format level (the ``'V'`` record's value)."""
    info = name_for(record.tag)
    out = Decoded(record=record, name=info.name, role=info.role)
    decoder = _DECODERS.get(record.tag)
    if decoder is None:
        if record.body:
            out.fields["payload"] = record.body
        return out
    reader = _Reader(record)
    decoder(record, out, reader, level)
    # Decoders may call the reader directly as well as through _get; collect
    # whatever the reader noticed so no overrun is lost.
    for note in reader.notes:
        if note not in out.notes:
            out.notes.append(note)
    return out


def decode_pages(stream: Stream) -> list[Page]:
    """Split the records on ``'P'``, the way the driver closes a page."""
    level = stream.version
    pages: list[Page] = []
    current = Page(number=0)
    for record in stream.records:
        decoded = decode_record(record, level)
        current.records.append(decoded)
        if record.tag == ord("S"):
            current.comment = record.body
        if record.tag == ord("P"):
            current.duration = decoded.fields.get("duration_cs", 0)
            pages.append(current)
            current = Page(number=len(pages))
        elif name_for(record.tag).role == "object":
            current.objects.append(record.tag)
    if current.records:
        pages.append(current)
    return pages


def pages(data: bytes) -> list[Page]:
    """Convenience: tokenize and split in one call."""
    return decode_pages(parse(data))
