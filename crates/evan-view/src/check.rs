// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! What a build claims about a file, tested against the file.
//!
//! The other reports say what a file holds, and a report is worth only as much as the reader that
//! made it. This module states its claims instead: that the walk reached the terminator, that
//! nothing had to be dropped to keep walking, that the reader can write the file back a byte at a
//! time and get the same bytes, and that the records fold into a scene with the frames it says
//! they do. Those are the things a *reader* can get wrong without it showing in a picture - which
//! is why they are stated here, and why the verbs that state them have an exit code or an `ok`.
//!
//! ```text
//! $ evan check research/samples/9vae-00wara.eva
//! file     research/samples/9vae-00wara.eva
//! read     as driver mode 0, with a container to attach objects to
//! size     1242 bytes
//! header   "EVA-Sharp " 10 bytes, records from 0x0000000c
//! level    0x0110 declared, and the plug-in accepts it
//! walk     end of 75 records, 0 resynchronisation(s), 0x000004da consumed of 0x000004da, 0 byte(s) past the terminator
//! rewrite  byte-exact: 1242 bytes written back, none of them changed
//! scene    3 pages, 30 objects, 2 frames, 200cs (2.0s)
//! notes    1 the file asked for:
//!          11 record(s) asked for something and this build did nothing - 0 with no target, 11 whose effect is not modelled
//! verdict  held: every claim this build makes about its own reading of this file came true
//! ```
//!
//! The note is not a failure. It says eleven records want something that `docs/STATUS.md` lists
//! as not recovered, and the verdict is about the other thing: whether what this build did read
//! can be trusted. A file with five bytes after the terminator, or a rewrite that differs at one
//! offset, is a verdict that did not hold.
//!
//! # Why this is a crate module and not a command
//!
//! It used to live in the command line, and that was wrong twice over. A wasm host asking
//! "should I believe this drawing?" needs the same answer a person at a terminal gets, and two
//! implementations of `ok` - one in each front door - is two answers: the command's rule counted
//! a scene with no frames and a level read by assumption, the module's did not, so a file could
//! be clean in one and refused in the other. `evan_cli::check` and `evan_wasm`'s `check` verb are
//! both thin wrappers over [`Check`] now, which is the only way the exit code and the `"ok"`
//! field keep meaning the same thing.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write as _;

use evan_format::framing::{Status, Stream};
use evan_format::scene::Dropped;
use evan_format::write::encode_stream;
use evan_format::{Level, Needs, Policy, Scene};

use crate::{json, text};

/// Everything one file was found to be.
///
/// Every field is a fact a claim is made of, and none is derived from another: the point of the
/// verb is that the file is asked, not that the report is reasoned about. Nothing here borrows,
/// because the verdict and the report have to be produced from one read of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// The file, as it was named, or empty where the caller has bytes and no name: a wasm host
    /// has no path, and the line is left out of the report rather than printed blank.
    pub file: String,
    /// How it was read, which changes the scene and so belongs to the left of the claims.
    pub read: Policy,
    /// Its length, including anything past the terminator.
    pub size: usize,
    /// The header's own name bytes, kept undecoded: they are ASCII in every sample, and nothing
    /// in the format requires that.
    pub name: Vec<u8>,
    /// Where the first record begins.
    pub records_from: usize,
    /// How the walk stopped.
    pub status: Status,
    /// How many records it walked.
    pub records: usize,
    /// The offset just past the terminator: what the plug-in consumed.
    pub consumed: usize,
    /// Bytes the walk did not reach.
    pub trailing: usize,
    /// `0x00` bytes dropped to resynchronise. Each one is a byte the file had and the reader
    /// guessed about.
    pub resyncs: usize,
    /// The `'V`' level, or `None` when the file never declared one.
    pub level: Option<Level>,
    /// The level the records were read at, declared or not - which is the one the numbers under
    /// it were produced at.
    pub read_at: Level,
    /// The pages, objects and clock the records folded into.
    pub scene: Summary,
    /// Records the reader dropped, counted the way the plug-in drops them.
    pub dropped: Dropped,
    /// Objects waiting on something this build has not recovered.
    pub needs: Vec<(usize, Needs)>,
    /// The rewrite: `None` when it came back identical, and otherwise where it first stopped
    /// being identical.
    pub rewrite: Option<Difference>,
}

/// Where a rewritten file first stopped matching the bytes the walk had read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Difference {
    /// The offset. It matters more than the count: a rewrite that differs in one place is a
    /// reader that does not understand one record, and the offset says which.
    pub offset: usize,
    /// The byte the file has there. There is always one: the offsets run only as far as the file
    /// was read, and the rewrite is compared against that far and no further.
    pub was: u8,
    /// The byte this reader writes, or `None` when the rewrite ran out first - a reader that read
    /// a record and wrote nothing back for it.
    pub now: Option<u8>,
}

impl Difference {
    /// The two bytes, in the words a finding is written in.
    #[must_use]
    pub fn described(&self) -> String {
        match self.now {
            Some(now) => format!("the file has 0x{:02x}, this reader 0x{now:02x}", self.was),
            None => format!("the file has 0x{:02x} and the rewrite ends", self.was),
        }
    }
}

/// The four numbers a scene is measured by, because "does it have any frames" is the question a
/// player asks first and the one a reader can get wrong loudest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    /// The pages the file declared.
    pub pages: usize,
    /// The objects it built.
    pub objects: usize,
    /// The frames its own timing comes to.
    pub frames: usize,
    /// How long those frames hold, in centiseconds.
    pub total_cs: i32,
}

impl Check {
    /// Asks a file the questions, having already read, walked and folded it.
    ///
    /// `file` is what to call it in the report, and may be empty. `read_at` is the level the
    /// caller built the scene at, which is the only level that explains the numbers below it -
    /// `stream.level()` says whether the file said so or the caller chose.
    ///
    /// `frames` and `total_cs` come from a [`Timeline`](evan_format::plan::Timeline) that the
    /// caller built: a check meant to report a scene with no frames has to have tried to make
    /// one, and a check that did not try has no claim to report.
    #[must_use]
    pub fn of(
        file: &str,
        read: Policy,
        data: &[u8],
        stream: &Stream<'_>,
        scene: &Scene<'_>,
        frames: usize,
        total_cs: i32,
    ) -> Self {
        Self {
            file: String::from(file),
            read,
            size: data.len(),
            name: stream.header.name.to_vec(),
            records_from: stream.header.first_record_offset(),
            status: stream.status(),
            records: stream.records().len(),
            consumed: stream.end(),
            trailing: stream.trailing(data.len()),
            resyncs: stream.resyncs().len(),
            level: stream.level(),
            read_at: scene.level,
            scene: Summary {
                pages: scene.pages.len(),
                objects: scene.objects.len(),
                frames,
                total_cs,
            },
            dropped: scene.dropped,
            needs: scene.unresolved().collect(),
            // The claim is about the bytes the walk reached, so those are the only ones compared:
            // a file with a trailer is a file with bytes nobody accounted for - which is a finding
            // about the framing, counted as one - and calling the first of them "the first
            // difference in the rewrite" would name a byte the writer never claimed.
            rewrite: first_difference(
                &data[..stream.end().min(data.len())],
                &encode_stream(stream),
            ),
        }
    }

    /// What the claims came to: one sentence per claim that did not hold.
    ///
    /// These are the claims about *this build's reading* - that the walk reached the end, that
    /// the rewrite is exact, that a level was declared and understood. They are the reason the
    /// verb has an exit code and the document has an `ok`: a finding here means a report from
    /// this file might be wrong, and the caller should not trust the drawing either.
    ///
    /// What the file asked for that this build cannot do is a different kind of thing, and
    /// [`Check::notes`] says those instead. Splitting the two is what keeps the status usable:
    /// nearly every real file wants a gradient or a font, and a check that reported 1 about that
    /// would report 1 always.
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        if self.status != Status::End {
            found.push(format!(
                "no 0xff terminator: the walk ran out at 0x{:08x} of a {}-byte file",
                self.consumed, self.size
            ));
        }
        // Only worth saying when there *was* a terminator to be past: a walk that ran out of file
        // has bytes it never read, and the line above already counts them, so calling them "after
        // the terminator" would describe a byte that is not there.
        if matches!(self.status, Status::End) && self.trailing > 0 {
            found.push(format!(
                "{} byte(s) after the terminator, which the plug-in never reads and a rewrite \
                 does not write back",
                self.trailing
            ));
        }
        if self.resyncs > 0 {
            found.push(format!(
                "{} 0x00 byte(s) dropped to resynchronise - each one a byte the file had and \
                 the reader guessed about",
                self.resyncs
            ));
        }
        match self.level {
            None => found.push(format!(
                "no 'V' record, so the level is assumed: {}, which is what every other sample \
                 declares",
                self.read_at
            )),
            Some(level) if !level.is_supported() => found.push(format!(
                "level {level} is past what the plug-in accepts, so what it would have made of \
                 this file is unknown"
            )),
            Some(_) => {}
        }
        if let Some(difference) = self.rewrite {
            found.push(format!(
                "the rewrite is not byte-exact: first difference at 0x{:08x}, {}",
                difference.offset,
                difference.described()
            ));
        }
        if self.scene.frames == 0 {
            found.push(
                "no frame: the pages name no key-frame chain, so there is nothing to draw"
                    .to_string(),
            );
        }
        found
    }

    /// What the file holds that this build cannot do anything about.
    ///
    /// Facts, not failures: each one says a record asked for something - a cast's corners, a
    /// gradient's form, a font's glyphs - that is in `docs/STATUS.md` as not recovered. A reader
    /// deciding whether to believe a frame wants to see these, and a script checking a corpus for
    /// regressions wants them counted rather than acted on.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        let mut noted = Vec::new();
        if self.dropped.total() > 0 {
            noted.push(format!(
                "{} record(s) asked for something and this build did nothing - {} with no \
                 target, {} whose effect is not modelled",
                self.dropped.total(),
                self.dropped.no_target,
                self.dropped.unmodelled
            ));
        }
        if !self.needs.is_empty() {
            let mut names: Vec<&str> = self
                .needs
                .iter()
                .map(|(_, need)| text::need_name(*need))
                .collect();
            names.sort_unstable();
            names.dedup();
            noted.push(format!(
                "{} object(s) wait on something not recovered: {}",
                self.needs.len(),
                names.join(", ")
            ));
        }
        noted
    }

    /// The report a person reads, with the problems and the notes already counted.
    ///
    /// Both are parameters rather than recomputed here so that the status and the words that
    /// explain it cannot come from different runs - or, with the document below, from a different
    /// shape of the same question.
    #[must_use]
    pub fn text(&self, problems: &[String], notes: &[String]) -> String {
        let mut out = String::new();
        if !self.file.is_empty() {
            let _ = writeln!(out, "file     {}", self.file);
        }
        let _ = writeln!(out, "read     {}", text::reading(&self.read));
        let _ = writeln!(out, "size     {} bytes", self.size);
        let _ = writeln!(
            out,
            "header   \"{}\" {} bytes, records from 0x{:08x}",
            String::from_utf8_lossy(&self.name),
            self.name.len(),
            self.records_from
        );
        match self.level {
            Some(level) => {
                let _ = writeln!(
                    out,
                    "level    {level} declared, {}",
                    if level.is_supported() {
                        "and the plug-in accepts it"
                    } else {
                        "which is past what the plug-in accepts"
                    }
                );
            }
            None => {
                let _ = writeln!(
                    out,
                    "level    never declared, no 'V' record, read as {}",
                    self.read_at
                );
            }
        }
        let _ = writeln!(
            out,
            "walk     {} of {} records, {} resynchronisation(s), 0x{:08x} consumed of \
             0x{:08x}, {} byte(s) past the terminator",
            self.status.as_str(),
            self.records,
            self.resyncs,
            self.consumed,
            self.size,
            self.trailing
        );
        match &self.rewrite {
            None => {
                let _ = writeln!(
                    out,
                    "rewrite  byte-exact: {} bytes written back, none of them changed",
                    self.consumed
                );
            }
            Some(difference) => {
                let _ = writeln!(
                    out,
                    "rewrite  NOT byte-exact: 0x{:08x}, {}",
                    difference.offset,
                    difference.described()
                );
            }
        }
        let _ = writeln!(
            out,
            "scene    {} pages, {} objects, {} frames, {}",
            self.scene.pages,
            self.scene.objects,
            self.scene.frames,
            crate::duration(self.scene.total_cs),
        );
        let _ = writeln!(
            out,
            "dropped  {} in all: {} no target, {} unresolved source, {} rejected, {} unknown \
             group, {} short flags, {} short continuations, {} unmodelled",
            self.dropped.total(),
            self.dropped.no_target,
            self.dropped.unresolved_source,
            self.dropped.rejected,
            self.dropped.unknown_group,
            self.dropped.short_flag_runs,
            self.dropped.short_continuations,
            self.dropped.unmodelled,
        );
        let _ = writeln!(
            out,
            "needs    {}",
            if self.needs.is_empty() {
                "nothing, as far as this build can tell".to_string()
            } else {
                let names = self
                    .needs
                    .iter()
                    .map(|(index, need)| format!("{index}:{}", text::need_name(*need)))
                    .collect::<Vec<String>>()
                    .join(" ");
                format!("{} object(s), {}", self.needs.len(), names)
            }
        );
        if !notes.is_empty() {
            let _ = writeln!(out, "notes    {} the file asked for:", notes.len());
            for note in notes {
                let _ = writeln!(out, "         {note}");
            }
        }
        if problems.is_empty() {
            let _ = writeln!(
                out,
                "verdict  held: every claim this build makes about its own reading of this \
                 file came true"
            );
        } else {
            let _ = writeln!(
                out,
                "verdict  {} did not hold, and a report from this file may be wrong:",
                problems.len()
            );
            for problem in problems {
                let _ = writeln!(out, "         {problem}");
            }
        }
        out
    }

    /// The document a script parses: the same fields in the same words, because a script checking
    /// a corpus wants to diff the two lists rather than re-derive them from a table.
    ///
    /// This is the answer `evan check --json` gives and the answer the wasm module's `check` verb
    /// gives, which is the point: a page deciding whether to show a drawing and a build script
    /// deciding whether to fail get one document, and `"ok"` is `problems` being empty in both.
    #[must_use]
    pub fn json(&self, problems: &[String], notes: &[String]) -> String {
        let mut out = String::from("{\"eva\":1,\"verb\":\"check\",");
        let _ = write!(
            out,
            "\"file\":{},\"size\":{},\"name\":{},\"recordsFrom\":{},",
            json::bytes(self.file.as_bytes()),
            self.size,
            json::bytes(&self.name),
            self.records_from,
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
            "\"walk\":{{\"status\":\"{}\",\"records\":{},\"resyncs\":{},\"consumed\":{},\
             \"fileSize\":{},\"trailing\":{}}},",
            self.status.as_str(),
            self.records,
            self.resyncs,
            self.consumed,
            self.size,
            self.trailing
        );
        let _ = write!(
            out,
            "\"rewrite\":{},",
            self.rewrite
                .map_or("\"byte-exact\"".to_string(), |difference| {
                    format!(
                        "{{\"offset\":{},\"file\":{},\"written\":{}}}",
                        difference.offset,
                        difference.was,
                        difference
                            .now
                            .map_or("null".to_string(), |byte| byte.to_string()),
                    )
                })
        );
        let _ = write!(
            out,
            "\"scene\":{{\"pages\":{},\"objects\":{},\"frames\":{},\"totalCs\":{}}},",
            self.scene.pages, self.scene.objects, self.scene.frames, self.scene.total_cs
        );
        let _ = write!(
            out,
            "\"dropped\":{{\"total\":{},\"noTarget\":{},\"unresolvedSource\":{},\
             \"rejected\":{},\"unknownGroup\":{},\"shortFlagRuns\":{},\
             \"shortContinuations\":{},\"unmodelled\":{}}},",
            self.dropped.total(),
            self.dropped.no_target,
            self.dropped.unresolved_source,
            self.dropped.rejected,
            self.dropped.unknown_group,
            self.dropped.short_flag_runs,
            self.dropped.short_continuations,
            self.dropped.unmodelled,
        );
        let _ = write!(
            out,
            "\"needs\":[{}],",
            self.needs
                .iter()
                .map(|(index, need)| {
                    format!(
                        "{{\"object\":{},\"need\":\"{}\"}}",
                        index,
                        text::need_name(*need)
                    )
                })
                .collect::<Vec<String>>()
                .join(","),
        );
        let _ = write!(
            out,
            "\"notes\":[{}],",
            notes
                .iter()
                .map(|line| json::bytes(line.as_bytes()))
                .collect::<Vec<String>>()
                .join(","),
        );
        let _ = write!(
            out,
            "\"problems\":[{}],\"ok\":{}}}",
            problems
                .iter()
                .map(|line| json::bytes(line.as_bytes()))
                .collect::<Vec<String>>()
                .join(","),
            problems.is_empty(),
        );
        out
    }
}

/// The first offset where a rewrite stopped matching the bytes the walk had read.
///
/// `read` is what the walk consumed and `wrote` is what this reader writes back, so a rewrite that
/// comes out longer than what was read is not a disagreement about a record: on a walk that ended
/// at the terminator the two lengths are equal by construction, and on a walk that did not, the
/// extra bytes are the terminator this reader insists on writing - and `Check::problems` says that
/// in the sentence about there being no terminator at all.
///
/// Shared with [`crate::edit`] because `evan edit --self-test` asks the same question of a patched
/// file - do the bytes come back as they went in - and two implementations of "as they went in" is
/// two answers, which is the mistake [`crate::check`] was moved for. A caller whose two inputs can
/// differ in length has to count that itself: this function only ever reports a byte that disagrees.
pub(crate) fn first_difference(read: &[u8], wrote: &[u8]) -> Option<Difference> {
    let shared = read.len().min(wrote.len());
    if let Some(offset) = (0..shared).find(|offset| read[*offset] != wrote[*offset]) {
        return Some(Difference {
            offset,
            was: read[offset],
            now: Some(wrote[offset]),
        });
    }
    if wrote.len() < read.len() {
        return Some(Difference {
            offset: shared,
            was: read[shared],
            now: None,
        });
    }
    None
}
