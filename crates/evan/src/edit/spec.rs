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
//!
//! [`invert`] turns the grammar around: the same verbs and the same spelling, counted in the file the
//! patch *made*, that take it back to the file it came from. It lives here rather than in a report
//! because both front doors print those lines and an undo stack has to hold them after the bytes they
//! were read out of are gone - which is the one thing that makes them [`Op`]s and not [`Change`]s.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write as _;

use super::{Change, EditError, UndoError};
use crate::framing::{Record, Stream};

/// One change, with its payload held rather than borrowed.
///
/// [`Change`] borrows because it is applied against a caller's bytes; [`Op`] owns because it came out
/// of a parser and there is nothing else for it to point at. [`Op::change`] is the bridge down that
/// slope and copies nothing, and `From<Change> for Op` is the bridge back up it - the direction an
/// undo arrives by, where the payload has to be held because the file it was read out of may be gone
/// by the time the lines are printed.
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

    /// The change that writes a record over the place it already occupies.
    ///
    /// Three fields copied out of one record, so the claim it makes is exactly the kernel's claim
    /// about its own record layer: a record's tag, attribute and payload are the whole of it. That is
    /// what makes this worth having as a function rather than as a loop at each call site - see
    /// [`every_record`] for the claim that is tested with it.
    #[must_use]
    pub fn itself(record: &Record<'_>) -> Self {
        Self::Replace {
            offset: record.offset,
            tag: record.tag,
            attr: record.attr,
            body: record.body.to_vec(),
        }
    }
}

/// The way back: one borrowed change as an owned one.
///
/// [`Op::change`] points at a caller's bytes and this copies them, because a patch that has been
/// worked out rather than typed - [`super::invert`]'s answer, for instance - has to outlive the file
/// it was counted in. It lands on the [`Op`] spelling so [`render`] can print it and a host can hand
/// the same lines back to [`parse`] as the patch that undoes the run.
impl From<Change<'_>> for Op {
    fn from(change: Change<'_>) -> Self {
        match change {
            Change::InsertAfter {
                at,
                tag,
                attr,
                body,
            } => Self::InsertAfter {
                offset: at,
                tag,
                attr,
                body: body.to_vec(),
            },
            Change::Replace {
                at,
                tag,
                attr,
                body,
            } => Self::Replace {
                offset: at,
                tag,
                attr,
                body: body.to_vec(),
            },
            Change::Remove { at } => Self::Remove { offset: at },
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
    /// A line with a word more than its verb reads.
    ///
    /// A separate variant from [`SpecError::UnknownVerb`], because the two are fixed differently:
    /// one says a verb was mis-spelled and the other says a field was left in the wrong line - and
    /// the second is what a command line that spells one change out of switches produces, when
    /// `--body` is given with `--remove`.
    ExtraField {
        /// The one-based line.
        line: usize,
        /// The verb that was read.
        verb: &'static str,
        /// The word it did not ask for.
        word: String,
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
            SpecError::ExtraField { line, verb, word } => write!(
                out,
                "line {line}: {word} is a word too many: {verb} takes {}",
                fields_of(verb)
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

/// The patch that takes a patched file back to the file it came from, in the same owned spelling.
///
/// [`super::invert`] counts the way back as `Change`s that borrow the bytes they were read out of; a
/// report has to outlive those bytes and a host that prints the lines and applies them later needs the
/// [`Op`]s, so this is that bridge with the copy in one place. The offsets that come back are offsets
/// in the *patched* file, which is the whole point: they mean nothing to anyone who does not hold
/// those bytes, and everything to whoever does.
///
/// ```
/// use evan_format::edit::spec::{invert, parse, render};
///
/// let data = b"#\x0aEVA-Sharp V\x02\x01\x10I\x04\x01\x40\x00\xf0\xff\xff";
/// let patch = parse("remove 0x10").expect("one line");
/// assert_eq!(
///     render(&invert(data, &patch).expect("the 'I' record comes back")),
///     "insert-after 0x0000000c 'I' 4 014000f0\n",
/// );
/// ```
///
/// # Errors
///
/// [`UndoError`]: the patch's own refusal - the same one [`apply`] would have given - or one of the two
/// shapes of change list that have no patch of their own, which [`super::invert`] explains.
pub fn invert(data: &[u8], patch: &[Op]) -> Result<Vec<Op>, UndoError> {
    let changes: Vec<Change<'_>> = patch.iter().map(Op::change).collect();
    let back = super::invert(data, &changes)?;
    Ok(back.into_iter().map(Op::from).collect())
}

/// Reads one change from the four separate fields a command line holds them in.
///
/// A file gives the grammar one line at a time and a terminal gives it switches, and the two arrive as
/// different shapes rather than as two dialects: this assembles the line and hands it to [`parse`], so
/// there is one parser in this repository and one set of refusals, and `--replace 0x10 --tag L --attr 4
/// --body 014000f0` cannot mean something at a shell and something else in a patch file.
///
/// The optional fields are `None` when the switch was not typed, which is how a `remove` line that was
/// given a `--body` is refused as the stray field it is instead of being quietly dropped.
///
/// ```
/// use evan_format::edit::spec::{one, render, Op};
///
/// let change = one("insert-after", "0x0c", Some("'X'"), Some("11"), Some("0140")).expect("four fields");
/// assert!(matches!(change, Op::InsertAfter { offset: 0x0c, .. }));
/// assert_eq!(render(&[change]), "insert-after 0x0000000c 'X' 11 0140\n");
/// ```
///
/// # Errors
///
/// The same refusals as [`parse`], each carrying line 1 because a switch is one line, and reported by
/// the door with the switch that asked for it in front of the sentence.
pub fn one(
    verb: &'static str,
    offset: &str,
    tag: Option<&str>,
    attr: Option<&str>,
    body: Option<&str>,
) -> Result<Op, SpecError> {
    let mut line = format!("{verb} {offset}");
    for field in [tag, attr, body].into_iter().flatten() {
        let _ = write!(line, " {field}");
    }
    match parse(&line)?.as_slice() {
        [one] => Ok(one.clone()),
        // [`parse`] refuses an empty patch and reads one change per line, so a line can only produce
        // one; the arm exists because matching a slice is not a proof of its length to the compiler.
        many => Err(SpecError::ExtraField {
            line: 1,
            verb,
            word: format!("{} changes in one line", many.len()),
        }),
    }
}

/// The patch that says every record in a file is itself: one `replace` per record, each with that
/// record's own tag, attribute and payload.
///
/// It is here rather than in the verb that runs it because the claim it tests is this crate's, and
/// the same list is what `crates/evan/tests/edit.rs` sweeps over all fourteen samples: that a
/// record's three parts are the whole of it, and that writing them back where they were leaves a
/// file byte for byte as it was. A file that does not come back under this patch is a file whose
/// framing this build cannot be trusted with, and [`crate::write::encode_stream`]'s round-trip
/// would say so too - but only for the whole file at once, where this says *which record*.
///
/// ```
/// use evan_format::edit::spec::{every_record, parse, render};
/// use evan_format::parse as read;
///
/// let data = b"#\x0aEVA-Sharp V\x02\x01\x10I\x04\x01\x40\x00\xf0\xff\xff";
/// let stream = read(data).expect("a file with two records");
/// let patch = every_record(&stream);
/// assert_eq!(patch.len(), 2);
/// // The same text the sweep's report prints, and it reads back as itself.
/// let written = render(&patch);
/// assert_eq!(written, "replace 0x0000000c 'V' 2 0110\nreplace 0x00000010 'I' 4 014000f0\n");
/// assert_eq!(parse(&written).expect("the report reads back"), patch);
/// ```
#[must_use]
pub fn every_record(stream: &Stream<'_>) -> Vec<Op> {
    stream.records().iter().map(Op::itself).collect()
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
        Some(extra) => Err(SpecError::ExtraField {
            line,
            verb,
            word: extra.to_string(),
        }),
        None => Ok(()),
    }
}

/// What a verb reads, in the words a refusal is written in.
///
/// Spelled per verb rather than once for all three, because `remove` takes one field and the other
/// two take four, and a message that said "four" about a `remove` line would send a person to look
/// for the two fields they never left out.
fn fields_of(verb: &'static str) -> &'static str {
    match verb {
        "remove" => "an offset",
        _ => "an offset, a tag, an attribute and a payload",
    }
}
