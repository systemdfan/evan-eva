// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The fields inside a record.
//!
//! [`crate::framing`] knows how long a record is; this module knows what the bytes
//! after the attribute byte *are*. Both are transcriptions of the dispatcher,
//! `FUN_10006110` in `npeva32.dll` Ver. 2.81, and `dispatcher:NNN` below means
//! `functions/0x10006110.c:NNN` - the case label's first line, which
//! `docs/format/records.md` carries with the field-by-field evidence.
//!
//! ```text
//! record := tag:u8 attr:u8 body:LENGTH(tag, attr)
//! ```
//!
//! # The byte-exactness rule
//!
//! A variant reads a *prefix* of the payload and keeps everything it did not read
//! as `rest` or `tail`. [`Body::encode`] writes the fields back in file order
//! followed by that remainder, so `tag, attr, body.encode()` reproduces the record
//! it came from - for every record, known or not. That is a checkable claim, not a
//! promise: `tests/typed.rs` re-encodes all 8 539 records of the corpus and
//! compares bytes, and a decoder that reads a field at the wrong offset or
//! swallows one cannot reproduce the record it read.
//!
//! # Decoding does not fail, and does not panic
//!
//! A record too short for the fields its tag declares comes back as [`Body::Raw`]
//! with its payload intact. The plug-in does not reject a short record: it reads
//! its fixed field widths straight past the end of the record's own bytes, into the
//! next one, so `attr` and the payload length disagreeing is information about the
//! file rather than a reason to lose it. Every field read is checked, so no record
//! - malformed or mutated - reaches a panic path.
//!
//! # What is deliberately absent
//!
//! *No floats.* Coordinates stay `i16` twips (1/16 px) and angles stay stored
//! `i32`, divided by [`Level::angle_units_per_turn`] in whichever backend can
//! afford a float; a core that rounds early cannot be checked against the plug-in's
//! own integer arithmetic.
//!
//! *No decoded text.* Shift-JIS stays `&[u8]` for the same reason: decoding here
//! would have to pick one code page, and the plug-in picked none - it hands the
//! bytes to GDI.
//!
//! *No tag-name tables.* `difc`'s names for the `'D'` codes and the brush and pen
//! styles are documentation, and putting them in the parser would make a display
//! concern load-bearing for reading. They belong to `evan info`.
//!
//! *No level-dependent guessing.* Where the format level changes what a field
//! *means* rather than how it is stored, the bytes are decoded as stored and the
//! meaning is a method that takes a [`Level`] - see [`Translated::source`] and
//! [`Command::code_for`].

use alloc::vec::Vec;

use crate::framing::{Payload, Record, EMBEDDED_MAGIC, LOWERCASE, TAG_BINARY};
use crate::level::Level;

/// A point, in sixteenths of a pixel, as stored.
///
/// The plug-in clamps these to +/-32000 on most paths, which is a builder
/// behaviour, so a value outside that range is reported by the caller rather than
/// corrected here. `'R`'s translation is one path that provably does not clamp
/// (`functions/0x100040d0.c:59-101`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Point {
    /// The stored b16 x.
    pub x: i16,
    /// The stored b16 y.
    pub y: i16,
}

/// An RGBA colour reference, as the plug-in keeps it: four bytes, alpha last.
///
/// The order is fixed by what the plug-in does with the value, not by a guess: it
/// copies these four bytes into its struct verbatim (`functions/0x100044d0.c:31-43`),
/// reads them back as one native word and assembles `CreateSolidBrush`'s `COLORREF`
/// from the low three (`functions/0x10019f00.c:62-64`), which puts byte 0 in the red
/// slot and byte 2 in the blue one. The fourth byte is then the one compared against
/// `0x32` as a near-transparent threshold (`functions/0x10019f00.c:56-58`), so it is
/// the alpha.
///
/// The fourth byte is not always an alpha, though. For the pen colour it selects the
/// GDI pen style (`docs/records-objects.md`), and which style really reaches
/// `CreatePen` is unresolved, so it stays a byte here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Colour {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// The fourth byte: alpha for a fill, the pen-style selector for a pen.
    pub a: u8,
}

impl Colour {
    /// Reads the four bytes at `index` as a colour reference.
    fn at(bytes: &[u8], index: usize) -> Option<Self> {
        // `u32_at` is only a whole-group fetch here: the bytes come straight back out
        // in file order through `to_be_bytes`, so nothing about the format's byte
        // order is implied by reading a word.
        bytes.u32_at(index).map(|value| value.to_be_bytes().into())
    }

    fn to_array(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

impl From<[u8; 4]> for Colour {
    fn from(bytes: [u8; 4]) -> Self {
        Self {
            r: bytes[0],
            g: bytes[1],
            b: bytes[2],
            a: bytes[3],
        }
    }
}

/// A rectangle of stored coordinates: the box of a `'T'` text object, the hot
/// rectangle of a `'D'` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    /// The b16 at payload offset 2.
    pub left: i16,
    /// The b16 at payload offset 4.
    pub top: i16,
    /// The b16 at payload offset 6.
    pub right: i16,
    /// The b16 at payload offset 8.
    pub bottom: i16,
}

impl Rect {
    fn at(bytes: &[u8]) -> Option<Self> {
        Some(Self {
            left: bytes.s16_at(2)?,
            top: bytes.s16_at(4)?,
            right: bytes.s16_at(6)?,
            bottom: bytes.s16_at(8)?,
        })
    }

    fn to_bytes(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.left.to_be_bytes());
        out.extend_from_slice(&self.top.to_be_bytes());
        out.extend_from_slice(&self.right.to_be_bytes());
        out.extend_from_slice(&self.bottom.to_be_bytes());
    }
}

/// A run of stored `(x, y)` pairs, borrowed rather than copied.
///
/// `'L'`, `'Q'` and `'K'` all carry point arrays, and a file may hold thousands of
/// them; copying each into a `Vec<Point>` in a `no_std` core would be the whole
/// allocation budget of a parse. The slice is always a whole number of pairs:
/// [`Points::new`] drops a trailing partial pair, and the caller keeps those bytes
/// as `rest`, so nothing is lost and nothing is invented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Points<'a> {
    bytes: &'a [u8],
}

impl<'a> Points<'a> {
    /// Wraps `bytes`, keeping only whole pairs.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes: &bytes[..bytes.len() - bytes.len() % 4],
        }
    }

    /// How many points are stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len() / 4
    }

    /// Whether the array is empty, which `'K'` and `'Q'` may legally be.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The point at `index`, or `None` past the end.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<Point> {
        let at = index.checked_mul(4)?;
        Some(Point {
            x: self.bytes.s16_at(at)?,
            y: self.bytes.s16_at(at + 2)?,
        })
    }

    /// The points, in file order.
    pub fn iter(&self) -> impl Iterator<Item = Point> + '_ {
        (0..self.len()).filter_map(move |index| self.get(index))
    }

    /// The bytes this array occupies, for [`Body::encode`].
    #[must_use]
    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }
}

/// The four b16 `'H'` text metrics, in the order they are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HintMetrics {
    /// The b16 at payload offset 2; `difc`'s height, which the plug-in clamps to
    /// 2..400.
    pub height: i16,
    /// The b16 at offset 4; `difc`'s width, clamped to 2..4000.
    pub width: i16,
    /// The b16 at offset 6; external leading, clamped to -100..2000.
    pub external_leading: i16,
    /// The b16 at offset 8; the underline/kern offset, clamped to -100..2000.
    pub kern: i16,
}

/// `'A'`, the animation cast: a linked page drawn under a transform
/// (`dispatcher:273-293`).
///
/// Field names follow `difc`, the only external description that lists them. The
/// three angles are stored integers; divide by [`Level::angle_units_per_turn`] to
/// get a turn. In which order the plug-in applies them is unresolved
/// (`docs/STATUS.md`), so they are kept as stored and never combined here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cast<'a> {
    /// The b16 at 0: the link field every builder record starts with.
    pub link: u16,
    /// The byte at 2: how many key frames the cast carries.
    pub count: u8,
    /// The b16 at 3: the page the cast links to.
    pub base: u16,
    /// The byte at 5: which motion graph drives it.
    pub motion_attr: u8,
    /// The byte at 6: the deepest layer to draw.
    pub max_layer: u8,
    /// The b16 at 7: texture-space u.
    pub u0: i16,
    /// The b16 at 9: texture-space v.
    pub v0: i16,
    /// The b16 at 0x0b: destination x.
    pub x1: i16,
    /// The b16 at 0x0d: destination y.
    pub y1: i16,
    /// The b16 at 0x0f, `difc`'s `r`.
    pub r: i16,
    /// The b16 at 0x11: width delta.
    pub wd: i16,
    /// The b16 at 0x13: height delta.
    pub hd: i16,
    /// The b32 at 0x15, one of three angles.
    pub phi: i32,
    /// The b32 at 0x19.
    pub theta: i32,
    /// The b32 at 0x1d.
    pub psi: i32,
    /// Bytes past the 33 the fields occupy.
    pub tail: &'a [u8],
}

/// `'D'`, a command: a rectangle, a code and whatever argument the code takes
/// (`dispatcher:324-337`, building through `FUN_10008170`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command<'a> {
    /// The b16 at 0.
    pub link: u16,
    /// The rectangle at 2, 4, 6, 8: what a click or a zoom applies to.
    pub rect: Rect,
    /// The byte at 10, as stored. [`Command::code_for`] gives what it means.
    pub code: u8,
    /// The payload from 11: a b16 parameter, or text, or nothing.
    pub args: &'a [u8],
}

impl<'a> Command<'a> {
    /// The code after the pre-level-1 remap.
    ///
    /// Below level 1 `FUN_10008170` rewrites seven codes
    /// (`functions/0x10008170.c:46-63`), so the same byte means a different command
    /// depending on the level the file declares.
    #[must_use]
    pub fn code_for(&self, level: Level) -> u8 {
        if level.remaps_command_codes() {
            remap_legacy_code(self.code)
        } else {
            self.code
        }
    }

    /// The b16 at payload offset 11.
    ///
    /// Codes 1, 2, 0x1f and 0x23 read it, and only from level `0x90` up
    /// (`functions/0x10008170.c:94-106`); other codes reach a parameter further
    /// down the same function. `None` only when the record is too short to carry
    /// it: this reads a field, it does not decide whether the code uses it.
    #[must_use]
    pub fn para(&self) -> Option<u16> {
        self.args.u16_at(0)
    }

    /// The bytes from payload offset 11, which the jump and repeat codes spell out
    /// as a sticker name, sometimes after a number of seconds.
    #[must_use]
    pub fn text(&self) -> &'a [u8] {
        self.args
    }
}
/// The codes `FUN_10008170` rewrites below level 1
/// (`functions/0x10008170.c:46-63`): 8 to 0x24, 9 and 0x18 and 0x19 to 6, 0x17 to 4,
/// 0x1a and 0x1b to 0. A code not in the table passes through.
#[must_use]
pub fn remap_legacy_code(code: u8) -> u8 {
    match code {
        0x08 => 0x24,
        0x09 | 0x18 | 0x19 => 0x06,
        0x17 => 0x04,
        0x1A | 0x1B => 0x00,
        _ => code,
    }
}

/// `'H'`, text hinting (`dispatcher:409-471`), whose length has grown three times:
/// `difc` documents 11 payload bytes, and the plug-in reads 2, then 10, then 13,
/// gated on what `attr` allows.
///
/// Only the first two bytes are a fixed prefix. The metrics and the bytes past
/// `difc`'s form are accessors over [`Hinting::tail`] at absolute payload offsets,
/// because reading them is gated on `attr` and a writer must not invent bytes a file
/// never had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hinting<'a> {
    /// The byte at 0: `difc`'s `abiu`, the alignment and style bits.
    pub abiu: u8,
    /// The byte at 1: `difc`'s `box`, the shadow and box bits.
    pub box_flags: u8,
    /// The payload from 2.
    pub tail: &'a [u8],
}

impl Hinting<'_> {
    /// The four b16 metrics, if all eight bytes are present.
    #[must_use]
    pub fn metrics(&self) -> Option<HintMetrics> {
        let tail = self.tail;
        let (Some(height), Some(width), Some(external_leading), Some(kern)) = (
            tail.s16_at(0),
            tail.s16_at(2),
            tail.s16_at(4),
            tail.s16_at(6),
        ) else {
            return None;
        };
        Some(HintMetrics {
            height,
            width,
            external_leading,
            kern,
        })
    }

    /// The byte at payload offset 10, which the plug-in reads only above `attr` 10.
    #[must_use]
    pub fn strikeout(&self) -> Option<u8> {
        self.tail.byte(8)
    }

    /// The byte at payload offset 11: above `attr` 12 the plug-in writes the shape
    /// byte a second time from here (`dispatcher:449-470`).
    #[must_use]
    pub fn shape_again(&self) -> Option<u8> {
        self.tail.byte(9)
    }

    /// The byte at payload offset 12, which goes to `struct+0x16`.
    #[must_use]
    pub fn struct_plus_16(&self) -> Option<u8> {
        self.tail.byte(10)
    }
}

/// `'R'`, a copy of a vector object panned so its first point lands on `x, y`
/// (`dispatcher:773-790`, builder `FUN_100040d0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Translated<'a> {
    /// The byte at payload offset 0 - `p[0]`, the source index from level 2.
    pub p0: u8,
    /// The b16 at 1: where the copy's first point goes.
    pub x: i16,
    /// The b16 at 3.
    pub y: i16,
    /// The record's attribute byte, the splice position from level 2. Kept because
    /// [`Translated::source`] and [`Translated::position`] choose between it and
    /// [`Translated::p0`] using the format level.
    pub attr: u8,
    /// Bytes past the five `'R`'s LENGTH occupies; empty unless a file says
    /// otherwise, since `'R`'s LENGTH is fixed.
    pub rest: &'a [u8],
}

impl Translated<'_> {
    /// Which object the copy takes its points from, counted from the newest.
    ///
    /// The two index sources swap with the format level (`dispatcher:773-790`):
    /// from level 2 the source is `p[0]` and the attribute is the splice position,
    /// below level 2 they are reversed.
    ///
    /// The source counts from the head of `doc+0xe9b`
    /// (`functions/0x100040d0.c:24-39`) and every new object is pushed at the head
    /// (`dispatcher:997-998`), so 1 is the most recently created object - `difc`'s
    /// "Mth from the end". A source of 0 resolves to nothing, and the builder
    /// returns -1, which is why the index cannot be the attribute: 1101 of the
    /// corpus' 1148 `'R'` records have `attr = 0`.
    #[must_use]
    pub fn source(&self, level: Level) -> u8 {
        if level.swaps_record_indices() {
            self.p0
        } else {
            self.attr
        }
    }

    /// The 1-based position the copy splices into its list. 0 means join the head,
    /// which is what `FUN_10003b50` does for a position that is not positive
    /// (`functions/0x10003b50.c:24-38`).
    #[must_use]
    pub fn position(&self, level: Level) -> u8 {
        if level.swaps_record_indices() {
            self.attr
        } else {
            self.p0
        }
    }
}

/// Whether the dispatcher has a `case` for this tag (`dispatcher:162-1065`).
///
/// The list is every `case` label in `functions/0x10006110.c`; a byte that is not
/// here reaches `default:` at `dispatcher:177-181` and is dropped after its LENGTH
/// is honoured. That is the format's forward-compatibility mechanism, and it is why
/// an unknown tag is a fact to report rather than an error to raise.
fn has_handler(tag: u8) -> bool {
    matches!(
        tag,
        b'!' | b'$'
            | b'@'
            | b'A'..=b'I'
            | b'J'..=b'L'
            | b'N'..=b'V'
            | b'X'..=b'Z'
            | b'a'..=b'f'
            | b'i' | b'j'
            | b'n'
            | b'o'
            | b'q'..=b'v'
            | b'w'
            | b'x'
            | b'y' | b'z'
    )
}

/// A tag whose bytes change nothing, either because it has no case or because its
/// case breaks immediately (`dispatcher:177-188`).
///
/// Its LENGTH still applies, so it still moves the read position: an ignored record
/// is not an absent one. The digits are the exception - they reach `default:` too,
/// but that branch clears the current object for `0x30..=0x39`, which is a real
/// effect on the records that follow.
#[must_use]
pub fn is_no_op(tag: u8) -> bool {
    if tag.is_ascii_digit() {
        return false;
    }
    // The shared no-op case at `dispatcher:182-187`, then everything with no case.
    matches!(tag, b'#' | b'N' | b'Y' | b'j' | b'n' | b'x') || !has_handler(tag)
}

/// One record read as far as this build understands.
///
/// Every variant can reproduce the bytes it was made from; see
/// [the byte-exactness rule](self#the-byte-exactness-rule).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body<'a> {
    /// `'V'` (`dispatcher:863-867`): the format level.
    Level {
        /// The b16, stored verbatim by the plug-in.
        level: Level,
        /// Payload past the two bytes.
        rest: &'a [u8],
    },
    /// `'I'` (`dispatcher:472-503`): the page size in pixels.
    PageSize {
        /// The b16 at 0, which the plug-in stores shifted left by 4.
        width_px: u16,
        /// The b16 at 2.
        height_px: u16,
        /// Payload past the four bytes.
        rest: &'a [u8],
    },
    /// `'B'` (`dispatcher:294-318`): two words that `difc` calls a brush.
    ///
    /// Two b16s, read in order. The first goes to `doc+0x12e0`; the second has its low
    /// byte dropped by a shift right and back left, and what is left goes to
    /// `doc+0x12e2` (`:297-303`, `:317`). Then, and only at driver mode 0, bit 0 of the
    /// second word picks between two sets of defaults written to the show's fields at
    /// `+0x114`, `+0x118` and `+0x11c` - and the two sets are the same colour and the
    /// same zero with one byte differing, so all the record really decides is that byte
    /// (`:305-316`).
    ///
    /// `difc` describes a brush style and a hatch index at these offsets. The
    /// dispatcher has no branch on the attribute here that could tell two forms
    /// apart, so this decodes the pair it actually reads and claims nothing else.
    Brush {
        /// The b16 at 0.
        first: u16,
        /// The b16 at 2.
        second: u16,
        /// Payload past the four bytes; `'B`'s LENGTH is its attribute, and the
        /// plug-in reads exactly four.
        rest: &'a [u8],
    },
    /// `'Z'` (`dispatcher:872-880`): one of the page's colour slots.
    PageColour {
        /// The byte at 0. Only 1 is handled.
        selector: u8,
        /// The three bytes at 1..4.
        colour: [u8; 3],
        /// Payload past the four bytes.
        rest: &'a [u8],
    },
    /// `'P'` (`dispatcher:741-756`): close a page, with its duration.
    EndPage {
        /// The byte at 0, the low half of the duration.
        low: u8,
        /// Payload past the one byte; `'P`'s LENGTH is fixed at 1.
        rest: &'a [u8],
    },
    /// `'S'` (`dispatcher:791-831`): the page's label, which jump commands name.
    ///
    /// The whole payload, which is why `'S'` needs an attribute to carry its length:
    /// there is no terminator inside it.
    Label(&'a [u8]),
    /// `'O'` with a payload (`dispatcher:667-740`): a file the show refers to.
    File {
        /// The byte at 0: 0 midi or png, 1 bmp, 2 wav, 4 eva.
        kind: u8,
        /// The name, Shift-JIS, up to the first `0x00`.
        name: &'a [u8],
        /// The `0x00` and anything after it.
        rest: &'a [u8],
    },
    /// `'O'` with an empty payload: the bytes arrive in the `'b'` that follows.
    FilePlaceholder,
    /// `'X'` (`dispatcher:869-871`): the three colour references.
    ///
    /// The record is twelve bytes counting its attribute, which is `fill0.r` - see
    /// [`Body::encode`], which does not write that byte back.
    Colours {
        /// The first fill; its red is the record's attribute byte.
        fill0: Colour,
        /// The second fill.
        fill1: Colour,
        /// The stroke; its `a` selects the pen style.
        pen: Colour,
    },
    /// `'$'` (`dispatcher:189-252`): a colour for the shadow or the box, depending
    /// on the current object's kind and on `selector`.
    Colour2 {
        /// The byte at 0.
        selector: u8,
        /// The four bytes at 1..5, read only when `selector` is 0..2 and they are
        /// there. Which field they write depends on the current object's kind.
        colour: Option<Colour>,
        /// Payload past what was read.
        rest: &'a [u8],
    },
    /// `'K'` (`dispatcher:569-606`): the gradient reference points.
    ///
    /// Up to four b16 pairs, as far as `attr` and the payload both allow. The
    /// plug-in's own bounds are on the attribute: it reads the first two points
    /// always, a third only from `attr` 12 up, and a fourth only above 15
    /// (`functions/0x10006110.c:577`, `:592`). Below 12 it derives the third point as
    /// `(gp0 + gp1 + 1) / 2` per axis and copies the fourth from it - a builder
    /// behaviour, so it belongs to M2, not to this reading. Between 12 and 15 the
    /// fourth point is left at whatever the object already held.
    ///
    /// The corpus has two shapes only: `attr` 16 (204 records) and one `attr` 8.
    GradientPoints {
        /// Up to four b16 pairs, as far as `attr` and the payload both allow. Below
        /// a full four the plug-in derives gp2 as `(gp0 + gp1 + 1) / 2` and copies
        /// gp3 from gp2, which is an M2 builder question, not a reading one.
        points: Points<'a>,
        /// Payload past whole pairs.
        rest: &'a [u8],
    },
    /// `'J'` (`dispatcher:504-568`): a string for the current object.
    String {
        /// The byte at 0: on an `'A'` cast it selects which of three strings to
        /// replace, and must be 0..2; on a text object it is stored as a byte.
        index: u8,
        /// The text from 1, up to the first `0x00`.
        text: &'a [u8],
        /// The `0x00` and anything after it.
        rest: &'a [u8],
    },
    /// `'H'` (`dispatcher:409-471`): text hinting.
    Hinting(Hinting<'a>),
    /// `'C'` and `'E'` (`dispatcher:319-323`, `:338-342`): one bit per point, the
    /// high bit of the first byte being point 0.
    ///
    /// Which tag the record carried is what matters here, and the caller has it:
    /// `'C'` sets bit 0 of each selected point's flag byte and `'E'` bit 1
    /// (`functions/0x10003f40.c:19-49`). An empty payload is not "no points": the
    /// builder branches on the length byte, so it means *clear that bit for every
    /// point* - and `'C`'s and `'E`'s `LENGTH` is the attribute, so the two readings
    /// come to the same thing on a file the walk produced.
    PointFlags(&'a [u8]),
    /// `'!'` (`dispatcher:163-181`): a link expressed as a step count.
    Link {
        /// The b32 at 0: walk this many `+0x1e` links back from the current object.
        /// 0 leaves the link unset.
        count: u32,
        /// Payload past the four bytes.
        rest: &'a [u8],
    },
    /// `'L'` (`dispatcher:631-666`): a polyline - and a key-frame carrier for the
    /// preceding `'A'`, when that was the last object created.
    Vector {
        /// The b16 at 0.
        link: u16,
        /// The `attr` points from 2.
        points: Points<'a>,
        /// Payload past whole pairs, which framing leaves empty for `'L`.
        rest: &'a [u8],
    },
    /// `'R'` (`dispatcher:773-790`): a translated copy of a vector object.
    Translated(Translated<'a>),
    /// `'F'` and `'U'` (`dispatcher:343-358`, `:847-862`): a copy whose source index
    /// is a b16 in the payload.
    CopyFromPayload {
        /// The b16 at 0: the object to copy, counted from the newest.
        source: u16,
        /// Payload past the two bytes. The handler reads nothing else, so an
        /// attribute larger than 2 only drags bytes along - `difc` notes the same.
        rest: &'a [u8],
    },
    /// `'s'` and `'u'` (`dispatcher:987-1001`, `:1036-1049`): a copy whose source
    /// index *is* the attribute, which also stays the splice position.
    CopyFromAttribute(&'a [u8]),
    /// `'T'` (`dispatcher:832-846`): a string in a rectangle.
    Text {
        /// The b16 at 0.
        link: u16,
        /// The box at 2, 4, 6, 8.
        rect: Rect,
        /// The text from 10, to the end of the record.
        text: &'a [u8],
    },
    /// `'Q'` (`dispatcher:758-772`): a motion graph, a time remapping curve.
    Graph {
        /// The b16 at 0.
        link: u16,
        /// The points from 2.
        points: Points<'a>,
        /// Payload past whole pairs.
        rest: &'a [u8],
    },
    /// `'A'` (`dispatcher:273-293`): an animation cast.
    Cast(Cast<'a>),
    /// `'D'` (`dispatcher:324-337`): a command.
    Command(Command<'a>),
    /// `'G'` (`dispatcher:359-408`): a placeholder carried into a page. Its
    /// attribute selects which list it joins; an attribute the plug-in does not know
    /// drops the record.
    Ghost {
        /// The b16 at 0.
        link: u16,
        /// Payload past the two bytes.
        rest: &'a [u8],
    },
    /// `'@'` (`dispatcher:253-272`): a member of the type-15 queue.
    Member {
        /// The b16 at 0.
        link: u16,
        /// The b16 at 2.
        value: u16,
        /// Payload past the four bytes.
        rest: &'a [u8],
    },
    /// A tag whose value *is* the attribute byte, or whose only effect is to clear
    /// the current object - so nothing in the payload is a field.
    ///
    /// This is the dispatcher's own group. The attribute records `'a'`, `'c'`, `'d'`,
    /// `'e'`, `'f'`, `'i'`, `'o'`, `'q'`, `'r'`, `'t'`, `'w'`, `'y'` and `'z'` take
    /// their value from `attr` and carry no payload; the digits `0` through `9` clear
    /// the current object, so that attribute records after them apply to nothing
    /// (`dispatcher:177-181`).
    NoFields(&'a [u8]),
    /// A record the dispatcher ignores ([`is_no_op`]), payload carried verbatim.
    ///
    /// Its LENGTH still applies, so it still moves the read position: an ignored
    /// record is not an absent one.
    Ignored(&'a [u8]),
    /// `'b'` (`dispatcher:118-153`): a file carried inline.
    Resource {
        /// The b32 at payload offset 4, which framed the blob.
        size: u32,
        /// The blob itself: any file format. `'O'` gives it a name and a type; a
        /// 31-byte header plus four bytes per pixel is the plug-in's own bitmap, and
        /// 270 of the corpus' 280 blobs are not one (`docs/STATUS.md`).
        blob: &'a [u8],
    },
    /// A payload this build reads no fields from: a tag it has never seen, or a
    /// known tag whose payload is shorter than its own `attr` declares.
    ///
    /// Kept byte-for-byte so a record nothing explains still round-trips, which is
    /// what makes an editor that rewrites a file it only partly understands safe.
    Raw(&'a [u8]),
}

impl<'a> Body<'a> {
    /// Reads one record's fields.
    ///
    /// The groups are the dispatcher's own shape: state records, which change what
    /// comes after; attribute records, which change the current object; object
    /// records, which create one; and the inline resource.
    pub fn decode(record: &Record<'a>) -> Self {
        let body = record.body;
        if record.tag == TAG_BINARY {
            return decode_resource(body);
        }
        if is_no_op(record.tag) {
            return Self::Ignored(body);
        }
        match record.tag {
            b'V' | b'I' | b'B' | b'Z' | b'P' | b'S' | b'O' => decode_state(record),
            b'X' | b'$' | b'K' | b'J' | b'H' | b'C' | b'E' | b'!' => decode_attribute(record),
            b'L' | b'R' | b'F' | b'U' | b'T' | b'Q' | b'A' | b'D' | b'G' | b'@' => {
                decode_object(record)
            }
            b's' | b'u' => Self::CopyFromAttribute(body),
            b'0'..=b'9' => Self::NoFields(body),
            // Every remaining lowercase tag's LENGTH is 0, so its whole value is the
            // attribute byte: the attribute records, and any lowercase byte the
            // dispatcher has no case for.
            _ if record.tag >= LOWERCASE => Self::NoFields(body),
            _ => Self::Raw(body),
        }
    }

    /// Whether any of the record's payload was read as a field.
    ///
    /// `false` only for [`Body::Raw`], so a caller can tell "this build knows this
    /// tag" from "this build has never seen this tag".
    #[must_use]
    pub fn is_known(&self) -> bool {
        !matches!(self, Self::Raw(_))
    }

    /// The payload these fields stand for, in file order.
    ///
    /// Fields first, then whatever the decoder did not read: that is what makes
    /// `tag, attr, encode()` the record's own bytes again. One asymmetry, documented
    /// on [`Body::Colours`]: `'X`'s attribute byte *is* `fill0.r`, so this function
    /// does not write it - the caller writes it as the attribute.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Self::Level { level, rest } => {
                out.extend_from_slice(&level.0.to_be_bytes());
                out.extend_from_slice(rest);
            }
            Self::PageSize {
                width_px,
                height_px,
                rest,
            } => {
                out.extend_from_slice(&width_px.to_be_bytes());
                out.extend_from_slice(&height_px.to_be_bytes());
                out.extend_from_slice(rest);
            }
            Self::Brush {
                first,
                second,
                rest,
            } => {
                out.extend_from_slice(&first.to_be_bytes());
                out.extend_from_slice(&second.to_be_bytes());
                out.extend_from_slice(rest);
            }
            Self::PageColour {
                selector,
                colour,
                rest,
            } => {
                out.push(*selector);
                out.extend_from_slice(colour);
                out.extend_from_slice(rest);
            }
            Self::EndPage { low, rest } => {
                out.push(*low);
                out.extend_from_slice(rest);
            }
            Self::Label(bytes) | Self::PointFlags(bytes) => out.extend_from_slice(bytes),
            Self::File { kind, name, rest } => {
                out.push(*kind);
                out.extend_from_slice(name);
                out.extend_from_slice(rest);
            }
            Self::FilePlaceholder => {}
            Self::Colours { fill0, fill1, pen } => {
                // fill0.r went out as the attribute byte.
                out.extend_from_slice(&[fill0.g, fill0.b, fill0.a]);
                out.extend_from_slice(&fill1.to_array());
                out.extend_from_slice(&pen.to_array());
            }
            Self::Colour2 {
                selector,
                colour,
                rest,
            } => {
                out.push(*selector);
                if let Some(colour) = colour {
                    out.extend_from_slice(&colour.to_array());
                }
                out.extend_from_slice(rest);
            }
            Self::GradientPoints { points, rest } => {
                out.extend_from_slice(points.bytes());
                out.extend_from_slice(rest);
            }
            Self::String { index, text, rest } => {
                out.push(*index);
                out.extend_from_slice(text);
                out.extend_from_slice(rest);
            }
            Self::Hinting(hinting) => {
                out.push(hinting.abiu);
                out.push(hinting.box_flags);
                out.extend_from_slice(hinting.tail);
            }
            Self::Link { count, rest } => {
                out.extend_from_slice(&count.to_be_bytes());
                out.extend_from_slice(rest);
            }
            // 'L' and 'Q' are the same shape: a link and a run of stored pairs.
            Self::Vector { link, points, rest } | Self::Graph { link, points, rest } => {
                out.extend_from_slice(&link.to_be_bytes());
                out.extend_from_slice(points.bytes());
                out.extend_from_slice(rest);
            }
            Self::Translated(copy) => {
                out.push(copy.p0);
                out.extend_from_slice(&copy.x.to_be_bytes());
                out.extend_from_slice(&copy.y.to_be_bytes());
                out.extend_from_slice(copy.rest);
            }
            Self::CopyFromPayload { source, rest } => {
                out.extend_from_slice(&source.to_be_bytes());
                out.extend_from_slice(rest);
            }
            Self::CopyFromAttribute(rest) => out.extend_from_slice(rest),
            Self::Text { link, rect, text } => {
                out.extend_from_slice(&link.to_be_bytes());
                rect.to_bytes(&mut out);
                out.extend_from_slice(text);
            }
            Self::Cast(cast) => {
                out.extend_from_slice(&cast.link.to_be_bytes());
                out.push(cast.count);
                out.extend_from_slice(&cast.base.to_be_bytes());
                out.push(cast.motion_attr);
                out.push(cast.max_layer);
                out.extend_from_slice(&cast.u0.to_be_bytes());
                out.extend_from_slice(&cast.v0.to_be_bytes());
                out.extend_from_slice(&cast.x1.to_be_bytes());
                out.extend_from_slice(&cast.y1.to_be_bytes());
                out.extend_from_slice(&cast.r.to_be_bytes());
                out.extend_from_slice(&cast.wd.to_be_bytes());
                out.extend_from_slice(&cast.hd.to_be_bytes());
                out.extend_from_slice(&cast.phi.to_be_bytes());
                out.extend_from_slice(&cast.theta.to_be_bytes());
                out.extend_from_slice(&cast.psi.to_be_bytes());
                out.extend_from_slice(cast.tail);
            }
            Self::Command(command) => {
                out.extend_from_slice(&command.link.to_be_bytes());
                command.rect.to_bytes(&mut out);
                out.push(command.code);
                out.extend_from_slice(command.args);
            }
            Self::Ghost { link, rest } => {
                out.extend_from_slice(&link.to_be_bytes());
                out.extend_from_slice(rest);
            }
            Self::Member { link, value, rest } => {
                out.extend_from_slice(&link.to_be_bytes());
                out.extend_from_slice(&value.to_be_bytes());
                out.extend_from_slice(rest);
            }
            Self::NoFields(body) | Self::Ignored(body) | Self::Raw(body) => {
                out.extend_from_slice(body);
            }
            Self::Resource { size, blob } => {
                out.extend_from_slice(&EMBEDDED_MAGIC);
                out.extend_from_slice(&size.to_be_bytes());
                out.extend_from_slice(blob);
            }
        }
        out
    }
}

/// `'b'`: the inline block, which framing has already checked the magic of and
/// measured.
fn decode_resource(body: &[u8]) -> Body<'_> {
    let Some(size) = body.u32_at(4) else {
        // framing refuses a record without the eight header bytes, so this is a
        // hand-built record.
        return Body::Raw(body);
    };
    Body::Resource {
        size,
        blob: body.get(8..).unwrap_or(&[]),
    }
}

/// The records that change what comes after them.
fn decode_state<'a>(record: &Record<'a>) -> Body<'a> {
    let body = record.body;
    match record.tag {
        b'V' => {
            let Some(level) = body.u16_at(0) else {
                return Body::Raw(body);
            };
            Body::Level {
                level: Level(level),
                rest: &body[2..],
            }
        }
        b'I' => {
            let (Some(width_px), Some(height_px)) = (body.u16_at(0), body.u16_at(2)) else {
                return Body::Raw(body);
            };
            Body::PageSize {
                width_px,
                height_px,
                rest: &body[4..],
            }
        }
        b'B' => {
            let (Some(first), Some(second)) = (body.u16_at(0), body.u16_at(2)) else {
                return Body::Raw(body);
            };
            Body::Brush {
                first,
                second,
                rest: &body[4..],
            }
        }
        b'Z' => {
            let (Some(selector), Some(colour)) = (
                body.byte(0),
                body.get(1..4)
                    .and_then(|bytes| <[u8; 3]>::try_from(bytes).ok()),
            ) else {
                return Body::Raw(body);
            };
            Body::PageColour {
                selector,
                colour,
                rest: &body[4..],
            }
        }
        b'P' => {
            let Some(low) = body.byte(0) else {
                return Body::Raw(body);
            };
            Body::EndPage {
                low,
                rest: &body[1..],
            }
        }
        b'S' => Body::Label(body),
        b'O' => {
            let Some(kind) = body.byte(0) else {
                return if body.is_empty() {
                    Body::FilePlaceholder
                } else {
                    Body::Raw(body)
                };
            };
            let name = body.to_nul(1);
            Body::File {
                kind,
                name,
                rest: &body[1 + name.len()..],
            }
        }
        // decode only routes the state tags here.
        _ => Body::Raw(body),
    }
}

/// The records that change the current object.
fn decode_attribute<'a>(record: &Record<'a>) -> Body<'a> {
    let body = record.body;
    match record.tag {
        b'X' => {
            let (Some(g), Some(b), Some(a)) = (body.byte(0), body.byte(1), body.byte(2)) else {
                return Body::Raw(body);
            };
            let (Some(fill1), Some(pen)) = (Colour::at(body, 3), Colour::at(body, 7)) else {
                return Body::Raw(body);
            };
            Body::Colours {
                // 'X' is the one record whose twelve-byte value starts before the
                // payload: the attribute byte is the first colour's red.
                fill0: Colour {
                    r: record.attr,
                    g,
                    b,
                    a,
                },
                fill1,
                pen,
            }
        }
        b'$' => {
            let Some(selector) = body.byte(0) else {
                return Body::Raw(body);
            };
            // The plug-in reads the colour for selectors 0..2; other selectors mean
            // something different per object kind, so the bytes stay raw.
            let colour = if selector <= 2 {
                Colour::at(body, 1)
            } else {
                None
            };
            let read = 1 + usize::from(colour.is_some()) * 4;
            Body::Colour2 {
                selector,
                colour,
                rest: &body[read..],
            }
        }
        b'K' => {
            // Four pairs at most, and only as many as both `attr` declares and the
            // payload holds. A short 'K' has the builder derive the missing points.
            let count = (usize::from(record.attr) / 4).min(body.len() / 4).min(4);
            let points = Points::new(&body[..count * 4]);
            Body::GradientPoints {
                points,
                rest: &body[points.bytes().len()..],
            }
        }
        b'J' => {
            let Some(index) = body.byte(0) else {
                return Body::Raw(body);
            };
            let text = body.to_nul(1);
            Body::String {
                index,
                text,
                rest: &body[1 + text.len()..],
            }
        }
        b'H' => {
            let (Some(abiu), Some(box_flags)) = (body.byte(0), body.byte(1)) else {
                return Body::Raw(body);
            };
            Body::Hinting(Hinting {
                abiu,
                box_flags,
                tail: &body[2..],
            })
        }
        b'C' | b'E' => Body::PointFlags(body),
        b'!' => {
            let Some(count) = body.u32_at(0) else {
                return Body::Raw(body);
            };
            Body::Link {
                count,
                rest: &body[4..],
            }
        }
        _ => Body::Raw(body),
    }
}

/// The records that create an object.
fn decode_object<'a>(record: &Record<'a>) -> Body<'a> {
    let body = record.body;
    match record.tag {
        // 'L' and 'Q' are stored the same way and differ only in their LENGTH rule,
        // which framing has already honoured.
        b'L' | b'Q' => {
            let Some(link) = body.u16_at(0) else {
                return Body::Raw(body);
            };
            // The list position is the b16 at `payload[0..2]` and the points are packed
            // four bytes each right after it - `'Q`' reads them with `FUN_10004480`,
            // which advances its source by 4 while it writes its destination by 5
            // (`functions/0x10004480.c:23-29`).
            let points = Points::new(&body[2..]);
            let payload = &body[2 + points.bytes().len()..];
            if record.tag == b'Q' {
                Body::Graph {
                    link,
                    points,
                    rest: payload,
                }
            } else {
                Body::Vector {
                    link,
                    points,
                    rest: payload,
                }
            }
        }
        b'R' => {
            let (Some(p0), Some(x), Some(y)) = (body.byte(0), body.s16_at(1), body.s16_at(3))
            else {
                return Body::Raw(body);
            };
            Body::Translated(Translated {
                p0,
                x,
                y,
                attr: record.attr,
                rest: &body[5..],
            })
        }
        b'F' | b'U' => {
            let Some(source) = body.u16_at(0) else {
                return Body::Raw(body);
            };
            Body::CopyFromPayload {
                source,
                rest: &body[2..],
            }
        }
        b'T' => {
            let (Some(link), Some(rect)) = (body.u16_at(0), Rect::at(body)) else {
                return Body::Raw(body);
            };
            Body::Text {
                link,
                rect,
                text: &body[10..],
            }
        }
        b'A' => {
            let (
                Some(link),
                Some(count),
                Some(base),
                Some(motion_attr),
                Some(max_layer),
                Some(u0),
                Some(v0),
                Some(x1),
                Some(y1),
                Some(r),
                Some(wd),
                Some(hd),
                Some(phi),
                Some(theta),
                Some(psi),
            ) = (
                body.u16_at(0),
                body.byte(2),
                body.u16_at(3),
                body.byte(5),
                body.byte(6),
                body.s16_at(7),
                body.s16_at(9),
                body.s16_at(0x0B),
                body.s16_at(0x0D),
                body.s16_at(0x0F),
                body.s16_at(0x11),
                body.s16_at(0x13),
                body.s32_at(0x15),
                body.s32_at(0x19),
                body.s32_at(0x1D),
            )
            else {
                return Body::Raw(body);
            };
            Body::Cast(Cast {
                link,
                count,
                base,
                motion_attr,
                max_layer,
                u0,
                v0,
                x1,
                y1,
                r,
                wd,
                hd,
                phi,
                theta,
                psi,
                tail: &body[33..],
            })
        }
        b'D' => {
            let (Some(link), Some(rect), Some(code)) =
                (body.u16_at(0), Rect::at(body), body.byte(10))
            else {
                return Body::Raw(body);
            };
            Body::Command(Command {
                link,
                rect,
                code,
                args: &body[11..],
            })
        }
        b'G' => {
            let Some(link) = body.u16_at(0) else {
                return Body::Raw(body);
            };
            Body::Ghost {
                link,
                rest: &body[2..],
            }
        }
        b'@' => {
            let (Some(link), Some(value)) = (body.u16_at(0), body.u16_at(2)) else {
                return Body::Raw(body);
            };
            Body::Member {
                link,
                value,
                rest: &body[4..],
            }
        }
        _ => Body::Raw(body),
    }
}
