// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The textual form of a [`Change`] list: one line per change, read the same way by a person at a
//! keyboard and by a page that never leaves its sandbox.
//!
//! A patch is written down because an editor's smallest useful unit is not one record but a *set* -
//! adding an object to a page means inserting one record and writing another over it - and because a
//! set that exists as text can be reviewed, kept next to a bug report, and handed to a browser
//! without a file system. The grammar is therefore in the core rather than in either front door: two
//! doors that each parse their own dialect drift, and the drift stays invisible until a patch works
//! in one and not the other. [`render`] is the same rule from the other side: it writes the canonical
//! spelling, so a host that sent a sloppy patch can read back the one this build applied.
//!
//! ```
//! use evan_format::edit::Change;
//! use evan_format::edit::spec::{Op, parse, render};
//!
//! let spec = "\n# the page size this file declares is wrong for the monitor\nremove 0x10\n";
//! let patch = parse(spec).expect("one removal");
//! assert_eq!(patch[0].offset(), 0x10);
//! assert_eq!(render(&patch), "remove 0x00000010\n");
//!
//! // The same operations the core applies, borrowing from the parsed patch.
//! let changes: Vec<Change<'_>> = patch.iter().map(Op::change).collect();
//! assert!(matches!(changes[0], Change::Remove { at: 0x10 }));
//! ```
//!
//! # The grammar
//!
//! ```text
//! <line>    ::= <verb> <offset> [ <tag> <attr> <body> ]
//! <verb>    ::= remove | replace | insert-after
//! <offset>  ::= 0x00000010 | 16
//! <tag>     ::= 'L' | L | 0x4c
//! <attr>    ::= 0x04 | 4
//! <body>    ::= 014000f0 | -
//! ```
//!
//! Fields are separated by whitespace, and order carries no meaning: [`apply`](super::apply) matches
//! each change against the record it names and walks the file in its own order. A line whose first
//! character is `#` is a comment; `#` is a tag byte, so it is only a comment in that one position,
//! and `remove 0x0 '#' 0 -` is a change and not a remark.
//!
//! Three spellings of a tag are accepted because a person typing at a shell and a program holding the
//! byte are not writing the same thing. [`render`] prints one of them, and every report this project
//! prints uses that spelling. A body of `-` is empty, which is what a tag at or above `'a'` wants.
//!
//! What is not in the grammar is a length: a payload's length is decided by its own bytes and checked
//! by [`apply`](super::apply) against the framing table, because a patch that could state a length
//! other than its own bytes' would be two facts about one record.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write as _;

use super::{Change, EditError};

/// One change, with its payload held rather than borrowed.
///
/// [`Change`] borrows because it is applied against a caller's bytes; [`Op`] owns because it came out
/// of a parser and there is nothing else for it to point at. [`Op::change`] is the bridge, and it
/// copies nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// Puts a record after the one at an offset. See [`Change::InsertAfter`].
    InsertAfter {
        /// The record this one follows.
        offset: usize,
        /// The new record's tag byte.
        tag: u8,
        /// The new record's attribute byte.
        attr: u8,
        /// The new record's payload.
        body: Vec<u8>,
    },
    /// Writes over the record at an offset. See [`Change::Replace`].
    Replace {
        /// The record being written over.
        offset: usize,
        /// The new tag byte.
        tag: u8,
        /// The new attribute byte.
        attr: u8,
        /// The new payload.
        body: Vec<u8>,
    },
    /// Takes out the record at an offset. See [`Change::Remove`].
    Remove {
        /// The record being taken out.
        offset: usize,
    },
}

impl Op {
    /// The offset this change names.
    #[must_use]
    pub fn offset(&self) -> usize {
        match self {
            Self::InsertAfter { offset, .. }
            | Self::Replace { offset, .. }
            | Self::Remove { offset } => *offset,
        }
    }

    /// The same change, borrowing this one's payload.
    #[must_use]
    pub fn change(&self) -> Change<'_> {
        match self {
            Self::InsertAfter {
                offset,
                tag,
                attr,
                body,
            } => Change::InsertAfter {
                at: *offset,
                tag: *tag,
                attr: *attr,
                body,
            },
            Self::Replace {
                offset,
                tag,
                attr,
                body,
            } => Change::Replace {
                at: *offset,
                tag: *tag,
                attr: *attr,
                body,
            },
            Self::Remove { offset } => Change::Remove { at: *offset },
        }
    }

    /// The verb [`render`] writes for it.
    #[must_use]
    pub fn verb(&self) -> &'static str {
        match self {
            Self::InsertAfter { .. } => "insert-after",
            Self::Replace { .. } => "replace",
            Self::Remove { .. } => "remove",
        }
    }
}

/// Why a patch was not read.
///
/// Every variant carries a line number, because a patch that fails on line 40 of a file is a
/// different errand than one that fails on line 1 of something typed at a shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecError {
    /// The patch names no change at all.
    ///
    /// Refused rather than treated as the empty patch: `apply` with an empty list hands back the file
    /// itself, which is a reasonable thing to ask for in code and a strange thing to ask for by
    /// *name*.
    Empty,
    /// A line began with something that is not one of the three verbs, or carried a word too many.
    UnknownVerb {
        /// The one-based line.
        line: usize,
        /// The word that was there.
        word: String,
    },
    /// A verb that needs a tag, an attribute and a payload did not get all three.
    MissingField {
        /// The one-based line.
        line: usize,
        /// The verb that went hungry.
        verb: &'static str,
        /// Which of the four was not there.
        field: &'static str,
    },
    /// A number that was not one, or did not fit the field that asked for it.
    BadNumber {
        /// The one-based line.
        line: usize,
        /// Which field was being read.
        field: &'static str,
        /// The text that was there.
        text: String,
    },
    /// A tag that is neither one character nor one byte.
    BadTag {
        /// The one-based line.
        line: usize,
        /// The text that was there.
        text: String,
    },
    /// A payload that is not a whole number of bytes in hex.
    BadBody {
        /// The one-based line.
        line: usize,
        /// The text that was there.
        text: String,
        /// What was wrong with it: `odd` length, or not `hex`.
        why: &'static str,
    },
}

impl core::fmt::Display for SpecError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SpecError::Empty => write!(out, "the patch names no change"),
            SpecError::UnknownVerb { line, word } => write!(
                out,
                "line {line}: {word} is not a change: a line says remove, replace or insert-after"
            ),
            SpecError::MissingField { line, verb, field } => {
                write!(out, "line {line}: {verb} needs a {field}")
            }
            SpecError::BadNumber { line, field, text } => write!(
                out,
                "line {line}: {field} is a number - hex with 0x, or decimal - and {text} is neither"
            ),
            SpecError::BadTag { line, text } => write!(
                out,
                "line {line}: {text} is not a tag: write it as 'L', L, or 0x4c"
            ),
            SpecError::BadBody { line, text, why } => write!(
                out,
                "line {line}: a payload is hex digits in pairs, and {text} is {why}"
            ),
        }
    }
}

/// Reads a patch.
///
/// # Errors
///
/// [`SpecError::Empty`] when every line was blank or a comment, and one variant per kind of line that
/// is not one of the three changes.
pub fn parse(text: &str) -> Result<Vec<Op>, SpecError> {
    let mut patch = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let Some(body) = statement(raw) else {
            continue;
        };
        let mut words = body.split_whitespace();
        match words.next().unwrap_or("") {
            "remove" => {
                let offset = want(&mut words, line, "remove", "offset")?;
                patch.push(Op::Remove {
                    offset: number(offset, line, "offset")?,
                });
                nothing_left(words, line, "remove")?;
            }
            "replace" => patch.push(rewrite(line, "replace", &mut words)?),
            "insert-after" => patch.push(rewrite(line, "insert-after", &mut words)?),
            other => {
                return Err(SpecError::UnknownVerb {
                    line,
                    word: other.to_string(),
                })
            }
        }
    }
    if patch.is_empty() {
        return Err(SpecError::Empty);
    }
    Ok(patch)
}

/// Applies a patch that was read from text.
///
/// The one step between [`parse`] and [`apply`](super::apply) is that [`Op`] owns its payload and
/// [`Change`] borrows it, so this collects the borrowed list and hands it over. A report that wants
/// to say what it applied reads [`render`] from the patch it still has in hand, which is why the
/// patch is taken by reference and kept alive rather than consumed.
///
/// # Errors
///
/// Whatever [`apply`](super::apply) reports. A patch that reads but does not fit the file's own
/// framing table is refused there, and the refusal says so.
///
/// ```
/// use evan_format::edit::spec::{apply, parse};
///
/// let data = b"#\x0aEVA-Sharp V\x02\x01\x10I\x04\x01\x40\x00\xf0\xff\xff";
/// let patch = parse("replace 0x10 'I' 4 00f00140").expect("one line");
/// let out = apply(data, &patch).expect("the same size, a portrait page");
/// assert_eq!(&out[18..22], &[0x00, 0xf0, 0x01, 0x40]);
/// assert_eq!(&out[..18], &data[..18]);
/// ```
pub fn apply(data: &[u8], patch: &[Op]) -> Result<Vec<u8>, EditError> {
    let changes: Vec<Change<'_>> = patch.iter().map(Op::change).collect();
    super::apply(data, &changes)
}

/// The canonical text of a patch, one change to a line.
///
/// A report prints this when it says what it applied, so that the bytes a host sent and the changes
/// that reached the file are two spellings of one list rather than two lists.
#[must_use]
pub fn render(patch: &[Op]) -> String {
    let mut out = String::new();
    for one in patch {
        match one {
            Op::Remove { offset } => {
                let _ = writeln!(out, "remove 0x{offset:08x}");
            }
            Op::Replace {
                offset,
                tag,
                attr,
                body,
            }
            | Op::InsertAfter {
                offset,
                tag,
                attr,
                body,
            } => {
                let _ = writeln!(
                    out,
                    "{} 0x{offset:08x} {} {attr} {}",
                    one.verb(),
                    tag_text(*tag),
                    digits(body)
                );
            }
        }
    }
    out
}

/// A tag byte as one spelling: `'L'` when the byte is a printable character, `0x0c` when it is not.
#[must_use]
pub fn tag_text(tag: u8) -> String {
    let letter = char::from(tag);
    if letter.is_ascii_graphic() || letter == ' ' {
        format!("'{letter}'")
    } else {
        format!("0x{tag:02x}")
    }
}

/// A payload as hex digits in pairs, or `-` when there are none.
#[must_use]
pub fn digits(body: &[u8]) -> String {
    if body.is_empty() {
        return "-".to_string();
    }
    let mut out = String::with_capacity(body.len() * 2);
    for one in body {
        let _ = write!(out, "{one:02x}");
    }
    out
}

/// The line's text, or `None` when the line was blank or a comment.
///
/// Only a leading `#` comments a line out, because `'#'` is one of the format's own tag bytes.
fn statement(line: &str) -> Option<&str> {
    let body = line.trim();
    (!body.is_empty() && !body.starts_with('#')).then_some(body)
}

/// The next word, or a refusal naming the verb and the field it was reaching for.
fn want<'a>(
    words: &mut core::str::SplitWhitespace<'a>,
    line: usize,
    verb: &'static str,
    field: &'static str,
) -> Result<&'a str, SpecError> {
    words
        .next()
        .ok_or(SpecError::MissingField { line, verb, field })
}

/// Reads one number: `0x`-prefixed hex, or decimal.
fn number(text: &str, line: usize, field: &'static str) -> Result<usize, SpecError> {
    let bad = || SpecError::BadNumber {
        line,
        field,
        text: text.to_string(),
    };
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(digits) => usize::from_str_radix(digits, 16).map_err(|_| bad()),
        None => text.parse::<usize>().map_err(|_| bad()),
    }
}

/// Reads one number that has to fit the single byte a record's attribute is.
fn byte(text: &str, line: usize, field: &'static str) -> Result<u8, SpecError> {
    let wide = number(text, line, field)?;
    u8::try_from(wide).map_err(|_| SpecError::BadNumber {
        line,
        field,
        text: text.to_string(),
    })
}

/// Reads a tag: `'L'`, `L`, or `0x4c`.
fn tag(text: &str, line: usize) -> Result<u8, SpecError> {
    let bad = || SpecError::BadTag {
        line,
        text: text.to_string(),
    };
    let quoted = text
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .or((text.len() == 1).then_some(text));
    if let Some(one) = quoted {
        // One byte, or a refusal: the field may hold a multi-byte character, and a tag is a byte.
        let bytes = one.as_bytes();
        if bytes.len() == 1 {
            return Ok(bytes[0]);
        }
        return Err(bad());
    }
    let wide = number(text, line, "tag").map_err(|_| bad())?;
    u8::try_from(wide).map_err(|_| bad())
}

/// Reads a payload: hex digits in pairs, or `-` for none.
fn body(text: &str, line: usize) -> Result<Vec<u8>, SpecError> {
    let bad = |why| SpecError::BadBody {
        line,
        text: text.to_string(),
        why,
    };
    if text == "-" {
        return Ok(Vec::new());
    }
    if text.len() % 2 != 0 {
        return Err(bad("odd"));
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        // The pair is ASCII or it is nothing: a body is hex, and a non-ASCII byte is the `hex` refusal
        // this function promises, not a panic.
        let Ok(text) = core::str::from_utf8(pair) else {
            return Err(bad("hex"));
        };
        let Ok(one) = u8::from_str_radix(text, 16) else {
            return Err(bad("hex"));
        };
        out.push(one);
    }
    Ok(out)
}

/// Reads a `replace` or `insert-after` line, whose four fields are all mandatory.
fn rewrite(
    line: usize,
    verb: &'static str,
    words: &mut core::str::SplitWhitespace<'_>,
) -> Result<Op, SpecError> {
    let offset = number(want(words, line, verb, "offset")?, line, "offset")?;
    let tag = tag(want(words, line, verb, "tag")?, line)?;
    let attr = byte(want(words, line, verb, "attr")?, line, "attr")?;
    let body = body(want(words, line, verb, "body")?, line)?;
    nothing_left(words.clone(), line, verb)?;
    Ok(match verb {
        "replace" => Op::Replace {
            offset,
            tag,
            attr,
            body,
        },
        _ => Op::InsertAfter {
            offset,
            tag,
            attr,
            body,
        },
    })
}

/// Refuses a line with words nobody asked for, because a stray word is a field its writer meant.
fn nothing_left(
    mut words: core::str::SplitWhitespace<'_>,
    line: usize,
    verb: &'static str,
) -> Result<(), SpecError> {
    match words.next() {
        Some(extra) => Err(SpecError::UnknownVerb {
            line,
            word: format!("{verb} takes four fields, and there is a {extra}"),
        }),
        None => Ok(()),
    }
}
