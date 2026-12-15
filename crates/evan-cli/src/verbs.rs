// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//! The six verbs: read a file, ask the two libraries, hand back a string.
//!
//! Nothing here formats anything. Every report comes from [`evan_view`], which the wasm host,
//! the tests and a program embedding this crate all call the same way; all this module adds is
//! which report, at which moment, and where it goes.
//!
//! `edit` is the one verb that hands back bytes as well, and it hands them to the file `--output`
//! named before it returns, so that the report it gives back can say truthfully what happened to
//! them. No other verb writes a file: the five that only read hand their report to
//! `write_out` in `lib.rs`, and this one has already written where it was told to.
//!
//! Every verb that folds a scene says how it read the file - the driver mode, and whether
//! there was a container - because those two arguments change what a file holds
//! ([`crate::Policy`]). A report that left that out would be a number without a unit. `dump`
//! is the one verb that does not, and the one that therefore cannot be wrong about it: it
//! reports bytes, and bytes do not care who is reading them.

use std::fmt::Write as _;

use evan_format::edit::spec;
use evan_format::plan::{plan_at, plan_with, Timeline};
use evan_view::edit::Written;
use evan_view::{json, text};

use crate::args::{self, Command, Form, Patch};
use crate::check::Check;

/// Why a verb did not produce a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The bytes never arrived, or are not a stream. The string is the sentence a person
    /// reads, and it comes from [`crate::Failure`].
    Unreadable(String),
    /// The command line asked for a moment the file does not have - a wrong command rather
    /// than a bad file, so it shares an exit code with a typo.
    PastEnd(String),
    /// A patch that did not become a file, in either of the two ways: the words were not a patch,
    /// or the change cannot mean anything at that offset. The sentence is the kernel's own -
    /// [`evan_format::edit::spec::SpecError`] and [`evan_format::edit::EditError`] each write one,
    /// and this arm adds nothing - because a person who wrote a patch needs to know which line of
    /// it was refused, not that a program disliked it.
    ///
    /// It shares an exit code with [`Refusal::PastEnd`] for the same reason those two words are one
    /// class: the file is fine, what was asked of it was not.
    BadPatch(String),
    /// A report that ran, finished, and is not clean. [`check`] and [`edit`] reach it, and the
    /// string is the report itself: a person wants to read the findings, not be told there
    /// were some.
    Found(String),
}

impl From<crate::Failure> for Refusal {
    fn from(failure: crate::Failure) -> Self {
        Self::Unreadable(failure.to_string())
    }
}

/// Runs one command and returns the report it asked for.
pub fn run(command: &Command) -> Result<String, Refusal> {
    match command {
        Command::Info(one) => info(one),
        Command::Pages(one) => pages(one),
        Command::Dump(one) => dump(one),
        Command::Check(one) => check(one),
        Command::Frame(one) => frame(one),
        Command::Edit(one) => edit(one),
    }
}

/// What this build makes of the file.
///
/// [`text::info`] already answers that - framing, level, timing, objects, and the gap between
/// what the file asked for and what this build could honour. The one line added here says which
/// reading produced the numbers, and [`json::file`] carries the same fact in its `read` field:
/// both forms answer the same question, and neither answers it worse than the other.
pub fn info(one: &args::Report) -> Result<String, Refusal> {
    let policy = one.policy;
    let as_json = one.json;
    crate::inspect(&one.path, policy, |data, stream, scene| {
        if as_json {
            let mut made = json::file(stream, scene, data.len(), &policy.into());
            made.push('\n');
            return Ok(made);
        }
        Ok(format!(
            "{}{}",
            read_line(policy),
            text::info(stream, scene, data.len())
        ))
    })?
}

/// Every page, and the frame each one belongs to.
pub fn pages(one: &args::Report) -> Result<String, Refusal> {
    let policy = one.policy;
    crate::inspect(&one.path, policy, |_data, _stream, scene| {
        Ok(format!("{}{}", read_line(policy), text::pages(scene)))
    })?
}

/// One line per record, in file order.
///
/// This verb reports the *stream* and not a scene: it is what a person reads next to a hex
/// dump, so it folds nothing and cannot disagree with the file about what is in it. `--body`
/// adds [`text::record_body`] under each line, which is the decoder's own reading of the
/// payload and the fastest way to see that a summary left a field out. `--json` carries it
/// already, because [`json::record`] has a `body` member for every record.
pub fn dump(one: &args::Dump) -> Result<String, Refusal> {
    let policy = one.policy;
    let with_body = one.body;
    let as_json = one.json;
    crate::inspect(&one.path, policy, move |_data, stream, _scene| {
        let level = stream.level().unwrap_or(crate::DEFAULT_LEVEL);
        if as_json {
            return Ok(format!("{}\n", json::dump(stream, level, &policy.into())));
        }
        let mut out = String::new();
        for entry in stream.records() {
            let _ = writeln!(out, "{}", text::record(entry, level));
            if with_body {
                let _ = writeln!(out, "          {}", text::record_body(entry));
            }
        }
        Ok(out)
    })?
}

/// The claims this build makes about the file, tested.
///
/// The timeline is built here rather than inside [`Check`] because a file whose pages name no
/// key-frame chain is one of the things the claim is about, and a check that never tried to
/// make a timeline could not report that it failed.
///
/// The exit status comes from [`Check::problems`] and not from the text, so a report and its
/// own verdict cannot disagree with each other depending on whether `--json` was typed.
pub fn check(one: &args::Report) -> Result<String, Refusal> {
    let policy = one.policy;
    let as_json = one.json;
    let path = one.path.clone();
    let checked = crate::inspect(&one.path, policy, move |data, stream, scene| {
        let timeline = Timeline::new(scene);
        Check::of(
            &path.display().to_string(),
            policy.into(),
            data,
            stream,
            scene,
            timeline.frames.len(),
            timeline.total_cs,
        )
    })?;
    let problems = checked.problems();
    let notes = checked.notes();
    let report = if as_json {
        format!("{}\n", checked.json(&problems, &notes))
    } else {
        checked.text(&problems, &notes)
    };
    // Only a claim about the reading fails the run. What the file asked for that this build
    // cannot do is in the report and not in the status, or every file with a gradient in it
    // would exit 1 and the status would stop meaning anything.
    if problems.is_empty() {
        Ok(report)
    } else {
        Err(Refusal::Found(report))
    }
}

/// One patch, applied, and written where it was asked to be written.
///
/// The only verb that hands back bytes, and the only one that writes its `--output` itself instead
/// of leaving it to `write_out` in `lib.rs`: the report has a line saying what happened to those
/// bytes, and a report written before the write was attempted would have to guess at it.
///
/// The two ways a patch is refused - a line that is not a line, and a change that cannot mean
/// anything at this offset - come back as [`Refusal::BadPatch`] carrying the kernel's own sentence.
/// Nothing here re-words them: [`evan_view::edit::Refused`] says why, and a person holding the patch
/// needs the line and the offset more than they need a friendlier tone.
pub fn edit(one: &args::Edit) -> Result<String, Refusal> {
    let policy: evan_format::Policy = one.policy.into();
    let name = one.path.display().to_string();
    let data = crate::read(&one.path).map_err(Refusal::from)?;
    let stream = evan_format::parse(&data).map_err(|cause| {
        Refusal::from(crate::Failure::Format {
            path: one.path.clone(),
            cause,
        })
    })?;
    let made = match &one.patch {
        // The switches are one change: `spec::one` joins them into a line of the grammar, so the
        // words `--replace 0x10 --tag L --attr 4 --payload 014000f0` cannot mean one thing here and
        // another in a patch file.
        Patch::One {
            verb,
            offset,
            tag,
            attr,
            payload,
        } => {
            let change = spec::one(
                verb,
                offset,
                tag.as_deref(),
                attr.as_deref(),
                payload.as_deref(),
            )
            .map_err(|why| Refusal::BadPatch(why.to_string()))?;
            evan_view::edit::changes(
                &name,
                policy,
                &stream,
                crate::DEFAULT_LEVEL,
                &data,
                &[change],
            )
        }
        Patch::File(source) => {
            let text = crate::read_text(source).map_err(Refusal::from)?;
            evan_view::edit::patch(&name, policy, &stream, crate::DEFAULT_LEVEL, &data, &text)
        }
        Patch::Stdin => {
            let text = crate::read_stdin().map_err(Refusal::from)?;
            evan_view::edit::patch(&name, policy, &stream, crate::DEFAULT_LEVEL, &data, &text)
        }
        Patch::SelfTest => {
            evan_view::edit::self_test(&name, policy, &stream, crate::DEFAULT_LEVEL, &data)
        }
    }
    .map_err(|why| Refusal::BadPatch(why.to_string()))?;
    let mut problems = made.problems();
    let mut notes = made.notes();
    if one.report {
        // `check`'s own two lists, added to the edit's: a finding about the file a patch made is the
        // same kind of finding, in the same words, whichever verb printed it.
        let (claims, caveats) = checked(&name, one.policy, &made.patched);
        problems.extend(claims);
        notes.extend(caveats);
    }
    let written = match &one.output {
        Some(path) => {
            let bytes = crate::write_bytes(path, &made.patched).map_err(Refusal::from)?;
            Written::To {
                target: path.display().to_string(),
                bytes,
            }
        }
        None => Written::Nothing {
            ask: "--output FILE writes the patched file",
        },
    };
    let report = if one.json {
        format!("{}\n", made.json(&problems, &notes, &written))
    } else {
        made.text(&problems, &notes, &written)
    };
    if problems.is_empty() {
        Ok(report)
    } else {
        Err(Refusal::Found(report))
    }
}

/// [`Check`]'s claims about the file an edit wrote, as the two lists the edit report already has.
///
/// The lines are the ones `evan check` prints, which is the whole point of the switch: the questions
/// worth asking after a patch are the same ones worth asking before one, and a second, gentler set
/// written for an editor would be a second answer. A result that does not walk at all is reported
/// here too, in a line that says the questions could not be asked, because a `--report` that printed
/// nothing about a file that cannot be read would look like a clean bill of health.
fn checked(name: &str, policy: args::Policy, patched: &[u8]) -> (Vec<String>, Vec<String>) {
    let Ok(stream) = evan_format::parse(patched) else {
        return (
            vec![
                "the patched file is not a stream this reader can walk, so none of `check`'s \
                 claims about it could be tested"
                    .to_string(),
            ],
            Vec::new(),
        );
    };
    let mut builder = evan_format::Builder::new(
        stream.level().unwrap_or(crate::DEFAULT_LEVEL),
        policy.into(),
    );
    for record in stream.records() {
        builder.push(record);
    }
    let scene = builder.finish();
    let timeline = Timeline::new(&scene);
    let checked = Check::of(
        name,
        policy.into(),
        patched,
        &stream,
        &scene,
        timeline.frames.len(),
        timeline.total_cs,
    );
    (checked.problems(), checked.notes())
}

/// One moment, as a report, a document, or a drawing.
///
/// A moment is asked for two ways because there are two questions: `--at` is "what is on
/// screen at 120cs", which is the question a person has, and `--frame` is "what is frame 40",
/// which is the question a person checking the frame numbering has. They are refused together
/// because the answer to one is not the answer to the other.
pub fn frame(one: &args::Frame) -> Result<String, Refusal> {
    let policy = one.policy;
    let form = one.form;
    let settings = one.svg;
    let at = one.at;
    let wanted = one.frame;
    let offset = one.offset;
    let name = one.path.display().to_string();
    crate::inspect(&one.path, policy, move |_data, _stream, scene| {
        let timeline = Timeline::new(scene);
        let last = timeline.frames.len().checked_sub(1).ok_or_else(|| {
            Refusal::PastEnd(format!(
                "{name}: nothing to show. The file has {} \
                 page(s) and {} object(s), and its pages name no key-frame chain: `evan check` \
                 says what became of them",
                scene.pages.len(),
                scene.objects.len()
            ))
        })?;
        let (plan, asked) = match (at, wanted) {
            (Some(time_cs), None) => {
                let Some(found) = timeline.locate(time_cs) else {
                    return Err(Refusal::PastEnd(format!(
                        "{name}: {time_cs}cs is past the end of a show that runs {}cs over {} \
                         frames, 0 to {last}",
                        timeline.total_cs,
                        timeline.frames.len(),
                    )));
                };
                (
                    plan_at(scene, &found),
                    format!("at {time_cs}cs on the show's clock"),
                )
            }
            (None, Some(index)) => {
                if index > last {
                    return Err(Refusal::PastEnd(format!(
                        "{name}: there is no frame {index}; the show has {} of them, 0 to \
                         {last}, running {}cs",
                        timeline.frames.len(),
                        timeline.total_cs,
                    )));
                }
                (
                    plan_with(scene, index, offset),
                    format!("frame {index}, {offset}cs into it"),
                )
            }
            (None, None) => (
                plan_with(scene, 0, 0),
                "frame 0, which is where the show starts".to_string(),
            ),
            (Some(_), Some(_)) => {
                return Err(Refusal::PastEnd(
                    "give either --at or --frame, and not both".to_string(),
                ))
            }
        };

        match form {
            Form::Text => Ok(format!(
                "{}{}{}{}",
                source_line(&name),
                read_line(policy),
                shown_line(&asked),
                text::plan(&plan)
            )),
            Form::Json => {
                let mut out = json::plan(&plan);
                out.push('\n');
                Ok(out)
            }
            Form::Svg => Ok(settings.render(scene, &plan, scene.document.size)),
        }
    })?
}

/// The reading, for the two verbs whose numbers depend on it.
///
/// [`evan_view::text::read_line`] writes the sentence and the CLI only puts the label on it, so
/// that a page rendered by the wasm host and a terminal reading of the same file cannot describe
/// two different readings of it. The document form of the same fact is inside
/// [`evan_view::json::file`] and [`evan_view::json::dump`], which is why there is no helper here
/// for it.
#[must_use]
pub(crate) fn read_line(policy: crate::Policy) -> String {
    evan_view::text::read_line(&policy.into())
}

/// Which file, for the verbs that draw one.
#[must_use]
fn source_line(name: &str) -> String {
    format!("source   {name}\n")
}

/// What was asked for, which a report should say because the answer changes with it.
#[must_use]
fn shown_line(asked: &str) -> String {
    format!("shown    {asked}\n")
}
