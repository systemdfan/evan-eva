// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! Writing a stream back out.
//!
//! Two jobs, and they are different. A reader that wants to change as little as
//! possible - an editor adding one object, a tool repairing a truncated file -
//! copies records it did not understand byte for byte; that is
//! [`Writer::push_record`], and [`crate::framing::Record::encoded`] is why it is
//! exact. A writer that *invents* a file, or rewrites one record's fields, goes
//! through [`Writer::push_body`], which turns a [`Body`] back into bytes.
//!
//! ```
//! use evan_format::{parse, Writer};
//!
//! let data = b"#\x0aEVA-Sharp V\x02\x01\x10P\x00d\xff\xff";
//! let stream = parse(data).expect("a three-record stream");
//! let mut writer = Writer::from_header(&stream.header);
//! for record in stream.records() {
//!     writer.push_record(record);
//! }
//! assert_eq!(writer.finish(), data.to_vec());
//! ```
//!
//! # The invariant, and why nothing checks it
//!
//! For the file to be readable, `body.len()` must equal
//! [`payload_length`](crate::framing::payload_length)`(tag, attr)` - and for a `'b'`
//! record, the inline size must equal the blob's length. Nothing in here refuses a
//! record that breaks it, because the plug-in does not either: it reads what the
//! length byte claims and walks into the following record, which is the behaviour
//! `docs/format/framing.md` describes rather than a licence to produce it.
//! `tests/typed.rs` checks the invariant holds for everything the writer produces
//! from real files, which is the place a mistake could actually be made.

use alloc::vec::Vec;

use crate::body::Body;
use crate::framing::{Header, Record, TAG_END, TAG_RESYNC};

/// The two bytes every well-formed file ends with.
///
/// All 14 corpus files end `ff ff` (`python tools/terminator_stats.py` prints the
/// pair per file). The second byte is the terminator's attribute, which the
/// dispatcher reads into a register it then never uses
/// (`functions/0x10006110.c:1063-1064`), so any value is accepted on reading -
/// including the `0x00` that the shipped test helper and 9VAe sometimes emit.
pub const TERMINATOR: [u8; 2] = [TAG_END, TAG_END];

/// The producer name a writer puts in a header it invents.
///
/// Ten bytes, like the corpus' `"EVA-Sharp "`; the plug-in only requires the first
/// three to be `"EVA"` (`functions/0x10004a90.c:33-100`).
pub const DEFAULT_NAME: &[u8] = b"EVA evan  ";

/// Builds the bytes of an EVA stream.
#[derive(Debug, Clone)]
pub struct Writer {
    out: Vec<u8>,
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

impl Writer {
    /// A new stream whose header names [`DEFAULT_NAME`] as the producer.
    #[must_use]
    pub fn new() -> Self {
        Self::with_name(DEFAULT_NAME).expect("DEFAULT_NAME is a valid header name")
    }

    /// A new stream whose header names `name` as the producer.
    ///
    /// `None` if the name cannot go in a header: it has to start with `"EVA"`,
    /// because that is what the plug-in's three-byte `strncmp` looks for
    /// (`functions/0x10004a90.c:33-100`), and fit in the header's one length byte.
    pub fn with_name(name: &[u8]) -> Option<Self> {
        if !name.starts_with(crate::framing::NAME_PREFIX) || name.len() > u8::MAX as usize {
            return None;
        }
        let mut out = Vec::with_capacity(name.len() + 2);
        out.push(crate::framing::MAGIC);
        out.push(name.len() as u8);
        out.extend_from_slice(name);
        Some(Self { out })
    }

    /// A stream that will reproduce `header`'s bytes.
    ///
    /// The way to rewrite a file's records without also rewriting who wrote it. A
    /// header built by hand with a name too long for a length byte gets
    /// [`DEFAULT_NAME`] instead of a header whose length byte contradicts its own
    /// bytes; a header from [`Header::parse`] always fits, because its name came
    /// from a length byte.
    #[must_use]
    pub fn from_header(header: &Header<'_>) -> Self {
        Self::with_name(header.name).unwrap_or_default()
    }

    /// Appends a record from its parts.
    pub fn push(&mut self, tag: u8, attr: u8, body: &[u8]) -> &mut Self {
        self.out.push(tag);
        self.out.push(attr);
        self.out.extend_from_slice(body);
        self
    }

    /// Appends a record that was read from a file, byte for byte.
    pub fn push_record(&mut self, record: &Record<'_>) -> &mut Self {
        self.push(record.tag, record.attr, record.body)
    }

    /// Appends a record whose payload comes from typed fields.
    pub fn push_body(&mut self, tag: u8, attr: u8, body: &Body<'_>) -> &mut Self {
        self.push(tag, attr, &body.encode())
    }

    /// Appends raw bytes between records.
    ///
    /// The only bytes the plug-in tolerates there are `0x00`, which it drops one at
    /// a time to resynchronise (`functions/0x10006110.c:77-88`); everything else
    /// between records would be read as a tag. A writer restoring a file's padding
    /// uses this; a writer making a new file does not need it.
    pub fn push_resync_padding(&mut self, count: usize) -> &mut Self {
        self.out.resize(self.out.len() + count, TAG_RESYNC);
        self
    }

    /// Appends the terminator and returns the file.
    pub fn finish(self) -> Vec<u8> {
        let mut out = self.out;
        out.extend_from_slice(&TERMINATOR);
        out
    }

    /// The bytes written so far, without the terminator.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.out
    }

    /// How many bytes written so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.out.len()
    }

    /// Whether nothing has been written yet, not even a header.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }
}

/// Rebuilds a whole file from a stream that was read from one.
///
/// Bytes the walk did not reach - anything past the terminator, which a reader
/// reports with [`crate::framing::Stream::trailing`] - are *not* carried over: a
/// file with trailing bytes is not a file with extra records, and deciding what to
/// do with them is the caller's.
#[must_use]
pub fn encode_stream(stream: &crate::framing::Stream<'_>) -> Vec<u8> {
    let mut writer = Writer::from_header(&stream.header);
    for record in stream.records() {
        writer.push_record(record);
    }
    writer.finish()
}
