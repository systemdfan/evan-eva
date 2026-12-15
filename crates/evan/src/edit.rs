// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! Changing a file in place, and leaving every other byte alone.
//!
//! [`crate::Writer`] answers "build me a stream"; this module answers the editor's question, which
//! is different: *this* record changes, and nothing else in this file may. It is answered on the
//! bytes rather than by rebuilding - the header is copied, the padding between records is copied,
//! every record the change does not name is copied from the original at its own offset, the
//! terminator pair is copied as it was written, and anything past the terminator is copied too. So
//! "everything else is identical" is how the function is built rather than a property it hopes for,
//! and [`crate::write::encode_stream`]'s rule that trailing bytes are not carried over is *not*
//! followed here on purpose: a file with a trailer is somebody's file, and an editor that quietly
//! dropped it would be a file shorter than the one it was given.
//!
//! ```
//! use evan_format::edit::{apply, Change};
//!
//! // `# 0a "EVA-Sharp "` then 'V' with 2 bytes at 12, 'I' with 4 at 16, and the terminator at 22.
//! let data = b"#\x0aEVA-Sharp V\x02\x01\x10I\x04\x01\x40\x00\xf0\xff\xff";
//! let out = apply(
//!     data,
//!     &[Change::InsertAfter {
//!         at: 12,
//!         tag: b'X',
//!         attr: 11,
//!         body: &[0x01, 0x40, 0x00, 0xf0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
//!     }],
//! )
//! .expect("a style record after the level record");
//!
//! // 'X' costs two bytes of tag and attribute plus its eleven bytes, and it lands after 'V' rather
//! // than inside it: the 16 bytes in front of the splice did not move, and the 8 behind it did not
//! // move either - they only shifted.
//! assert_eq!(out.len(), data.len() + 13);
//! assert_eq!(&out[..16], &data[..16]);
//! assert_eq!(&out[16..18], &[b'X', 11]);
//! assert_eq!(&out[29..], &data[16..]);
//! ```
//!
//! # Why the offset, and not the object
//!
//! Every change names a byte offset, and the offset it names has to be one the walk stopped at:
//! [`apply`] refuses an offset in the middle of a payload instead of splicing there, because a
//! record boundary is the only place a change can be *local* - anywhere else it is a different
//! record with a different length, and the file after the splice means something else. That is the
//! same reason [`Record::encoded`](crate::framing::Record::encoded) is exact for a record read from
//! a file: the plug-in's own framing is `tag attr payload` with the length from the table
//! (`docs/format/framing.md`), so a record is the smallest unit a file has.
//!
//! A caller who thinks in objects rather than offsets has a way to ask: every
//! [`Object`](crate::scene::Object) carries the `offset` of the record that created it, and
//! `evan dump` prints the same numbers, so the two ways of naming a place are the same list.
//!
//! # What is not checked, and why that is the right way round
//!
//! The bytes being written are checked against the framing table - a body whose length is not what
//! `LENGTH(tag, attr)` says, a `'b'` body whose inline size disagrees with the bytes after it - and
//! the finished file is walked again: it must parse, and it must have the number of records the
//! change asked for. What is *not* checked is whether the result is a good animation. A file whose
//! pages name no frame is a legal file, and `evan check` is the verb that says so; guessing here
//! would mean a repair tool could not write the intermediate state a repair is made of.
//!
//! One limit is worth knowing before an undo stack is built on this. Insert-then-remove is always
//! the identity, and remove-then-insert is the identity for every record except a file's *first*
//! one: once it is gone there is no earlier record to name, so the record comes back after what is
//! now the first record rather than before it. The result is a legal file - [`apply`] checks that,
//! and only that - with the two records the other way round. `crates/evan/tests/edit.rs` pins it.
//! A repair tool that drops a leading `'V'` record therefore wants the bytes it removed kept
//! alongside the patch, which is what an undo stack does anyway.
//!
//! # Undo is a second patch
//!
//! [`invert`] turns a patch back into the patch that takes the result off again, which is what
//! lets an editor show, log or send an undo instead of keeping a copy of every file it touched.
//! Two shapes have no undo, and both are the same reason: the format's only way to put a record
//! back is *after a record that is in the file now*, and one change may name one record once. A
//! file's first record has nothing in front of it to name, and two records removed one after the
//! other both want the same record behind them. Everything else undoes exactly, including a
//! removal that shifts every offset behind it - which is the part worth testing rather than
//! reasoning about, so the sweeps in `crates/evan/tests/edit.rs` run the round trip over every
//! record of all fourteen files.
//!
//! # A splice does not renumber
//!
//! A record that copies an object names its source by 1-based position in a type list
//! (`'F' 's' 'U' 'u' 'R'`: `functions/0x10004020.c:26-38`, `functions/0x10006110.c:773-790`), and
//! an insertion that creates an object shifts every one of those numbers after it. Rewriting them
//! would mean deciding what the dispatcher counts, which for a `'D`' tail is still open work
//! ([`Needs::CommandMeaning`](crate::scene::Needs)), so this module splices and says so. Deciding
//! whether the file's own numbers still describe the picture they meant is a scene-level question,
//! and it belongs above this one.
//!
//! [`spec`] is the same list of changes as text - one line each, read identically by a person at a
//! keyboard and by a host that has no file system - and [`spec::render`] writes the canonical
//! spelling back, so a report can show what was applied rather than what was typed.

pub mod spec;

use alloc::vec;
use alloc::vec::Vec;

use crate::error::Error;
use crate::framing::{payload_length, Record, Stream, EMBEDDED_MAGIC, LOWERCASE, TAG_BINARY};

/// One change to one record's place in a file.
///
/// Each variant names the offset of a record the walk reached. One change may *write* that record -
/// `Remove` or `Replace` - and one may add a record behind it, and those two together are the same
/// act twice described: an object record with a style record after it is how EVA spells "and this
/// one is red", so a patch that does both at once is the format's own idiom rather than a corner
/// case. Refused is a pair that the order of the lines would have to settle: two changes that both
/// write the record, two that both follow it, and a `Remove` beside an `InsertAfter`, because a
/// record that is gone is not a record to hang a new one behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change<'a> {
    /// Puts a new record between the one at `at` and whatever followed it.
    ///
    /// This is the idiom the format itself uses for a change: nothing in EVA says "object 4 is now
    /// red", a file says "`'X` at this point in the stream", and every later object of that kind
    /// inherits it (`docs/records-objects.md`). Inserting is therefore the editor's real primitive,
    /// and it is why `at` is *after* rather than *before* - a record that styles an object goes
    /// after the one that made it.
    InsertAfter {
        /// The offset of the record this one follows.
        at: usize,
        /// The new record's tag byte.
        tag: u8,
        /// The new record's attribute byte, which is the payload length for most tags.
        attr: u8,
        /// The new record's payload, without the two bytes in front of it.
        body: &'a [u8],
    },
    /// Writes a different record where the one at `at` was.
    ///
    /// The replacement may be a different tag with a different length, in which case everything
    /// after it moves by the difference - which is the only way the bytes after the change are
    /// allowed to move at all.
    Replace {
        /// The offset of the record being written over.
        at: usize,
        /// The new tag byte.
        tag: u8,
        /// The new attribute byte.
        attr: u8,
        /// The new payload.
        body: &'a [u8],
    },
    /// Takes the record at `at` out of the file.
    ///
    /// What follows it moves back by its length. The terminator is not a record, so it is not what
    /// this removes: a file whose last record is removed ends at the terminator that was already
    /// after it.
    Remove {
        /// The offset of the record being taken out.
        at: usize,
    },
}

impl Change<'_> {
    /// The offset this change names, which is a record the walk reached.
    #[must_use]
    pub fn offset(&self) -> usize {
        match self {
            Change::InsertAfter { at, .. } | Change::Replace { at, .. } | Change::Remove { at } => {
                *at
            }
        }
    }

    /// Whether the change is the one that *adds* a record, which is the one with no record to
    /// remove and so the only one that makes the file longer on its own.
    #[must_use]
    pub fn adds(&self) -> bool {
        matches!(self, Change::InsertAfter { .. })
    }
}

/// Why a change was not applied.
///
/// Every variant names an offset or a tag, because the useful thing to say about a refused edit is
/// where and what, not that it was bad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The file was not read to its terminator, so there is no record list to change.
    ///
    /// This is the framing's own error, unchanged: a file that could not be walked is not a file a
    /// patch can be reasoned about, and the reason it stopped is the caller's next question.
    Format(Error),
    /// The offset named is not where a record starts.
    ///
    /// The message this becomes should say what the offsets *are*, which is why the file's own
    /// record count and first record offset are here: a caller who typed `0x10` for a file whose
    /// first record is at `0x0c` learns more from two numbers than from a refusal.
    ///
    /// Three kinds of offset land here: one inside a payload, one on a `0x00` the walk dropped, and
    /// the terminator itself. The last one is the refusal an editor most often hits - a file's end
    /// is not one of its records, and closing a file needs no change to it.
    NotARecord {
        /// What was named.
        offset: usize,
        /// Where the first record begins, which is what `'#'`'s length byte decides.
        records_from: usize,
        /// How many records the walk reached.
        records: usize,
    },
    /// Two changes asked for the same thing at one record.
    ///
    /// One change may write a record and one may add a record after it; what is refused is the pair
    /// that only the order of the lines could settle - two that write it, two that follow it, or a
    /// record both removed and followed. A patch whose line order matters is not the patch
    /// `docs/format/editing.md` describes.
    Overlap {
        /// The offset both of them named.
        offset: usize,
    },
    /// The payload is not the length the framing table says it is.
    ///
    /// For most tags `LENGTH` is the attribute byte, for `'L'` it is the attribute times four plus
    /// the link word, for `'F' 'G' 'U' 'P' 'R' 'X'` it is fixed, and for a tag at or above `'a'`
    /// there is no payload at all (`dispatcher:92-107`). A body that disagrees with its own table
    /// row would leave the walk reading the next record from the middle of this one.
    WrongLength {
        /// The tag whose row was consulted.
        tag: u8,
        /// The attribute whose row was consulted.
        attr: u8,
        /// What the table said.
        expected: usize,
        /// What was handed over.
        found: usize,
    },
    /// A `'b'` payload's inline header does not describe its own bytes.
    ///
    /// `'b'` is the one tag whose length is not in the table: the walk reads `ff ff 'N' 00` and a
    /// big-endian size, and the payload runs from the marker through exactly `size` bytes after it
    /// (`dispatcher:118-153`). A payload that is longer or shorter than its own claim walks back as a
    /// different record - the one the walk would reach is decided by the number in the header, not by
    /// the bytes beside it - so both readings are reported, and `claimed` is a `u64` so that a
    /// four-gigabyte size can be shown as the number it is instead of as a truncation.
    WrongEmbeddedSize {
        /// The size the eight header bytes claimed.
        claimed: u64,
        /// The bytes that were actually there after them.
        found: usize,
    },
    /// A `'b'` payload does not begin with the inline marker.
    ///
    /// A body too short to hold a marker and a size is refused as [`EditError::WrongEmbeddedSize`]
    /// instead, which is the order the walk itself reads them in.
    NotEmbedded {
        /// The first four bytes that were there instead.
        found: [u8; 4],
    },
    /// The finished file did not walk.
    ///
    /// Nothing normal reaches this arm: the checks above are what makes a patch well-formed. It
    /// exists because the length table is not the whole story - a `'b'` size big enough to swallow
    /// the terminator passes every check a length can make - and a patch tool that promised minimal
    /// bytes and delivered an unreadable file would be worse than one that refused.
    Framing {
        /// What the walk said about the result.
        cause: Error,
    },
    /// The finished file walked, but to a different number of records than was asked for.
    ///
    /// The same reason as above, and a different fact: a file can walk perfectly well and still not
    /// be the file the change described, and reporting that as "does not walk" would send the
    /// caller to look for a framing bug that is not there.
    WrongRecords {
        /// How many records the changes should have left behind.
        expected: usize,
        /// How many the walk of the result reached.
        found: usize,
    },
}

impl core::fmt::Display for EditError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            EditError::Format(cause) => {
                write!(out, "the file has no record list to change: {cause}")
            }
            EditError::NotARecord {
                offset,
                records_from,
                records,
            } => write!(
                out,
                "0x{offset:08x} is not a record: records begin at 0x{records_from:08x} and there \
                 are {records} of them"
            ),
            EditError::Overlap { offset } => write!(
                out,
                "0x{offset:08x} has two changes writing it, two adding a record after it, or a \
                 record removed and another added behind it"
            ),
            EditError::WrongLength {
                tag,
                attr,
                expected,
                found,
            } => write!(
                out,
                "a {:?} record with attribute {attr} carries {expected} payload byte(s), not \
                 {found}",
                char::from(*tag)
            ),
            EditError::WrongEmbeddedSize { claimed, found } => write!(
                out,
                "a 'b' inline header claims {claimed} byte(s) and there are {found}"
            ),
            EditError::NotEmbedded { found } => write!(
                out,
                "a 'b' payload begins {:02x} {:02x} {:02x} {:02x}, not ff ff 4e 00",
                found[0], found[1], found[2], found[3]
            ),
            EditError::Framing { cause } => {
                write!(out, "the changed file does not walk: {cause}")
            }
            EditError::WrongRecords { expected, found } => write!(
                out,
                "the changed file has {found} record(s), which is not the {expected} the changes \
                 asked for"
            ),
        }
    }
}

/// The core's own error, for a caller that matches on errors rather than showing them.
impl From<Error> for EditError {
    fn from(cause: Error) -> Self {
        EditError::Format(cause)
    }
}

/// Why a patch has no undo, or why the undo it has cannot be applied.
///
/// The two variants that are not [`UndoError::Patch`] are the two shapes of patch this format
/// cannot turn back into what it was, and they are named apart because the answers a caller gives
/// are different: an editor that meets [`UndoError::FirstRecord`] keeps the bytes it read, which is
/// the undo that never fails, and one that meets [`UndoError::AdjacentRemovals`] can offer the
/// removals one at a time and say which of them it cannot take back together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoError {
    /// The patch itself was refused, so there is no changed file for an undo to name offsets in.
    Patch(EditError),
    /// The patch removed the file's first record, and nothing is left in front of it to name.
    FirstRecord {
        /// The record that went away, in the file before the patch.
        offset: usize,
    },
    /// The patch removed two records that followed one another.
    ///
    /// Both copies would have to come back after the same surviving record, and [`apply`] refuses
    /// one offset named twice - not out of caution, but because it would then have to read the
    /// patch's own lines in order to know which copy went first, and a patch whose line order
    /// matters is not the patch `docs/format/editing.md` describes.
    AdjacentRemovals {
        /// The later of the two removed records, in the file before the patch.
        offset: usize,
        /// The record both copies would name, the last one before them that the patch left alone.
        after: usize,
    },
    /// The undo named a byte that the changed file's own walk does not stop at.
    ///
    /// [`invert`] works this out from the original bytes and the copy order [`apply`] uses, and the
    /// two agree because a record's length is fixed by its tag and attribute. When they do not
    /// agree, the file is telling this module something the framing notes do not have yet, and the
    /// honest answer is to refuse rather than to hand back a patch that fails later.
    NotInChangedFile {
        /// The offset the undo named.
        offset: usize,
        /// The records the changed file walked to.
        records: usize,
    },
}

impl core::fmt::Display for UndoError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            // The kernel's sentence, unchanged: a refused patch is refused for the same reason
            // whoever asks about it later would hear it.
            Self::Patch(cause) => cause.fmt(out),
            Self::FirstRecord { offset } => write!(
                out,
                "0x{offset:08x} is the file's first record, and a record comes back after the one \
                 in front of it"
            ),
            Self::AdjacentRemovals { offset, after } => write!(
                out,
                "0x{offset:08x} and the record before it were both removed, and both would come \
                 back after 0x{after:08x}, which one change can name once"
            ),
            Self::NotInChangedFile { offset, records } => write!(
                out,
                "0x{offset:08x} is not a record of the changed file, which walked to {records} of \
                 them"
            ),
        }
    }
}

/// Whether a record with this tag names its source by 1-based position in a type list.
///
/// The five are the copy records. `'F'` takes the position from its payload and `'s'` from its
/// attribute (`functions/0x10006110.c:343-358`, `:987-1001`), `'U'` and `'u'` do the same for text
/// objects (`:847-862`, `:1036-1049`), and `'R'` is the translated copy, whose two index slots
/// change which one is the position across the `0x010f` level line (`:773-790`). A position is a
/// *count* of the objects of that kind that came before (`functions/0x10004020.c:26-38`), so an
/// insertion that creates an object upstream of one of these makes the number it holds mean a
/// different object.
///
/// That is why this module splices and does not renumber, and why a report counts how many of them
/// sit downstream of a patch's insertion instead of letting the question go unasked.
#[must_use]
pub const fn copies_by_position(tag: u8) -> bool {
    matches!(tag, b'F' | b's' | b'U' | b'u' | b'R')
}

/// The record the walk reached at `offset`, if it reached one.
///
/// Exposed for the caller that wants to say what a change will overwrite before making it - which
/// is the difference between a tool that prints `0x00000016` and one that prints `0x00000016 'L'
/// with 2 points`.
#[must_use]
pub fn record_at<'s, 'a>(stream: &'s Stream<'a>, offset: usize) -> Option<&'s Record<'a>> {
    stream
        .records()
        .iter()
        .find(|record| record.offset == offset)
}

/// Changes the records a file names and copies every other byte.
///
/// `changes` may name any number of records in any order; each names one at most. The result is
/// given back whole, because the whole file is what a caller writes to disk or hands to
/// [`crate::parse`] again, and this function does not touch a path.
///
/// # Errors
///
/// [`EditError::Format`] when the file has no record list to change; [`EditError::NotARecord`],
/// [`EditError::Overlap`] or one of the two length errors when a change is not a change this format
/// can hold; [`EditError::Framing`] when the finished file does not walk or
/// [`EditError::WrongRecords`] when it walks to a different number of records than was asked for.
///
/// # Examples
///
/// Writing a different size over the one a file declared, and leaving the rest alone:
///
/// ```
/// use evan_format::edit::{apply, Change};
///
/// // `# 0a "EVA-Sharp "` then 'V' at 12, 'I' 320x240 at 16, and the terminator at 22.
/// let data = b"#\x0aEVA-Sharp V\x02\x01\x10I\x04\x01\x40\x00\xf0\xff\xff";
/// let out = apply(
///     data,
///     &[Change::Replace {
///         at: 16,
///         tag: b'I',
///         attr: 4,
///         body: &[0x00, 0xf0, 0x01, 0x40], // 240x320 instead
///     }],
/// )
/// .expect("the same number of bytes, a different page");
/// assert_eq!(out.len(), data.len());
/// assert_eq!(&out[..18], &data[..18]);
/// assert_eq!(&out[18..22], &[0x00, 0xf0, 0x01, 0x40]);
/// assert_eq!(&out[22..], &data[22..]);
/// ```
///
/// Taking that record out and putting it back is the identity:
///
/// ```
/// use evan_format::edit::{apply, Change};
///
/// let data = b"#\x0aEVA-Sharp V\x02\x01\x10I\x04\x01\x40\x00\xf0\xff\xff";
/// let had = apply(data, &[Change::Remove { at: 16 }]).expect("the 'I' record goes away");
/// assert_eq!(had, b"#\x0aEVA-Sharp V\x02\x01\x10\xff\xff");
/// let back = apply(
///     &had,
///     &[Change::InsertAfter {
///         at: 12, // 'V' is the record the removed one followed, in a file two records short
///         tag: b'I',
///         attr: 4,
///         body: &[0x01, 0x40, 0x00, 0xf0],
///     }],
/// ).expect("and it comes back");
/// assert_eq!(back, data);
/// ```
///
/// The one record this does not undo is a file's first: once it is gone nothing earlier is left to
/// name, so it comes back after what is now the first record. That is a legal file, and
/// [`apply`] checks only that it is one.
pub fn apply(data: &[u8], changes: &[Change<'_>]) -> Result<Vec<u8>, EditError> {
    let stream = crate::parse(data).map_err(EditError::Format)?;
    check_patch(&stream, changes)?;
    // The walk is over records in offset order, so a patch needs no ordering of its own:
    // `--remove 0x20 --insert-after 0x16` and the other way round are the same patch, because each
    // change is matched where its record is met rather than in the sequence it was typed.
    let mut out = Vec::with_capacity(data.len());
    // The header is copied, not written: its name bytes are the producer's own, and the plug-in
    // only reads the first three of them (functions/0x10004a90.c:33-100).
    out.extend_from_slice(&data[..stream.header.first_record_offset()]);
    let mut cursor = stream.header.first_record_offset();
    for record in stream.records() {
        // Whatever sits between the last record and this one - the 0x00 bytes the walk dropped to
        // resynchronise (dispatcher:77-88) - belongs to the file, so it goes across untouched.
        out.extend_from_slice(&data[cursor..record.offset]);
        cursor = record.end();
        // `check_patch` has already refused an offset that names no record, a record two changes
        // wrote, and a record two changes followed, so there is at most one of each to find here.
        let (write, follows) = at(changes, record.offset);
        match write {
            None => out.extend_from_slice(&data[record.offset..record.end()]),
            // A removal writes nothing. An `InsertAfter` reaching this arm cannot happen - a record
            // that is gone is not a record to insert behind, which is what `check_patch` refuses -
            // and is written rather than left to an `_`, so a future change here has to look at it.
            Some(Change::Remove { .. } | Change::InsertAfter { .. }) => {}
            Some(Change::Replace {
                tag,
                attr,
                body,
                at: _,
            }) => {
                check_body(*tag, *attr, body)?;
                out.push(*tag);
                out.push(*attr);
                out.extend_from_slice(body);
            }
        }
        if let Some(Change::InsertAfter {
            at: _,
            tag,
            attr,
            body,
        }) = follows
        {
            // The record being followed is written first, so the new one lands after it and the
            // terminator can never be what the insertion pushed aside.
            check_body(*tag, *attr, body)?;
            out.push(*tag);
            out.push(*attr);
            out.extend_from_slice(body);
        }
    }
    // The terminator as it was written - which the corpus spells `ff ff`, and 9VAe sometimes
    // spells `ff 00`, and both read (`terminator_stats.py`) - plus anything past it.
    out.extend_from_slice(&data[cursor..]);

    // What the walk of the result has to reach: the records that were there, plus the ones added,
    // minus the ones removed. `Replace` is on neither side - it writes different bytes over a
    // record and leaves its place in the list alone - and leaving that out would refuse every
    // replacement as a wrong record count.
    let expected = stream.records().len() + changes.iter().filter(|change| change.adds()).count()
        - changes
            .iter()
            .filter(|change| matches!(change, Change::Remove { .. }))
            .count();
    let got = crate::parse(&out).map_err(|cause| EditError::Framing { cause })?;
    if got.records().len() != expected {
        return Err(EditError::WrongRecords {
            expected,
            found: got.records().len(),
        });
    }
    Ok(out)
}

/// Refuses a patch before a single byte is written, on the two grounds that make it not a patch.
///
/// Both checks run first rather than being noticed later by matching no record: a patch that names
/// a byte in the middle of a payload would otherwise be applied as the empty patch, and the caller
/// would get back the file they sent with no explanation. The terminator is not a record, which is
/// why naming it says [`EditError::NotARecord`] - a file's end is not one of its records, and
/// closing a file needs no change to it.
fn check_patch(stream: &Stream<'_>, changes: &[Change<'_>]) -> Result<(), EditError> {
    for change in changes {
        if record_at(stream, change.offset()).is_none() {
            return Err(EditError::NotARecord {
                offset: change.offset(),
                records_from: stream.header.first_record_offset(),
                records: stream.records().len(),
            });
        }
        // A record may be written once and followed once: an object record with a style record after
        // it is how EVA spells "and this one is red", and it is the shape an undo of "change this
        // record and delete the one behind it" arrives in. What stays refused is the pairs that need
        // the order of the lines to settle - two changes that both write the record, two that both
        // follow it, and a record that is both gone and something to hang a new record behind.
        let named = |other: &Change<'_>| other.offset() == change.offset();
        let writes = changes
            .iter()
            .filter(|other| named(other) && !other.adds())
            .count();
        let follows = changes
            .iter()
            .filter(|other| named(other) && other.adds())
            .count();
        let gone_and_followed = follows == 1
            && changes
                .iter()
                .any(|other| named(other) && matches!(other, Change::Remove { .. }));
        if writes > 1 || follows > 1 || gone_and_followed {
            return Err(EditError::Overlap {
                offset: change.offset(),
            });
        }
    }
    Ok(())
}

/// The patch that takes a changed file back to the bytes it started as.
///
/// `data` is the file *before* the patch and `changes` is the patch that was applied to it, in the
/// same form [`apply`] took. The undo is worked out from those two rather than by diffing the file
/// before against the file after, because a patch that changed one record's length moved every byte
/// behind it and a diff would have to decide which records moved and which were written over. Here
/// nothing has to be decided: [`Change`] already says which record was touched, and the original
/// bytes still hold what was in it.
///
/// The `Vec` that comes back is a patch for the *changed* file, which is where its offsets are
/// counted: a record that the patch only walked past keeps its number only when nothing in front of
/// it changed length, so the loop below copies [`apply`]'s own order - the bytes between two records
/// cross before the record they were in front of - to know where everything landed.
///
/// [`apply`] runs first and its refusal arrives as [`UndoError::Patch`]. That is not caution for its
/// own sake: an undo names places in the file a patch makes, so a patch that never applied has no
/// such file, and the alternative is a patch that fails at the one moment it must not - when
/// somebody is trying to get their file back.
///
/// # Errors
///
/// [`UndoError::Patch`] when the patch itself was refused, [`UndoError::FirstRecord`] or
/// [`UndoError::AdjacentRemovals`] when the patch is a shape the format has no way back from, and
/// [`UndoError::NotInChangedFile`] when the changed file's walk does not meet the offsets the undo
/// needed.
///
/// # Examples
///
/// The undo of a removal is an insertion after the record the removed one followed:
///
/// ```
/// use evan_format::edit::{apply, invert, Change};
///
/// let data = b"#\x0aEVA-Sharp V\x02\x01\x10I\x04\x01\x40\x00\xf0\xff\xff";
/// let patch = [Change::Remove { at: 16 }];
/// let patched = apply(data, &patch).expect("the 'I' record goes away");
///
/// let undo = invert(data, &patch).expect("one record out, one record back");
/// assert_eq!(
///     undo,
///     [Change::InsertAfter {
///         at: 12,
///         tag: b'I',
///         attr: 4,
///         body: &[0x01, 0x40, 0x00, 0xf0],
///     }]
/// );
/// assert_eq!(apply(&patched, &undo).expect("and the file is the file"), data);
/// ```
///
/// A replacement undoes as a replacement at the same offset, because the record it wrote over is
/// still there to name:
///
/// ```
/// use evan_format::edit::{apply, invert, Change};
///
/// let data = b"#\x0aEVA-Sharp V\x02\x01\x10I\x04\x01\x40\x00\xf0\xff\xff";
/// let patch = [Change::Replace {
///     at: 16,
///     tag: b'I',
///     attr: 4,
///     body: &[0x00, 0xf0, 0x01, 0x40],
/// }];
/// let patched = apply(data, &patch).expect("a page the other way round");
/// let undo = invert(data, &patch).expect("and the same number of bytes back");
/// assert_eq!(apply(&patched, &undo).expect("the undo applies"), data);
/// ```
pub fn invert<'a>(data: &'a [u8], changes: &[Change<'_>]) -> Result<Vec<Change<'a>>, UndoError> {
    let patched = apply(data, changes).map_err(UndoError::Patch)?;
    let stream = crate::parse(data).map_err(|cause| UndoError::Patch(EditError::Format(cause)))?;
    let records = stream.records();
    // Which records this patch took out, and where everything lands in the changed file, in the one
    // pass that follows `apply`'s copy order byte for byte: the bytes between two records cross
    // first, a removal writes nothing, a replacement writes its own length, and an insertion writes
    // the record it was told to add right behind the one it was told to follow.
    let mut removed = Vec::with_capacity(records.len());
    let mut lands = vec![0; records.len()];
    let mut added = vec![0; records.len()];
    let mut written = stream.header.first_record_offset();
    let mut cursor = written;
    for (index, record) in records.iter().enumerate() {
        written += record.offset - cursor;
        cursor = record.end();
        lands[index] = written;
        let (write, follows) = at(changes, record.offset);
        removed.push(matches!(write, Some(Change::Remove { .. })));
        match write {
            None => written += record.size(),
            Some(Change::Replace { body, .. }) => written += body.len() + 2,
            // A removal writes no bytes; an insertion's bytes are counted with `added` below.
            Some(Change::Remove { .. } | Change::InsertAfter { .. }) => {}
        }
        if let Some(Change::InsertAfter { body, .. }) = follows {
            added[index] = written;
            written += body.len() + 2;
        }
    }

    let mut undo = Vec::with_capacity(changes.len());
    for (index, record) in records.iter().enumerate() {
        let (write, follows) = at(changes, record.offset);
        // The record is still there, holding different bytes, so the undo names the same place and
        // writes what was in it - and a patch that replaced this record and removed the one behind
        // it lands two changes on this offset, which `apply` takes because one writes and one
        // follows.
        if let Some(Change::Replace { .. }) = write {
            undo.push(Change::Replace {
                at: lands[index],
                tag: record.tag,
                attr: record.attr,
                body: record.body,
            });
        }
        // The record the patch added is one the original file never had, so it is the one thing here
        // found by position rather than by name.
        if follows.is_some() {
            undo.push(Change::Remove { at: added[index] });
        }
        if removed[index] {
            if index == 0 {
                return Err(UndoError::FirstRecord {
                    offset: record.offset,
                });
            }
            if removed[index - 1] {
                // The last record before the run that the patch left alone is the one every copy in
                // the run would name, and one change can write a record once. A run with nothing
                // before it at all is the first-record case wearing a different coat, so it is
                // answered the same way rather than by counting back past the beginning.
                let survivor = (0..index)
                    .rev()
                    .find(|before| !removed[*before])
                    .map(|last| records[last].offset);
                return Err(match survivor {
                    Some(after) => UndoError::AdjacentRemovals {
                        offset: record.offset,
                        after,
                    },
                    None => UndoError::FirstRecord {
                        offset: records[0].offset,
                    },
                });
            }
            undo.push(Change::InsertAfter {
                at: lands[index - 1],
                tag: record.tag,
                attr: record.attr,
                body: record.body,
            });
        }
    }

    // The offsets above were counted, not read, so they are checked against the changed file's own
    // walk before they are handed over. The two should agree because a record's length comes from
    // its tag and attribute and `apply` has already refused any other length; if they do not, the
    // file has a shape this module has not been told about, and the moment to say so is here, while
    // the original bytes are still in hand, and not in an editor half way through an undo.
    let walked =
        crate::parse(&patched).map_err(|cause| UndoError::Patch(EditError::Format(cause)))?;
    for change in &undo {
        if record_at(&walked, change.offset()).is_none() {
            return Err(UndoError::NotInChangedFile {
                offset: change.offset(),
                records: walked.records().len(),
            });
        }
    }
    Ok(undo)
}

/// The two changes a patch writes for the record at `offset`: at most one that changes the record,
/// and at most one that adds a record behind it.
///
/// A patch is a set, not a sequence, and [`check_patch`] is what makes the pair enough: it has
/// already refused an offset no record was met at, a record two changes wrote, and a record two
/// changes followed.
fn at<'c, 'b>(
    changes: &'c [Change<'b>],
    offset: usize,
) -> (Option<&'c Change<'b>>, Option<&'c Change<'b>>) {
    let mut write = None;
    let mut follows = None;
    for change in changes.iter().filter(|change| change.offset() == offset) {
        if change.adds() {
            follows = Some(change);
        } else {
            write = Some(change);
        }
    }
    (write, follows)
}

/// Whether a payload is the length its own tag and attribute promise.
///
/// The check is the walk's own rule read from the other side (`dispatcher:74-153`): the table
/// first, and for `'b'` the inline header, which is the one length the table does not know.
fn check_body(tag: u8, attr: u8, body: &[u8]) -> Result<(), EditError> {
    if tag >= LOWERCASE {
        if tag != TAG_BINARY {
            return if body.is_empty() {
                Ok(())
            } else {
                Err(EditError::WrongLength {
                    tag,
                    attr,
                    expected: 0,
                    found: body.len(),
                })
            };
        }
        let Some(header) = body.get(..8) else {
            return Err(EditError::WrongEmbeddedSize {
                claimed: 0,
                found: body.len(),
            });
        };
        if header[..4] != EMBEDDED_MAGIC {
            let mut found = [0u8; 4];
            found.copy_from_slice(&header[..4]);
            return Err(EditError::NotEmbedded { found });
        }
        let claimed = u64::from(u32::from_be_bytes([
            header[4], header[5], header[6], header[7],
        ]));
        // Exact equality, not "fits": the walk's body for a `'b'` record is the marker, the size and
        // exactly `size` bytes, so a payload with room to spare would walk back as a shorter record
        // followed by something else. Both numbers are `u64` because the size comes from the file -
        // on a 32-bit target a four-gigabyte blob cannot be an offset, and the message should say
        // what the file wrote rather than what it became after a truncation.
        let there = u64::try_from(body.len() - 8).unwrap_or(u64::MAX);
        return if claimed == there {
            Ok(())
        } else {
            Err(EditError::WrongEmbeddedSize {
                claimed,
                found: body.len() - 8,
            })
        };
    }
    let expected = payload_length(tag, attr);
    if expected == body.len() {
        Ok(())
    } else {
        Err(EditError::WrongLength {
            tag,
            attr,
            expected,
            found: body.len(),
        })
    }
}
