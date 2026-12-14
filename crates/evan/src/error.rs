// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! Everything that can stop a stream from being tokenized.
//!
//! The variants are the plug-in's own failure modes, not this crate's opinions: a
//! short read and a bad version are distinct statuses in the dispatcher's return
//! value (`-2` and `-6`, `functions/0x10006110.c:1082-1089`), so they are distinct
//! variants here.

use core::fmt;

/// A stream that could not be read as EVA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Fewer than two bytes: there is not even a magic byte and a length.
    ///
    /// The plug-in reports `File not found.[%s]` when the read it wanted fails
    /// (`functions/0x10004a90.c:33-100`).
    HeaderTooShort,
    /// The first byte was not `0x23` `'#'`.
    BadMagic(u8),
    /// The name the header announces is longer than the file.
    HeaderTruncated,
    /// The header name does not begin with `"EVA"`.
    ///
    /// The plug-in compares three bytes with `strncmp` and prints its own string
    /// `not EVA` (`functions/0x10004a90.c:33-100`). The name is carried undecoded:
    /// it is ASCII in every sample, but nothing in the binary requires that.
    NotEva {
        /// The name bytes, exactly as stored.
        name: alloc::vec::Vec<u8>,
    },
    /// Ran out of bytes where a tag and attribute byte were expected.
    TagTruncated {
        /// Offset the two-byte window sat at.
        offset: usize,
    },
    /// A `'b'` record's inline block does not start with `ff ff 'N' 00`.
    ///
    /// Checked byte by byte; a mismatch is a hard error rather than a skip
    /// (`functions/0x10006110.c:124-125,150-152`).
    BadEmbeddedMagic {
        /// Offset of the `'b'` record's tag.
        offset: usize,
    },
    /// An inline block ended inside its own header or body.
    EmbeddedTruncated {
        /// Offset of the `'b'` record's tag.
        offset: usize,
    },
    /// A payload was shorter than `LENGTH(tag, attr)` demanded.
    ///
    /// The plug-in's equivalent is `-2`, produced because `ReadFile` delivered
    /// fewer than the `length + 2` bytes it asked for
    /// (`functions/0x10006110.c:110`, `1082-1089`).
    PayloadTruncated {
        /// Offset of the record's tag.
        offset: usize,
        /// The tag whose length could not be satisfied.
        tag: u8,
    },
}

impl Error {
    /// True for the failures that mean "the file is cut off" rather than "this is
    /// not EVA".
    ///
    /// Worth exposing because a player may keep the records it already has after a
    /// truncation, while a bad magic byte means the file is the wrong format.
    #[must_use]
    pub fn is_truncation(&self) -> bool {
        matches!(
            self,
            Self::HeaderTooShort
                | Self::HeaderTruncated
                | Self::TagTruncated { .. }
                | Self::EmbeddedTruncated { .. }
                | Self::PayloadTruncated { .. }
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HeaderTooShort => f.write_str("file is shorter than the EVA header"),
            Self::BadMagic(byte) => {
                write!(f, "bad magic 0x{byte:02x}, expected 0x23 ('#')")
            }
            Self::HeaderTruncated => f.write_str("header truncated"),
            Self::NotEva { name } => write!(f, "not EVA: header name is {}", hex(name)),
            Self::TagTruncated { offset } => {
                write!(f, "truncated while reading a tag at 0x{offset:x}")
            }
            Self::BadEmbeddedMagic { offset } => {
                write!(f, "embedded resource magic mismatch at 0x{offset:x}")
            }
            Self::EmbeddedTruncated { offset } => {
                write!(f, "truncated embedded blob at 0x{offset:x}")
            }
            Self::PayloadTruncated { offset, tag } => {
                write!(f, "truncated payload for {} at 0x{offset:x}", Tag(*tag))
            }
        }
    }
}

// `core::error::Error` is the same trait `std` re-exports, so one impl serves a
// `no_std` consumer and a `?` in a `fn main() -> anyhow::Result<_>`.
impl core::error::Error for Error {}

/// A tag byte the way the documentation writes one: `'V'` when it is a letter,
/// hex when it is not.
pub(crate) struct Tag(pub u8);

impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let byte = self.0;
        match char::from(byte) {
            c if c.is_ascii_graphic() => write!(f, "'{c}'"),
            _ => write!(f, "0x{byte:02x}"),
        }
    }
}

/// Space-separated hex, used so an undecodable name still shows in a message.
fn hex(bytes: &[u8]) -> alloc::string::String {
    use alloc::fmt::Write as _;
    let mut out = alloc::string::String::with_capacity(bytes.len() * 3);
    for byte in bytes {
        if !out.is_empty() {
            out.push(' ');
        }
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}
