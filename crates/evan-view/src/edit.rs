// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! What a patch did, in the words both front doors use.
//!
//! [`crate::check`] answers "should I believe this reading?" and this module answers the editor's
//! question, which is the next one: *this* changed, what else moved, and did the file come back
//! walkable. One report exists because two doors ask - a person at a shell running `evan edit`, and a
//! page calling the module's `edit` verb - and the reason [`crate::check`] was moved out of the command
//! line in M4 was exactly two doors keeping two lists of the same claims and drifting until one file
//! was clean in a terminal and refused in a page.
//!
//! ```text
//! $ evan edit 9vae-00wara.eva --remove 0x18 --output fixed.eva
//! file     9vae-00wara.eva
//! read     as driver mode 0, with a container to attach objects to
//! level    0x0110 declared
//! patch    1 change, one record removed
//!          remove 0x00000018
//! undo     1 change, counted in the patched file
//!          insert-after 0x00000012 'B' 4 00020100
//! size     1242 -> 1236 bytes (-6)
//! records  75 -> 74
//! result   end of 74 records, 0 resynchronisation(s), 0 byte(s) past the terminator
//! written  fixed.eva 1236 bytes
//! verdict  applied: the result walks, with the 74 record(s) the patch asked for
//! ```
//!
//! Nothing here decides whether a patch may be applied: [`evan_format::edit::apply`] does that, and its
//! refusal is the sentence both doors print unchanged, because a refused patch is one fact and two
//! re-wordings of it drift. What this module adds is the arithmetic a report is made of - what was
//! applied, in [`evan_format::edit::spec::render`]'s spelling rather than the sloppy one that was
//! typed - and the patched bytes themselves, which both doors have to write or hand back and neither
//! may produce by a second route through the kernel.
//!
//! # The one note a patch earns
//!
//! A record that copies an object names its source by 1-based position in a type list, and an insertion
//! that creates an object shifts every number after it. [`evan_format::edit`] splices and does not
//! renumber, on purpose and in the open (`docs/format/editing.md`), so [`Applied::notes`] counts how
//! many copy records sit downstream of a patch's insertions. It is a note and not a problem: the patch
//! is well formed either way, and whether the file's own numbers still describe the picture is a
//! question about the picture.
//!
//! # The way back, on the same screen
//!
//! A report prints the patch it applied *and* the patch that unsays it, because the second is the one an
//! editor's host needs and the one nobody can reconstruct afterwards. [`evan_format::edit::invert`]
//! counts it in the **patched** file's offsets, which have moved under any change that changed a
//! record's length - which is exactly why it cannot be left to whoever holds the two files to diff
//! them. The lines are [`spec::render`]'s spelling, so a host can hand them to either door and get the
//! original bytes back, and they are a line of the report rather than a switch of their own, so a
//! terminal and a page cannot disagree about what the undo of one run was.
//!
//! Two change lists have no undo of their own. The report says so in [`evan_format::edit::UndoError`]'s
//! words and changes nothing else: the patch applied, the result walks, the exit code is the clean one.
//! `docs/format/editing.md` states the two shapes and what an editor does instead.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write as _;

use evan_format::edit::spec::{self, Op};
use evan_format::edit::{copies_by_position, record_at, EditError};
use evan_format::framing::{Record, Status, Stream};
use evan_format::{Level, Policy};

use crate::check::{first_difference, Difference};
use crate::{json, text};

/// A patch that did not become a file, and which of the two readings refused it.
///
/// The two arms are the two places a patch can go wrong, kept apart because the fixes are different
/// sentences and different exit codes: one says a line was mis-spelled and names the line, the other
/// says the change cannot mean anything at that offset in this file. Both sentences are the kernel's
/// own - [`spec::SpecError`] and [`EditError`] each carry a `Display`, and this type adds nothing to
/// either. That is a decision and not an oversight: two doors that each re-worded a refusal are two
/// refusals, and whoever wrote the patch cannot tell which door turned them away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The text was not a patch.
    Grammar(spec::SpecError),
    /// The text was a patch and this file will not take it.
    Splice(EditError),
}

impl core::fmt::Display for Refused {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Grammar(why) => write!(out, "{why}"),
            Self::Splice(why) => write!(out, "{why}"),
        }
    }
}

/// Where a patch's bytes went, which is the one thing a report cannot share between two doors.
///
/// The command line's is a switch and the module's is a flag bit, so the *fact* is spelled here and the
/// *instruction* comes from whoever is answering. That is the whole arrangement of this crate: one set
/// of facts, and each door's own words for what to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Written {
    /// The bytes went somewhere, and this is what to call it and how many there were. A path at a
    /// terminal; a wasm host has no path and says what it gave back instead.
    To {
        /// What the bytes were written to, as its writer would name it.
        target: String,
        /// How many.
        bytes: usize,
    },
    /// Nothing was written.
    Nothing {
        /// The door's own words for how to ask: `--output FILE writes the patched file` at a terminal,
        /// and the flag a host would set in a page.
        ask: &'static str,
    },
}

impl Written {
    /// The same fact in the document's spelling: `"to"` says where the bytes went and `null` says they
    /// stayed in memory, which is the question a script asks of an edit before it decides whether to
    /// go and read a file.
    #[must_use]
    pub fn json(&self) -> String {
        match self {
            Self::To { target, bytes } => format!(
                "{{\"to\":{},\"bytes\":{}}}",
                json::bytes(target.as_bytes()),
                bytes,
            ),
            Self::Nothing { ask } => format!(
                "{{\"to\":null,\"howToAsk\":{}}}",
                json::bytes(ask.as_bytes())
            ),
        }
    }
}

/// The way back from a patch, or the reason this one has none of its own.
///
/// An undo is kept as text rather than as a copy of the bytes, and that is the whole design of it: the
/// lines are [`spec::render`]'s canonical spelling, counted in the file the patch made, so a report's
/// `undo` can be handed straight back to `evan edit --patch` or to the module's `edit` verb and means
/// one thing through either door. [`Claim`] is about the bytes that came out; this is about what it
/// would cost to put the others back.
///
/// `Refused` is not a failed run. The patch was applied, the result walks, and the exit code is the one
/// a clean edit gets: the change list is one of the two shapes `docs/format/editing.md` states - the
/// file's first record taken out, or two records that followed one another - where the format has no
/// way to say *and this one goes back here*, and inventing one at the last moment is worse than
/// saying so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Undo {
    /// The patch that turns [`Applied::patched`] back into the bytes it was made from, counted in
    /// offsets of the patched file.
    Back(String),
    /// No patch of its own, in [`evan_format::edit::UndoError`]'s own words.
    Refused(String),
}

/// What a run claimed about the file's own bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    /// No extra claim: the patch was asked to change something, and the numbers are the change.
    Change,
    /// The patch was every record written over itself - `evan edit --self-test` - and the file was
    /// asked to come back byte for byte. Both halves are counted, because a file that comes back with
    /// the right bytes and the wrong length is a different bug from one that comes back with different
    /// ones, and the first sentence is the more useful of the two.
    Reproduce {
        /// Where the two files stopped agreeing, or `None` while they agreed.
        first: Option<Difference>,
        /// Whether they were the same length at all.
        same_length: bool,
    },
}

impl Claim {
    /// Whether the claim came true. This is what gives `--self-test` its exit code, and nothing else
    /// does: a patch that applied is a patch that applied.
    #[must_use]
    pub fn held(&self) -> bool {
        match self {
            Self::Change => true,
            Self::Reproduce { first, same_length } => first.is_none() && *same_length,
        }
    }
}

/// What a caller is asking of the bytes, before they exist.
///
/// Two arms rather than a `bool`, because the two runs print a different verdict sentence and one of
/// them has to look at the file it produced before it can say which. This is the question; [`Claim`] is
/// the answer, and keeping the two apart is what stops a report from claiming it reproduced a file
/// nobody asked it to reproduce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// Apply the patch and report what came out.
    Change,
    /// Apply the patch that says every record is itself, and say whether the file came back.
    Reproduce,
}

/// One patch, applied, and counted.
///
/// Every field is a fact about bytes that were read or written. Nothing is taken from a promise the
/// kernel makes: the record count and the walk of the result come from walking the result again, which
/// is the same backstop [`evan_format::edit::apply`] uses and the reason a report and a refusal cannot
/// disagree about what came out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// The file as it was named, or empty for a host that has bytes and no path.
    pub file: String,
    /// How it was read. A splice does not depend on the level, and a report still says which one was
    /// used, because what the bytes *mean* does depend on it.
    pub read: Policy,
    /// The `'V`' level the file declared, or `None` when it never said.
    pub level: Option<Level>,
    /// The level it was read at, declared or assumed.
    pub read_at: Level,
    /// What was applied, in [`spec::render`]'s one spelling: a report shows the patch that reached the
    /// file rather than the one that was typed.
    pub patch: String,
    /// How many changes there were.
    pub changes: usize,
    /// How many records the patch adds.
    pub added: usize,
    /// How many it takes away.
    pub removed: usize,
    /// The file's size before.
    pub bytes: usize,
    /// The file after, as a length beside [`Applied::patched`] so a report can print the pair without
    /// moving the bytes.
    pub bytes_after: usize,
    /// The file after, whole. Both doors write or hand back these bytes and neither has a second route
    /// to them, which is what keeps `evan edit -o` and a page's download from being two answers to one
    /// patch.
    pub patched: Vec<u8>,
    /// Records before.
    pub records: usize,
    /// Records after, or `None` when the result does not walk. [`evan_format::edit::apply`] refuses such
    /// a file, so `None` says a door handed these bytes over some other way.
    pub records_after: Option<usize>,
    /// How the walk of the result stopped. A patch normally leaves the terminator where it was, and when
    /// it does not - a file with no terminator that was patched anyway - the report has to say so
    /// rather than print `end` because the file started well.
    pub status_after: Option<Status>,
    /// `0x00` bytes the walk of the result dropped to resynchronise.
    pub resyncs_after: usize,
    /// Bytes past the terminator in the result. A patch carries them across and cannot name one.
    pub trailing_after: usize,
    /// Where each new record landed, in the order the walk meets them - the answer to the question an
    /// insertion actually invites, which is not "was it applied" but "where did mine go".
    pub inserted: Vec<usize>,
    /// The way back, or why this patch has none of its own. `None` for `--self-test`, where the patch
    /// was the file and the way back is the file it already has.
    pub undo: Option<Undo>,
    /// Copy records downstream of an insertion, and the offset the count starts from.
    pub shifted: Option<Shifted>,
    /// What this run was claiming about the file's own bytes.
    pub claim: Claim,
}

/// The renumbering caveat, counted rather than described.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shifted {
    /// The earliest offset a new record was put after. Everything past it moved.
    pub after: usize,
    /// How many copy records the file holds past that point.
    pub copies: usize,
}

/// How many lines of a patch a report prints before it starts counting instead.
///
/// Twelve is a screen of it: enough to see the shape of what was asked, few enough that the verdict
/// is on the first screen with it. A patch that repeats itself, which is what `--self-test` hands
/// back for a file of a few thousand records, would otherwise bury the one line that answers the
/// question. The lines are not lost: `--json` carries the whole of them, since a machine reading a
/// document is not the reader this is protecting.
const PATCH_LINES_SHOWN: usize = 12;

/// Reads a patch, applies it, and reports what came out.
///
/// The whole sequence is here rather than in each door for the same reason [`crate::check`] is: a page
/// and a terminal that read a patch in two different orders can disagree about one file, and the
/// disagreement looks like a question about the format rather than a bug. `before` is the walk of
/// `data`, which the caller has already read for its own reasons; passing it in keeps one walk per call.
///
/// ```
/// use evan_format::{Level, Policy};
///
/// let data = b"#\x0aEVA-Sharp V\x02\x01\x10I\x04\x01\x40\x00\xf0\xff\xff";
/// let stream = evan_format::parse(data).expect("a file with two records");
/// let made = evan_view::edit::patch(
///     "two.eva",
///     Policy::default(),
///     &stream,
///     Level(0x0100),
///     data,
///     "remove 0x10\n",
/// )
/// .expect("the 'I' record goes away");
/// assert_eq!((made.records, made.records_after), (2, Some(1)));
/// assert_eq!(made.patched.len(), data.len() - 6);
/// assert_eq!(&made.patched[..16], &data[..16]);
/// ```
///
/// # Errors
///
/// [`Refused::Grammar`] when the text is not a patch, and [`Refused::Splice`] when it is a patch and
/// [`evan_format::edit::apply`] will not make it.
pub fn patch(
    file: &str,
    read: Policy,
    before: &Stream<'_>,
    assumed: Level,
    data: &[u8],
    text: &str,
) -> Result<Applied, Refused> {
    let parsed = spec::parse(text).map_err(Refused::Grammar)?;
    changes(file, read, before, assumed, data, &parsed)
}

/// Applies a patch that has already been read, and reports what came out.
///
/// The other door's shape: a command line spells one change out of switches, [`spec::one`] makes it a
/// [`Op`] without a line of text to write down and re-read, and this is where the same arithmetic and
/// the same bytes are produced. Both doors go through here eventually, which is the reason
/// `evan edit -o` and a page's download cannot be two different answers to one patch.
///
/// # Errors
///
/// Only [`Refused::Splice`] - the changes are already [`Op`]s, so there is no grammar left to refuse.
pub fn changes(
    file: &str,
    read: Policy,
    before: &Stream<'_>,
    assumed: Level,
    data: &[u8],
    changes: &[Op],
) -> Result<Applied, Refused> {
    Applied::built(file, read, before, assumed, changes, data, Ask::Change)
}

/// Runs the patch that says every record is itself, and asks whether the file came back.
///
/// [`spec::every_record`] builds it, so the claim tested here is the claim `evan edit --self-test`
/// makes and the one `crates/evan/tests/edit.rs` sweeps over all fourteen samples: that a record's tag,
/// attribute and payload are the whole of it. A file that does not come back is a file whose framing
/// this build cannot be trusted with, and one command answers that about any file somebody brings.
///
/// # Errors
///
/// Only [`Refused::Splice`], and only for a file that cannot be walked at all: there is no text to
/// mis-spell, and a diagnostic that refuses to run is not much of a diagnostic. What the patch did is
/// [`Applied::problems`]'s business.
pub fn self_test(
    file: &str,
    read: Policy,
    before: &Stream<'_>,
    assumed: Level,
    data: &[u8],
) -> Result<Applied, Refused> {
    let changes = spec::every_record(before);
    Applied::built(file, read, before, assumed, &changes, data, Ask::Reproduce)
}

impl Applied {
    /// Applies `changes` and reads the result back.
    ///
    /// One function behind both doors' reports and both doors' bytes: the patched file is walked here,
    /// because a report that repeated what its caller said about the result would be a report about a
    /// file nobody read. A refusal is turned into the report of a run that produced nothing - the
    /// numbers stay at the file's own, and the verdict says what stopped it - so a host that asked for
    /// a document gets one in every case, which is the only failure a boundary can afford.
    fn built(
        file: &str,
        read: Policy,
        before: &Stream<'_>,
        assumed: Level,
        changes: &[Op],
        data: &[u8],
        ask: Ask,
    ) -> Result<Self, Refused> {
        let patched = spec::apply(data, changes).map_err(Refused::Splice)?;
        let size = patched.len();
        // The claim a `--self-test` caller is making is about these bytes, so it is answered here and
        // not at the call site - and `first_difference` is the function [`crate::check`] uses for its own
        // rewrite claim, which is the only way the two verbs can be said to mean one thing by "as it
        // went in".
        let claim = match ask {
            Ask::Change => Claim::Change,
            Ask::Reproduce => Claim::Reproduce {
                first: first_difference(data, &patched),
                same_length: data.len() == patched.len(),
            },
        };
        let walked = evan_format::parse(&patched).ok();
        // Everything the walk knows is taken out of it here, because `Stream` borrows the patched
        // bytes and the report is about to own them: four numbers, and no borrow to carry into the
        // struct.
        let (records_after, status_after, resyncs_after, trailing_after) = match walked.as_ref() {
            Some(stream) => (
                Some(stream.records().len()),
                Some(stream.status()),
                stream.resyncs().len(),
                // Counted against the result's own end and not the original's: a patch that shortens
                // a file moves the terminator, and the bytes past it are still the same bytes.
                stream.trailing(size),
            ),
            None => (None, None, 0, 0),
        };
        // A new record goes where the record it follows ends, which is what `apply` does and what a
        // person wants told back rather than worked out from a record's size.
        let inserted = changes
            .iter()
            .filter(|one| matches!(one, Op::InsertAfter { .. }))
            .filter_map(|one| record_at(before, one.offset()))
            .map(Record::end)
            .collect();
        // The way back is worked out here rather than at the call sites, because both doors print it
        // and a page that recomputed it in JavaScript would be a second undo - the same mistake
        // `crate::check` was moved out of the command line to avoid. A `--self-test` is not asked: the
        // patch it applied is the file itself, so the way back is the file it already has.
        let undo = match ask {
            Ask::Reproduce => None,
            Ask::Change => Some(match spec::invert(data, changes) {
                Ok(back) => Undo::Back(spec::render(&back)),
                Err(why) => Undo::Refused(format!("{why}")),
            }),
        };
        Ok(Self {
            file: String::from(file),
            read,
            level: before.level(),
            read_at: before.level().unwrap_or(assumed),
            // The lines of the patch, unless the patch is the file: a `--self-test` over a file of
            // three thousand records would otherwise carry three thousand lines, each one saying what
            // the verdict says once, in every report and every document.
            patch: match ask {
                Ask::Change => spec::render(changes),
                Ask::Reproduce => String::new(),
            },
            changes: changes.len(),
            added: changes
                .iter()
                .filter(|one| matches!(one, Op::InsertAfter { .. }))
                .count(),
            removed: changes
                .iter()
                .filter(|one| matches!(one, Op::Remove { .. }))
                .count(),
            bytes: data.len(),
            bytes_after: size,
            patched,
            records: before.records().len(),
            records_after,
            status_after,
            resyncs_after,
            trailing_after,
            inserted,
            undo,
            shifted: Shifted::measured(before, changes),
            claim,
        })
    }

    /// The claims this run made about its own work that did not come true.
    ///
    /// Three things are counted, because three are this build's to get wrong: that the patch applied at
    /// all, that the file it wrote walks to a terminator, and - when `--self-test` was asked - that the
    /// file came back as it went in. What the file wanted drawn that this build cannot draw is
    /// [`crate::check`]'s business, and a patch never changes it.
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        // Two ways the `--self-test` claim fails, and they are different findings: a byte that is not
        // the one that went in says a record was understood wrongly, and a length that is not the one
        // that went in says the framing at the end was.
        if let Claim::Reproduce {
            first: Some(difference),
            ..
        } = self.claim
        {
            found.push(format!(
                "the file did not come back byte for byte: first difference at 0x{:08x}, {}",
                difference.offset,
                difference.described()
            ));
        } else if let Claim::Reproduce {
            first: None,
            same_length: false,
        } = self.claim
        {
            found.push(format!(
                "the file came back with the bytes it went in with and a different length: {} \
                 instead of {}",
                self.bytes_after, self.bytes
            ));
        }
        if self.records_after.is_none() {
            found.push(format!(
                "the patched file does not walk, so the {} bytes it has are a file nobody \
                 counted",
                self.bytes_after
            ));
        }
        if self
            .status_after
            .is_some_and(|status| status != Status::End)
        {
            found.push(
                "the patched file has no 0xff terminator, so the plug-in would stop short of what \
                 is in it"
                    .to_string(),
            );
        }
        found
    }

    /// What the run leaves a person to decide about.
    ///
    /// Only the edit's own findings: `evan edit --report` adds [`crate::check`]'s notes to this list at
    /// the call site, which is why the report's label says "the run" and not "the patch".
    ///
    /// Facts about bytes, and never failures: the exit code comes from [`Applied::problems`] and these
    /// lines come from the file.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        let mut noted = Vec::new();
        if let Some(shifted) = self.shifted {
            noted.push(format!(
                "{} record(s) after 0x{:08x} copy an object by its position in a list, and a patch \
                 does not renumber them: if the record added here creates an object, those numbers \
                 name one further on than they meant",
                shifted.copies, shifted.after
            ));
        }
        if self.trailing_after > 0 {
            noted.push(format!(
                "{} byte(s) past the terminator came across unchanged, and a patch cannot name \
                 one of them",
                self.trailing_after
            ));
        }
        if self.resyncs_after > 0 {
            noted.push(format!(
                "{} 0x00 byte(s) the walk drops to resynchronise came across unchanged: they \
                 belong to the file and not to either neighbour",
                self.resyncs_after
            ));
        }
        noted
    }

    /// The report a person reads, with the claims and the notes already counted.
    ///
    /// [`Written`]'s `Nothing` arm is what `evan edit` without `--output` does, and a report that did
    /// not say so would leave a person looking for a file they never asked for - which is the worse
    /// direction for this mistake to go in.
    #[must_use]
    pub fn text(&self, problems: &[String], notes: &[String], written: &Written) -> String {
        let mut out = String::new();
        if !self.file.is_empty() {
            let _ = writeln!(out, "file     {}", self.file);
        }
        let _ = writeln!(out, "read     {}", text::reading(&self.read));
        match self.level {
            Some(level) => {
                let _ = writeln!(out, "level    {level} declared");
            }
            None => {
                let _ = writeln!(
                    out,
                    "level    never declared, no 'V' record, read as {}",
                    self.read_at
                );
            }
        }
        let _ = writeln!(out, "patch    {}", self.changes());
        Self::spell(&mut out, &self.patch);
        for offset in &self.inserted {
            let _ = writeln!(
                out,
                "new      0x{offset:08x}, where the record it follows ends"
            );
        }
        // The way back is on the screen beside the patch, because that is the pair an editor's host is
        // reading: what reached the file, and what it would take to unsay it.
        match &self.undo {
            None => {}
            Some(Undo::Refused(why)) => {
                let _ = writeln!(out, "undo     none of its own: {why}");
            }
            Some(Undo::Back(back)) => {
                let _ = writeln!(out, "undo     {}", Self::undone(back.lines().count()));
                Self::spell(&mut out, back);
            }
        }
        let _ = writeln!(
            out,
            "size     {} -> {} bytes{}",
            self.bytes,
            self.bytes_after,
            self.cost()
        );
        let _ = writeln!(
            out,
            "records  {} -> {}",
            self.records,
            self.records_after.map_or_else(
                || "cannot be counted".to_string(),
                |after| after.to_string()
            )
        );
        match (self.status_after, self.records_after) {
            (Some(status), Some(records)) => {
                let _ = writeln!(
                    out,
                    "result   {} of {records} records, {} resynchronisation(s), {} byte(s) past \
                     the terminator",
                    status.as_str(),
                    self.resyncs_after,
                    self.trailing_after
                );
            }
            _ => {
                let _ = writeln!(out, "result   does not walk");
            }
        }
        match written {
            Written::To { target, bytes } => {
                let _ = writeln!(out, "written  {target} {bytes} bytes");
            }
            Written::Nothing { ask } => {
                let _ = writeln!(out, "written  nothing: {ask}");
            }
        }
        if !notes.is_empty() {
            let _ = writeln!(out, "notes    {} the run leaves behind:", notes.len());
            for note in notes {
                let _ = writeln!(out, "         {note}");
            }
        }
        if problems.is_empty() {
            let _ = writeln!(out, "verdict  {}", self.held());
        } else {
            // Not "and this is not the file the patch asked for": with `--report` the list can hold
            // `check`'s findings about the result as well as the edit's own, and the second kind does
            // not mean the patch went wrong. The lines below are full sentences either way.
            let _ = writeln!(out, "verdict  {} claim(s) did not hold:", problems.len());
            for problem in problems {
                let _ = writeln!(out, "         {problem}");
            }
        }
        out
    }

    /// The document a script parses, in the report's own words.
    ///
    /// This is what `evan edit --json` prints and what the module's `edit` verb prints, so a page
    /// deciding whether to hand a file back and a build script checking a patch read one document.
    /// `"ok"` is [`Applied::problems`] being empty, which is also the exit code.
    ///
    /// [`Written`] is in the document as well as in the text, because the question a script asks of an
    /// edit - "do I have the bytes, and did they land in a file?" - is the same question in both doors.
    #[must_use]
    pub fn json(&self, problems: &[String], notes: &[String], written: &Written) -> String {
        let mut out = String::from("{\"eva\":1,\"verb\":\"edit\",");
        let _ = write!(
            out,
            "\"file\":{},\"changes\":{},\"added\":{},\"removed\":{},",
            json::bytes(self.file.as_bytes()),
            self.changes,
            self.added,
            self.removed,
        );
        let _ = write!(out, "\"read\":{},", text::read_json(&self.read));
        let _ = write!(
            out,
            "\"level\":{},\"levelDeclared\":{},\"readAt\":{},",
            self.level
                .map_or("null".to_string(), |level| level.0.to_string()),
            self.level.is_some(),
            self.read_at.0,
        );
        let _ = write!(
            out,
            "\"patch\":{},\"insertedAt\":[{}],",
            json::bytes(self.patch.as_bytes()),
            self.inserted
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<String>>()
                .join(","),
        );
        let _ = write!(
            out,
            "\"size\":{{\"file\":{},\"patched\":{}}},\"records\":{{\"file\":{},\"patched\":{}}},",
            self.bytes,
            self.bytes_after,
            self.records,
            self.records_after
                .map_or("null".to_string(), |records| records.to_string()),
        );
        let _ = write!(
            out,
            "\"walked\":{{\"status\":{},\"resyncs\":{},\"trailing\":{}}},\"selfTest\":{},",
            self.status_after.map_or("null".to_string(), |status| {
                json::bytes(status.as_str().as_bytes())
            }),
            self.resyncs_after,
            self.trailing_after,
            match self.claim {
                Claim::Change => "null".to_string(),
                Claim::Reproduce {
                    first: None,
                    same_length: true,
                } => "\"byte-exact\"".to_string(),
                Claim::Reproduce {
                    first: Some(difference),
                    ..
                } => format!(
                    "{{\"offset\":{},\"file\":{},\"patched\":{}}}",
                    difference.offset,
                    difference.was,
                    difference
                        .now
                        .map_or("null".to_string(), |byte| byte.to_string()),
                ),
                Claim::Reproduce {
                    first: None,
                    same_length: false,
                } => format!("{{\"lengths\":[{},{}]}}", self.bytes, self.bytes_after),
            }
        );
        let _ = write!(
            out,
            "\"shifted\":{},",
            self.shifted.map_or("null".to_string(), |shifted| {
                format!(
                    "{{\"after\":{},\"copies\":{}}}",
                    shifted.after, shifted.copies
                )
            })
        );
        let _ = write!(
            out,
            "\"undo\":{},",
            self.undo.as_ref().map_or("null".to_string(), |undo| {
                match undo {
                    Undo::Back(back) => {
                        format!("{{\"patch\":{}}}", json::bytes(back.as_bytes()))
                    }
                    Undo::Refused(why) => {
                        format!("{{\"why\":{}}}", json::bytes(why.as_bytes()))
                    }
                }
            })
        );
        let _ = write!(out, "\"written\":{},", written.json());
        let _ = write!(
            out,
            "\"notes\":[{}],\"problems\":[{}],\"ok\":{}}}",
            notes
                .iter()
                .map(|line| json::bytes(line.as_bytes()))
                .collect::<Vec<String>>()
                .join(","),
            problems
                .iter()
                .map(|line| json::bytes(line.as_bytes()))
                .collect::<Vec<String>>()
                .join(","),
            problems.is_empty(),
        );
        out
    }

    /// The patch line, in words the changes deserve: a removal and an insertion are not the same kind of
    /// thing, and "2 changes" hides which one made the file longer.
    fn changes(&self) -> String {
        // A `--self-test` asks about every record, and the count of them is the only interesting
        // number: the lines would each say "this record is itself", which is what `verdict` answers.
        if matches!(self.claim, Claim::Reproduce { .. }) {
            return format!("{} changes, one for every record in the file", self.changes);
        }
        match (self.changes, self.added, self.removed) {
            (1, 0, 0) => "1 change, written over a record".to_string(),
            (1, 1, 0) => "1 change, one record added".to_string(),
            (1, 0, 1) => "1 change, one record removed".to_string(),
            (1, added, removed) => {
                format!("1 change, {added} record(s) added and {removed} removed")
            }
            (count, 0, 0) => format!("{count} changes, all written over records"),
            (count, 0, removed) => format!("{count} changes, {removed} record(s) removed"),
            (count, added, 0) => format!("{count} changes, {added} record(s) added"),
            (count, added, removed) => format!(
                "{count} changes, {added} record(s) added and {removed} removed, applied in the \
                 file's own order"
            ),
        }
    }

    /// The lines of a patch under the line that counts them, first screen only.
    ///
    /// [`PATCH_LINES_SHOWN`] exists to keep a three-thousand-line patch from burying the verdict, and
    /// the undo of a big patch is exactly as long as the patch it undoes, so both are spelled here.
    fn spell(out: &mut String, patch: &str) {
        for line in patch.lines().take(PATCH_LINES_SHOWN) {
            let _ = writeln!(out, "         {line}");
        }
        let hidden = patch.lines().count().saturating_sub(PATCH_LINES_SHOWN);
        if hidden > 0 {
            // The lines a person did not ask for are counted rather than printed, because a report
            // you have to scroll past is not a report - and `--json` has all of them, which is where
            // anyone who wants the whole of either block was always going to look. It says "every
            // line" and not "every line of the patch" because this function prints the tail of the
            // undo as well, and a sentence that only fits one of the two blocks would be a claim
            // about the wrong one half of the time.
            let _ = writeln!(out, "         ... {hidden} more: --json has every line");
        }
    }

    /// The undo line: how many changes it takes, and the one fact that makes an undo worth reading -
    /// that its offsets are counted in the file the patch made, not in the one it started from.
    fn undone(changes: usize) -> String {
        match changes {
            0 => "nothing at all, because the patch changed nothing".to_string(),
            1 => "1 change, counted in the patched file".to_string(),
            count => format!("{count} changes, counted in the patched file"),
        }
    }

    /// The size line's ending: what the patch cost. Empty when it cost nothing, because `(+0)` beside two
    /// equal numbers is a third way of saying one thing.
    fn cost(&self) -> String {
        let moved = self.bytes_after as i64 - self.bytes as i64;
        if moved == 0 {
            return String::new();
        }
        format!(" ({moved:+})")
    }

    /// The sentence a clean run ends with, which is not one sentence for the two claims.
    fn held(&self) -> String {
        match self.claim {
            Claim::Change => format!(
                "applied: the result walks, with the {} record(s) the patch asked for",
                self.records_after.unwrap_or_default()
            ),
            Claim::Reproduce { .. } => "held: the file came back byte for byte".to_string(),
        }
    }
}

impl Shifted {
    /// How many copy records lie downstream of the patch's earliest insertion.
    ///
    /// `None` when the patch adds nothing, because the question does not arise: a replacement or a
    /// removal moves bytes and no numbers. The offset the count starts from is an insertion's own
    /// offset, since everything after it is the part that moved - and the *earliest* insertion decides,
    /// because a second one downstream shifts numbers the first already moved.
    #[must_use]
    fn measured(before: &Stream<'_>, changes: &[Op]) -> Option<Self> {
        let after = changes
            .iter()
            .filter(|one| matches!(one, Op::InsertAfter { .. }))
            .map(Op::offset)
            .min()?;
        let copies = before
            .records()
            .iter()
            .filter(|record| record.offset > after && copies_by_position(record.tag))
            .count();
        (copies > 0).then_some(Self { after, copies })
    }
}
