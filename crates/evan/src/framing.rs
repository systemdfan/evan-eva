// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The byte-exact record framing of an EVA stream.
//!
//! This module is a transcription of the plug-in's record reader, Ghidra function
//! `FUN_10006110` in `npeva32.dll` Ver. 2.81, plus its driver `FUN_10004d50` and
//! its open routine `FUN_10004a90`. Line numbers cited as `dispatcher:NNN` are
//! `functions/0x10006110.c`, `driver:NNN` is `0x10004d50.c` and `open:NNN` is
//! `0x10004a90.c`; see `docs/format/framing.md` for the prose version.
//!
//! # How the plug-in reads
//!
//! It never seeks. Each driver iteration calls the reader once and one call
//! consumes exactly one record (`driver:52`, `driver:168`). The state is a
//! two-byte window (a pointer at `doc+0x12a0`) that always sits on the *next*
//! record's tag and attribute byte: `tag = window[0]`, `attr = window[1]`
//! (`dispatcher:70-73`). After dispatching, the reader fills `LENGTH + 2` bytes
//! into `doc+0x81a` (`dispatcher:110`) - the payload, followed by the next
//! record's tag and attribute byte. So the window *is* the tail of the payload
//! buffer, and every attribute byte is read twice.
//!
//! Two consequences that shape this API:
//!
//! * A stream is self-delimiting. You can start reading at a record boundary and
//!   nowhere else, and there is no length field to recover from.
//! * The buffer always holds the bytes *after* the attribute byte. `'P'` proves
//!   it: the duration is `attr * 0x100 + payload[0]` (`dispatcher:743`), so a
//!   payload of `fa` with `attr = 0` is 250 centiseconds, not nought.
//!
//! # Layout
//!
//! ```text
//! file     := header record* end
//! header   := '#' n:u8 name:n          ; name starts with "EVA"
//! record   := tag:u8 attr:u8 payload:LENGTH(tag, attr)
//! end      := 0xff:u8 attr:u8          ; only the tag is looked at
//! ```
//!
//! A well-formed file therefore ends exactly at the terminator, and
//! [`Stream::consumed`] equals the file size. A record's [`Record::body`] holds
//! everything after its attribute byte, so `tag, attr, body` re-serialises a
//! record byte-for-byte - which is what lets an editor write back a file it only
//! partly understands.

use alloc::vec::Vec;

use crate::error::Error;
use crate::level::Level;

/// `'#'`, the first byte of every file (`open:33-100`).
pub const MAGIC: u8 = 0x23;
/// A tag byte that ends the stream (`dispatcher:1063-1064`).
pub const TAG_END: u8 = 0xff;
/// A tag byte that is not a record: the window slides one byte forward
/// (`dispatcher:77-88`).
pub const TAG_RESYNC: u8 = 0x00;
/// `'b'`, the only record whose payload length is not its own attribute byte.
pub const TAG_BINARY: u8 = 0x62;
/// `'V'`, the format level record (`dispatcher:863`).
pub const TAG_VERSION: u8 = 0x56;
/// `'L'`, the vector record, whose length is `attr * 4 + 2` (`dispatcher:97-99`).
///
/// Uppercase: `0x4c`, which matters, because a tag at or above [`LOWERCASE`] never
/// takes a payload at all.
pub const TAG_VECTOR: u8 = b'L';
/// The four bytes that introduce an inline resource (`dispatcher:124-125`).
pub const EMBEDDED_MAGIC: [u8; 4] = [0xff, 0xff, 0x4e, 0x00];
/// Chunk size the plug-in copies an inline resource in (`dispatcher:135-143`).
///
/// Exposed because a writer that wants to be indistinguishable from the original
/// should produce the same chunking when it splits a resource.
pub const EMBEDDED_CHUNK: usize = 0x7ff0;
/// At or above this byte value a tag is "lowercase": one byte of value, no
/// payload (`dispatcher:74,160-161`).
pub const LOWERCASE: u8 = 0x61;
/// The shortest name the header's three-byte `strncmp` can accept (`open:33-100`).
pub const NAME_PREFIX: &[u8] = b"EVA";

/// Payload lengths that do not come from the attribute byte
/// (`dispatcher:92-107`).
///
/// Everything else uses `LENGTH = attr`, so the common encoding on disk is
/// `tag, length, bytes`.
#[must_use]
pub fn fixed_payload_length(tag: u8) -> Option<usize> {
    match tag {
        b'F' | b'G' | b'U' => Some(2),
        b'P' => Some(1),
        b'R' => Some(5),
        b'X' => Some(11),
        _ => None,
    }
}

/// `LENGTH(tag, attr)` - the number of payload bytes that follow the attribute
/// byte, excluding the inline block a `'b'` record may carry
/// (`dispatcher:74-108`).
#[must_use]
pub fn payload_length(tag: u8, attr: u8) -> usize {
    if tag >= LOWERCASE {
        // The value is the attribute byte itself, so there is no payload.
        0
    } else if tag == TAG_VECTOR {
        usize::from(attr) * 4 + 2
    } else {
        fixed_payload_length(tag).unwrap_or_else(|| usize::from(attr))
    }
}

/// The `'#'`-prefixed product name.
///
/// The header is the only fixed part of a file, and it is not really a header:
/// the open routine asks for `n + 2` bytes, so the first record's tag and
/// attribute byte are already in the buffer when record parsing starts
/// (`open:33-100`). That is why samples read `23 0a "EVA-Sharp " 56 02 ...` even
/// though `'V'` is a record, and why [`Header::first_record_offset`] is `n + 2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header<'a> {
    /// The product name, undecoded. `"EVA-Sharp "` in every sample.
    pub name: &'a [u8],
    /// The length byte at offset 1; `name.len()` equals it.
    pub size: usize,
}

impl<'a> Header<'a> {
    /// Where the first record begins: `2 + size`.
    #[must_use]
    pub fn first_record_offset(&self) -> usize {
        2 + self.size
    }

    /// Reads the header, validating the magic and the `"EVA"` prefix exactly as
    /// the plug-in does.
    pub fn parse(data: &'a [u8]) -> Result<Self, Error> {
        if data.len() < 2 {
            return Err(Error::HeaderTooShort);
        }
        if data[0] != MAGIC {
            return Err(Error::BadMagic(data[0]));
        }
        let size = usize::from(data[1]);
        let end = 2 + size;
        if data.len() < end {
            return Err(Error::HeaderTruncated);
        }
        let name = &data[2..end];
        if !name.starts_with(NAME_PREFIX) {
            return Err(Error::NotEva {
                name: name.to_vec(),
            });
        }
        Ok(Self { name, size })
    }
}

/// Big-endian reads over a record payload.
///
/// Every multi-byte integer in EVA is big-endian: `FUN_100043a0` reads a 16-bit
/// value as `b[i] << 8 | b[i + 1]` (`dispatcher:254`, `dispatcher:864`) and
/// `FUN_100043c0` reads 32 bits the same way (`dispatcher:166`).
///
/// This is one trait rather than a helper per module because the byte order is a
/// fact about the format: two implementations of "read a b16" is two chances for
/// the record layer and the field layer to disagree about it. Every read is
/// checked and returns `None` instead of panicking - a truncated record is a fact
/// about a file, not a bug in the reader.
pub(crate) trait Payload {
    /// `self[index]`.
    fn byte(&self, index: usize) -> Option<u8>;
    /// A big-endian `u16` at `self[index..index + 2]`.
    fn u16_at(&self, index: usize) -> Option<u16>;
    /// A big-endian signed `i16`, the plug-in's `(short)` reads.
    fn s16_at(&self, index: usize) -> Option<i16>;
    /// A big-endian `u32` at `self[index..index + 4]`.
    fn u32_at(&self, index: usize) -> Option<u32>;
    /// A big-endian signed `i32`.
    fn s32_at(&self, index: usize) -> Option<i32>;
    /// `self` from `index` to the first `0x00`, or to the end; empty if `index`
    /// is past the end.
    fn to_nul(&self, index: usize) -> &[u8];
}

impl Payload for [u8] {
    fn byte(&self, index: usize) -> Option<u8> {
        self.get(index).copied()
    }

    fn u16_at(&self, index: usize) -> Option<u16> {
        let pair = self.get(index..index + 2)?;
        Some(u16::from_be_bytes([pair[0], pair[1]]))
    }

    fn s16_at(&self, index: usize) -> Option<i16> {
        self.u16_at(index).map(|value| value as i16)
    }

    fn u32_at(&self, index: usize) -> Option<u32> {
        let quad = self.get(index..index + 4)?;
        Some(u32::from_be_bytes([quad[0], quad[1], quad[2], quad[3]]))
    }

    fn s32_at(&self, index: usize) -> Option<i32> {
        self.u32_at(index).map(|value| value as i32)
    }

    fn to_nul(&self, index: usize) -> &[u8] {
        let rest = self.get(index..).unwrap_or(&[]);
        match rest.iter().position(|byte| *byte == 0) {
            Some(end) => &rest[..end],
            None => rest,
        }
    }
}

/// One record: its two-byte head and every byte the reader consumed after them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Record<'a> {
    /// Offset of the tag byte in the buffer that was parsed.
    pub offset: usize,
    /// The tag byte. Kept raw: framing knows the length rules and nothing about
    /// what a tag means.
    pub tag: u8,
    /// The attribute byte, which for most tags *is* the payload length.
    pub attr: u8,
    /// Everything after `attr` that this record occupies: the payload, plus for a
    /// `'b'` record the whole inline block.
    pub body: &'a [u8],
}

impl<'a> Record<'a> {
    /// Offset just past this record.
    #[must_use]
    pub fn end(&self) -> usize {
        self.offset + 2 + self.body.len()
    }

    /// Total bytes occupied, the two header bytes included.
    #[must_use]
    pub fn size(&self) -> usize {
        2 + self.body.len()
    }

    /// The bytes of this record as they appear on disk.
    #[must_use]
    pub fn encoded(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.size());
        out.push(self.tag);
        out.push(self.attr);
        out.extend_from_slice(self.body);
        out
    }

    // --- field readers ----------------------------------------------------
    //
    // All multi-byte integers are big-endian: `FUN_100043a0` reads a 16-bit value
    // as `b[i] << 8 | b[i + 1]` (`dispatcher:254`, `dispatcher:864`) and
    // `FUN_100043c0` reads 32 bits the same way.
    //
    // They are checked and return `None` rather than panicking: a truncated record
    // is a fact about a file, not a bug in the reader.

    /// `body[index]`.
    #[must_use]
    pub fn u8(&self, index: usize) -> Option<u8> {
        self.body.byte(index)
    }

    /// A big-endian `u16` at `body[index..index + 2]`.
    #[must_use]
    pub fn u16(&self, index: usize) -> Option<u16> {
        self.body.u16_at(index)
    }

    /// A big-endian signed `i16`, the plug-in's `(short)` reads.
    #[must_use]
    pub fn s16(&self, index: usize) -> Option<i16> {
        self.body.s16_at(index)
    }

    /// A big-endian `u32` at `body[index..index + 4]`.
    #[must_use]
    pub fn u32(&self, index: usize) -> Option<u32> {
        self.body.u32_at(index)
    }

    /// A big-endian signed `i32`, which is how the plug-in stores angles and
    /// deltas.
    #[must_use]
    pub fn s32(&self, index: usize) -> Option<i32> {
        self.body.s32_at(index)
    }

    /// `body` from `index` to the first `0x00`, or to the end.
    ///
    /// Returned undecoded. The plug-in stores Shift-JIS bytes and hands them
    /// straight to GDI; a reader that decoded here could not write the file back
    /// byte-exactly.
    #[must_use]
    pub fn bytes(&self, index: usize) -> &'a [u8] {
        self.body.to_nul(index)
    }

    /// The same slice, named for the C-string records (`'J'`, `'S'`, `'O'`).
    #[must_use]
    pub fn cstr(&self, index: usize) -> &'a [u8] {
        self.bytes(index)
    }
}

impl core::fmt::Debug for Record<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "Record {{ {c} attr=0x{:02x} size={} at 0x{:x} }}",
            self.attr,
            self.size(),
            self.offset,
            c = char::from(self.tag)
        )
    }
}

/// Whether a walk stopped at the terminator or ran out of file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// A `0xff` tag closed the stream (`dispatcher:1063-1064`).
    End,
    /// Nothing set it: the walk returned before a terminator, which cannot happen
    /// through [`iter_records`] but is the state of a hand-built `Stream`.
    Unterminated,
}

impl Status {
    /// The name the Python oracle and the golden files use.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::End => "end",
            Self::Unterminated => "unterminated",
        }
    }
}

/// Everything a walk over the record area found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Walk<'a> {
    /// The records, in stream order.
    pub records: Vec<Record<'a>>,
    /// How the walk stopped.
    pub status: Status,
    /// Offset just past the terminator: what the plug-in consumed.
    pub end: usize,
    /// Offsets of the bytes dropped by `0x00` resynchronisation.
    pub resyncs: Vec<usize>,
}

impl Default for Walk<'_> {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            status: Status::Unterminated,
            end: 0,
            resyncs: Vec::new(),
        }
    }
}

/// A tokenized EVA stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream<'a> {
    /// The `'#'` header it started from.
    pub header: Header<'a>,
    /// The record area.
    pub walk: Walk<'a>,
}

impl<'a> Stream<'a> {
    /// Records, in stream order.
    #[must_use]
    pub fn records(&self) -> &[Record<'a>] {
        &self.walk.records
    }

    /// How the walk stopped.
    #[must_use]
    pub fn status(&self) -> Status {
        self.walk.status
    }

    /// Offset just past the terminator.
    #[must_use]
    pub fn end(&self) -> usize {
        self.walk.end
    }

    /// Offsets where a `0x00` byte was dropped to resynchronise.
    #[must_use]
    pub fn resyncs(&self) -> &[usize] {
        &self.walk.resyncs
    }

    /// The `'V'` format level, or `None` for a stream that never set one.
    ///
    /// The plug-in stores the `'V'` payload verbatim at `doc+0x16c` and only
    /// rejects a level whose high byte exceeds `0x100` (`dispatcher:863-867`), so
    /// `0x0110` is legal. Use [`Level::is_supported`] to apply the plug-in's
    /// judgement.
    #[must_use]
    pub fn level(&self) -> Option<Level> {
        self.find(TAG_VERSION)
            .find_map(|record| record.u16(0).map(Level))
    }

    /// Every record with this tag, in stream order.
    pub fn find(&self, tag: u8) -> impl Iterator<Item = &Record<'a>> {
        self.walk.records.iter().filter(move |r| r.tag == tag)
    }

    /// Bytes of the buffer the walk did not reach: non-zero exactly when the
    /// writer appended something after the terminator.
    #[must_use]
    pub fn trailing(&self, file_size: usize) -> usize {
        file_size.saturating_sub(self.walk.end)
    }
}

/// Walks records exactly as the plug-in's reader does.
///
/// `offset` is normally [`Header::first_record_offset`]. The function borrows the
/// whole buffer, not just the region it walks, so a caller may hand it a slice of
/// a larger container - which matters because a `'b'` record can embed a whole
/// `.eva` file, and reading it means calling this again on a sub-slice.
///
/// # Errors
///
/// [`Error::TagTruncated`], [`Error::PayloadTruncated`],
/// [`Error::BadEmbeddedMagic`] or [`Error::EmbeddedTruncated`] as soon as the
/// stream stops making sense; nothing already walked is returned with the error,
/// mirroring the plug-in, which abandons the read on a short `ReadFile`.
pub fn iter_records(data: &[u8], offset: usize) -> Result<Walk<'_>, Error> {
    let mut walk = Walk {
        end: offset,
        ..Walk::default()
    };
    let mut cursor = offset;
    loop {
        if cursor + 1 >= data.len() {
            return Err(Error::TagTruncated { offset: cursor });
        }
        let start = cursor;
        let tag = data[cursor];
        if tag == TAG_END {
            // The tag and its attribute byte were both read before the switch, so
            // a clean file ends exactly here.
            walk.status = Status::End;
            walk.end = cursor + 2;
            return Ok(walk);
        }
        if tag == TAG_RESYNC {
            // `dispatcher:77-88`: `window[0] = window[1]`, then one byte refills
            // the window - one byte dropped, the stream realigns one byte later.
            walk.resyncs.push(cursor);
            cursor += 1;
            continue;
        }
        let attr = data[cursor + 1];
        let length = payload_length(tag, attr);
        let body = if tag >= LOWERCASE {
            // The handler consumes only the attribute byte, except where `'b'`
            // carries an inline resource (`dispatcher:118-153`).
            let mut consumed = 2;
            if tag == TAG_BINARY {
                let block = data
                    .get(cursor + 2..cursor + 10)
                    .ok_or(Error::EmbeddedTruncated { offset: start })?;
                if block[..4] != EMBEDDED_MAGIC {
                    return Err(Error::BadEmbeddedMagic { offset: start });
                }
                let size = u32::from_be_bytes([block[4], block[5], block[6], block[7]]);
                // Checked, because `size` comes from the file: on a 32-bit target a
                // four-gigabyte blob would wrap the offset instead of failing, and
                // `wasm32-unknown-unknown` is a 32-bit target.
                consumed = usize::try_from(size)
                    .ok()
                    .and_then(|size| 10usize.checked_add(size))
                    .ok_or(Error::EmbeddedTruncated { offset: start })?;
            }
            let body_end = cursor
                .checked_add(consumed)
                .ok_or(Error::EmbeddedTruncated { offset: start })?;
            data.get(cursor + 2..body_end)
                .ok_or(Error::EmbeddedTruncated { offset: start })?
        } else {
            data.get(cursor + 2..cursor + 2 + length)
                .ok_or(Error::PayloadTruncated { offset: start, tag })?
        };
        walk.records.push(Record {
            offset: start,
            tag,
            attr,
            body,
        });
        cursor += 2 + body.len();
    }
}

/// Reads the header and walks the records that follow it.
pub fn parse(data: &[u8]) -> Result<Stream<'_>, Error> {
    let header = parse_header(data)?;
    let walk = iter_records(data, header.first_record_offset())?;
    Ok(Stream { header, walk })
}

/// Reads only the `'#'` header.
///
/// Records start at `name` length + 2; see [`Header`].
pub fn parse_header(data: &[u8]) -> Result<Header<'_>, Error> {
    Header::parse(data)
}
