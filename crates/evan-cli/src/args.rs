// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//! `argv`, read by hand.
//!
//! There is no argument-parser dependency here on purpose: what this crate is worth next to
//! a fifteen-year-old format is that it builds wherever a Rust compiler builds, and a parser
//! would also have decided the shape of the interface for me. The shape I want is six verbs
//! and a couple of dozen switches, which is one file.
//!
//! Nothing here opens a file: [`parse`] turns words into a [`Command`] and [`crate::run`]
//! decides what that means. A bad command line comes back as [`Parsed::Bad`] carrying the one
//! reason, and a switch that belongs to another verb is refused rather than ignored - a
//! silently ignored switch is how a person ends up reading a report that was not the one they
//! asked for.

use std::path::PathBuf;

use evan_view::svg::Svg;

/// Every command line, in the four shapes the output actually comes in.
///
/// Six verbs but four shapes: `--json` and `--output` belong to a report, `--body` to a dump, the
/// drawing switches to a frame, and the change switches to an edit. Spelling each verb its own
/// variant with the same four fields six times would only mean that a new switch has six places
/// to be forgotten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `evan info`: what this build makes of the file.
    Info(Report),
    /// `evan pages`: every page, and the frame each one belongs to.
    Pages(Report),
    /// `evan dump`: one line per record, in file order.
    Dump(Dump),
    /// `evan check`: the claims this build makes about the file, tested.
    Check(Report),
    /// `evan frame`: one moment, as a report, a document, or a drawing.
    Frame(Frame),
    /// `evan edit`: one patch, applied, and written out.
    Edit(Edit),
}

/// A file, read one way, written somewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The file to read.
    pub path: PathBuf,
    /// Emit JSON instead of the report.
    pub json: bool,
    /// Where to write the result.
    pub output: Option<PathBuf>,
    /// How the file is read, which changes what is in it.
    pub policy: Policy,
}

/// A file, dumped one record to a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dump {
    /// The file to read.
    pub path: PathBuf,
    /// Emit JSON instead of one line per record.
    pub json: bool,
    /// Print what the decoder holds for each payload, under its line.
    pub body: bool,
    /// Where to write the result.
    pub output: Option<PathBuf>,
    /// How the file is read.
    pub policy: Policy,
}

/// One moment, and what to make of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// The file to read.
    pub path: PathBuf,
    /// A moment on the show's own clock, which is how a person finds a frame.
    pub at: Option<i32>,
    /// A frame number, for when the number itself is the fact being checked.
    pub frame: Option<usize>,
    /// How far into that frame, in centiseconds. Only a numbered frame leaves the question
    /// open: a moment already says where it is.
    pub offset: i32,
    /// Which of the three renderings to produce.
    pub form: Form,
    /// The switches a drawing answers to.
    pub svg: Svg,
    /// How the file is read.
    pub policy: Policy,
    /// Where to write the result. It matters because a drawing is not a terminal, and a
    /// person piping two megabytes of text should not have to care either.
    pub output: Option<PathBuf>,
}

impl Command {
    /// The file to read, whichever verb was chosen.
    #[must_use]
    pub fn path(&self) -> &std::path::Path {
        match self {
            Self::Info(one) | Self::Pages(one) | Self::Check(one) => &one.path,
            Self::Dump(one) => &one.path,
            Self::Frame(one) => &one.path,
            Self::Edit(one) => &one.path,
        }
    }

    /// The file to write, or standard output.
    ///
    /// For `edit` this is the patched *file* and not the report, which is the one place the switch
    /// means something different than it does on the other five: a person who typed `-o fixed.eva`
    /// next to a patch wants a file the plug-in can open, and a report they can read about it on the
    /// terminal beside it.
    #[must_use]
    pub fn output(&self) -> Option<&std::path::Path> {
        match self {
            Self::Info(one) | Self::Pages(one) | Self::Check(one) => one.output.as_deref(),
            Self::Dump(one) => one.output.as_deref(),
            Self::Frame(one) => one.output.as_deref(),
            Self::Edit(one) => one.output.as_deref(),
        }
    }

    /// How the file is to be read.
    #[must_use]
    pub fn policy(&self) -> Policy {
        match self {
            Self::Info(one) | Self::Pages(one) | Self::Check(one) => one.policy,
            Self::Dump(one) => one.policy,
            Self::Frame(one) => one.policy,
            Self::Edit(one) => one.policy,
        }
    }
}

/// One patch, and where its two halves came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The file to read.
    pub path: PathBuf,
    /// Emit the JSON document instead of the report. Never the bytes: the bytes are what `--output`
    /// is for, and a document that was also a file would be two ways to be unclear about which of
    /// the two a person asked for.
    pub json: bool,
    /// Where to write the patched file.
    pub output: Option<PathBuf>,
    /// The change to make.
    pub patch: Patch,
    /// Whether to run `check`'s claims over the result as well as over the file that went in.
    pub report: bool,
    /// How the file is read, which a report states even though a splice does not depend on it.
    pub policy: Policy,
}

/// The change, in whichever of the three shapes a person had it in.
///
/// The three are not three dialects: [`evan_format::edit::spec`] reads all of them, and the one-shot
/// switches are joined into a line of the same grammar before anything else is asked. That is the
/// whole reason `evan edit` and a patch file cannot disagree about what the same words mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Patch {
    /// One change, spelled out of switches. `verb` is the switch that was typed, and the three
    /// `Option`s are `None` when their switch was not - which is how a `--payload` given with
    /// `--remove` reaches the parser as the stray field it is rather than being dropped here.
    One {
        /// `remove`, `replace` or `insert-after`, whichever was typed.
        verb: &'static str,
        /// The offset, in whatever spelling was typed: `0x`-hex or decimal.
        offset: String,
        /// The tag: `'L'`, `L`, or `0x4c`.
        tag: Option<String>,
        /// The attribute byte, in the same two spellings.
        attr: Option<String>,
        /// The payload, as hex pairs, or `-` for none.
        payload: Option<String>,
    },
    /// A file of lines, as `--patch FILE` named it.
    File(PathBuf),
    /// Standard input, which is what `--patch -` asks for. Spelled as its own arm because a file
    /// literally called `-` is a thing a person can have in a directory, and a program that read it
    /// by accident would be patching a file nobody meant.
    Stdin,
    /// Every record in the file, written over itself. `--self-test`.
    SelfTest,
}

/// Which of the three renderings of the same facts to produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Form {
    /// The report a person reads.
    #[default]
    Text,
    /// The document a script parses.
    Json,
    /// The drawing.
    Svg,
}

/// How the file is to be read: the two arguments the plug-in's own caller passes.
///
/// They are on every verb because they change the answer every verb gives. `'B`', `'I`',
/// `'S`', `'Z`' and `'D`' all look at the driver mode (`dispatcher:305`, `:331`, `:473`,
/// `:792`, `:873`), and a caller with nothing to attach objects to stops a key-frame chain
/// dead (`functions/0x10003d60.c:22`), so one file can hold a different number of objects
/// depending on who is reading it. A report that did not say which reading produced it would
/// be a fact without a source, which is why [`crate::run`] prints it above every one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// The dispatcher's seventh argument.
    pub driver_mode: u8,
    /// Whether objects have something to be attached to.
    pub has_container: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            driver_mode: 0,
            has_container: true,
        }
    }
}

impl From<Policy> for evan_format::Policy {
    fn from(policy: Policy) -> Self {
        Self {
            driver_mode: policy.driver_mode,
            has_container: policy.has_container,
            ..Self::default()
        }
    }
}

impl std::fmt::Display for Policy {
    /// The one sentence [`evan_view::text::reading`] writes, because the report that begins with
    /// it and the drawing that came from the same reading have to say it the same way.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", evan_view::text::reading(&(*self).into()))
    }
}

/// What a command line came to: a command, or something to print instead of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    /// A command to run.
    Command(Command),
    /// The usage page, asked for or given because nothing else was.
    Help,
    /// The version.
    Version,
    /// A command line this program does not understand, with the one reason.
    Bad(String),
}

/// Every switch, and the verbs it is worth anything on.
///
/// One table, because the mistake it prevents is the same everywhere: a switch accepted on a
/// verb that would quietly ignore it. The last three switches are the ones every verb reads - where
/// the bytes go, and how the file is read - and they spell all six verbs out rather than grow a case
/// of their own for "all of them".
const SWITCHES: &[(&str, &[&str])] = &[
    ("json", &["info", "dump", "check", "frame", "edit"]),
    ("svg", &["frame"]),
    ("body", &["dump"]),
    ("at", &["frame"]),
    ("frame", &["frame"]),
    ("offset", &["frame"]),
    ("points", &["frame"]),
    ("bounds", &["frame"]),
    ("alpha", &["frame"]),
    ("named-only", &["frame"]),
    ("remove", &["edit"]),
    ("replace", &["edit"]),
    ("insert-after", &["edit"]),
    ("tag", &["edit"]),
    ("attr", &["edit"]),
    ("payload", &["edit"]),
    ("patch", &["edit"]),
    ("self-test", &["edit"]),
    ("report", &["edit"]),
    (
        "output",
        &["info", "pages", "dump", "check", "frame", "edit"],
    ),
    (
        "driver-mode",
        &["info", "pages", "dump", "check", "frame", "edit"],
    ),
    (
        "no-container",
        &["info", "pages", "dump", "check", "frame", "edit"],
    ),
];

/// Which verbs a switch means anything to, or `None` for a name the table does not have.
fn verbs_for(name: &str) -> Option<&'static [&'static str]> {
    SWITCHES
        .iter()
        .find(|entry| entry.0 == name)
        .map(|entry| entry.1)
}

/// The table itself: every switch, and the verbs that read it.
///
/// It is public for one reason, which `tests/cli.rs` carries out: a usage page that has drifted
/// away from the parser is worse than no usage page, and the only way to know that has not
/// happened is to check every name here appears in [`USAGE`] next to every verb it lists it
/// under.
#[must_use]
pub fn switches() -> &'static [(&'static str, &'static [&'static str])] {
    SWITCHES
}

/// The six verbs, in the order the usage page lists them.
///
/// Public for the same reason as [`switches`]: a switch that says it belongs to a verb that
/// does not exist is the same kind of lie.
pub const VERBS: &[&str] = &["info", "pages", "dump", "check", "frame", "edit"];

/// The usage page.
///
/// One string constant, because a person comparing two releases should see the whole
/// interface in one place - and because `tests/cli.rs` checks that every switch in
/// [`SWITCHES`] appears here and that every verb in it exists, which is what keeps the page
/// from drifting away from the parser.
pub const USAGE: &str = "\
evan - Extended Vector Animation, natively.

EVA / Extended Vector Animation is a format introduced by Sharp; this project is an
independent implementation and is not affiliated with or endorsed with Sharp.

USAGE:
    evan <command> [OPTIONS] FILE

COMMANDS:
    info      what this build makes of the file: framing, level, time, objects, gaps
    pages     every page, and the frame each one belongs to
    dump      one line per record, in file order
    check     test what this build claims: framing, and a byte-exact rewrite
    frame     one moment, as a report, a JSON document, or an SVG drawing
    edit      apply a patch to the file's records, and say what came out

OPTIONS:
    --json              emit JSON instead of the report   (info, dump, check, frame, edit)
    --svg               emit a drawing instead of the report   (frame)
    --body              print what the decoder holds for each payload   (dump)
    --at CS             the moment to show, in centiseconds   (frame)
    --frame N           the frame to show, by number   (frame)
    --offset CS         how far into a numbered frame, default 0   (frame)
    --points            mark every blended vertex   (frame, with --svg)
    --bounds            draw each item's box instead of its shape   (frame, with --svg)
    --alpha             apply the fourth colour byte as opacity   (frame, with --svg)
    --named-only        draw only the frame's own page's objects   (frame, with --svg)
    --remove OFFSET     take out the record that starts at an offset   (edit)
    --replace OFFSET    write a record over the one at an offset   (edit)
    --insert-after OFFSET  put a new record after the one at an offset   (edit)
    --tag TAG           the tag of the record to write, as L, 'L' or 0x4c   (edit)
    --attr N            the attribute byte of the record to write   (edit)
    --payload HEX       its payload, in hex pairs, or - for none   (edit)
    --patch FILE        read the changes from a file, or - for standard input   (edit)
    --self-test         write every record over itself, and see whether the file comes back   (edit)
    --report            test what this build claims about the patched file as well   (edit)
    --output FILE       write there, not to standard output; -o   (all six commands)
    --driver-mode N     the dispatcher's seventh argument, default 0   (all six commands)
    --no-container      read as a caller with nothing to attach objects to   (all six commands)

    --help, -h          this page
    --version, -V       the version

PATCHES:
    A change is one line of three: `remove 0x20`, `replace 0x2c 'L' 4 014000f0`, or
    `insert-after 0x2c 'L' 4 014000f0`. An offset and an attribute may be `0x`-hex or decimal; a
    payload is hex digits in pairs, or `-` when the record has none; a line that begins with `#`
    is a comment. The order the lines come in carries no meaning, because every one of them is
    read against the offsets the file already has and not against the offsets a line before it
    gave it.

    `evan edit FILE --remove 0x20 -o fixed.eva` and a file saying `remove 0x20` are the same
    change: the switches are joined into one line of this grammar, so nothing is parsed twice.
    `--payload`, and not `--body`, because `--body` already means something else on `dump`.

TIME:
    Every duration is centiseconds, because that is the unit a 'P' record stores. A file never
    says how many centiseconds make one frame of playback - the plug-in's timer interval was
    never recovered - so no rate is assumed and none is printed.

COORDINATES:
    Every coordinate is in sixteenths of a pixel, the unit the format stores its own points in.
    An SVG's viewBox is in it too, and only its width and height are in pixels.

WHAT IS NOT HERE:
    A file that asks for a gradient, a cast, an effect, an overlay, a font, or a decoded
    picture is reported with what it holds and a note saying what is missing. Nothing is
    invented to fill a gap: see `evan check`, and `docs/STATUS.md` in the source.

EXIT CODES:
    0  the command ran
    1  check, or edit --self-test --report, found a claim about this build's own reading that did
       not hold
    2  the command line, a moment past the end of the show, or a patch this file will not take
    3  the file, or the patch file, could not be read, or is not EVA

WHAT AN EDIT DOES NOT DO:
    It splices records and rewrites nothing else. A file whose records count objects by their
    position in a list - the five that copy one - keeps counting what it counted, so adding a
    record upstream of one of them makes its number mean the next object along; the report says
    how many are downstream rather than letting it pass. A record added this way is not numbered
    into the source offsets an earlier record holds, and `undo` of an edit is a second patch and
    not a rewind: see docs/format/editing.md.
";

/// The version line.
#[must_use]
pub fn version() -> String {
    format!("evan {}", env!("CARGO_PKG_VERSION"))
}

/// Reads a command line. `args` is everything after the program's own name.
#[must_use]
pub fn parse(args: &[&str]) -> Parsed {
    let Some(verb) = args.first() else {
        return Parsed::Help;
    };
    let verb: &str = verb;
    match verb {
        "-h" | "--help" | "help" => return Parsed::Help,
        "-V" | "--version" | "version" => return Parsed::Version,
        _ => {}
    }

    let mut state = State::default();
    let mut rest = args[1..].iter();
    while let Some(word) = rest.next() {
        let argument: &str = word;
        // The four switches that take a number accept `--name=12` and `--name 12`.
        if let Some((name, inline)) = split_value(argument) {
            let text = match inline {
                Some(text) => text.to_string(),
                None => match rest.next() {
                    Some(next) => (*next).to_string(),
                    None => return Parsed::Bad(format!("--{name} needs a value")),
                },
            };
            if let Err(why) = state.value(name, &text) {
                return Parsed::Bad(why);
            }
            state.given.push(name);
            continue;
        }
        if argument == "-o" || argument == "--output" {
            let Some(next) = rest.next() else {
                return Parsed::Bad("--output needs a file name".to_string());
            };
            state.output = Some(PathBuf::from(*next));
            state.given.push("output");
            continue;
        }
        // The one positional argument. Anything that does not start with '-' is the file,
        // which is why a file called `-weird.eva` has to be written `./-weird.eva`.
        if state.path.is_none() && !argument.starts_with('-') {
            state.path = Some(PathBuf::from(argument));
            continue;
        }
        match argument {
            "--json" => state.json = true,
            "--svg" => state.drawing = true,
            "--body" => state.body = true,
            "--self-test" => state.self_test = true,
            "--report" => state.report = true,
            "--points" => state.svg.show_points = true,
            "--bounds" => state.svg.show_bounds = true,
            "--alpha" => state.svg.use_alpha = true,
            "--named-only" => state.svg.named_only = true,
            "--no-container" => state.policy.has_container = false,
            "--help" | "-h" => return Parsed::Help,
            other if other.starts_with('-') => {
                return Parsed::Bad(format!(
                    "unknown switch {other}; --help lists the ones this program reads"
                ));
            }
            other => {
                return Parsed::Bad(format!(
                    "a second file, {other}: this program reads one file, named after the \
                     command"
                ));
            }
        }
        if let Some(name) = name_of(argument) {
            state.given.push(name);
        }
    }
    state.build(verb)
}

/// The name a switch is known by in [`SWITCHES`], or `None` if it is not a switch at all.
///
/// The parser has already refused anything unknown, so `None` here means a flag was added to
/// the match above without being added to the table - which is the one way a switch could end
/// up accepted on a verb that ignores it, and why the two are looked up by the same line.
fn name_of(argument: &str) -> Option<&'static str> {
    let name = argument.trim_start_matches('-');
    SWITCHES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|entry| entry.0)
}

/// `--name=value`, or a bare `--name` waiting for the next argument.
fn split_value(argument: &str) -> Option<(&'static str, Option<&str>)> {
    let (name, inline): (&str, Option<&str>) = match argument.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (argument, None),
    };
    match name {
        "--at" => Some(("at", inline)),
        "--frame" => Some(("frame", inline)),
        "--offset" => Some(("offset", inline)),
        "--driver-mode" => Some(("driver-mode", inline)),
        "--remove" => Some(("remove", inline)),
        "--replace" => Some(("replace", inline)),
        "--insert-after" => Some(("insert-after", inline)),
        "--tag" => Some(("tag", inline)),
        "--attr" => Some(("attr", inline)),
        "--payload" => Some(("payload", inline)),
        "--patch" => Some(("patch", inline)),
        _ => None,
    }
}

/// The middle state of [`parse`]: switches collected, the verb not yet asked for its file.
// One bool per switch that changes what a run does on its own, because a switch that is legal by
// itself does not want an enum with a variant per combination - and the refusals want to be able to
// name the two switches that clashed, which a merged field could not do.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Default)]
struct State {
    /// The one positional argument.
    path: Option<PathBuf>,
    json: bool,
    drawing: bool,
    body: bool,
    at: Option<i32>,
    frame: Option<usize>,
    offset: i32,
    output: Option<PathBuf>,
    svg: Svg,
    policy: Policy,
    /// Which of the three change switches was typed, and the offset it was given. `--remove 0x20`
    /// and `--replace 0x20` are the same shape - a verb and an offset - so one field holds either,
    /// and a command line with both is refused rather than decided.
    change: Option<Change>,
    /// The three fields a change other than a removal needs, as the words that typed them: the
    /// parser that reads them belongs to the format, and this file does not get a second one.
    tag: Option<String>,
    attr: Option<String>,
    payload: Option<String>,
    /// What `--patch` named: a file, or `-` for standard input.
    patch: Option<String>,
    self_test: bool,
    report: bool,
    /// Every switch the person actually typed, so that a switch in the wrong place can name
    /// the verb it belongs to. A `bool` cannot tell "not given" from "given as false", and
    /// that difference is the whole error message.
    given: Vec<&'static str>,
}

/// One of `--remove`, `--replace` or `--insert-after`, with the offset it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    /// The switch's own name, which is the verb the patch grammar reads.
    verb: &'static str,
    /// The offset, exactly as typed.
    offset: String,
}

impl State {
    /// Stores one switch that takes a value, in the type its name implies.
    ///
    /// The four that name a number are read here, because a moment and a driver mode are this
    /// program's own business. The seven that name a change are kept exactly as typed: an offset in
    /// a patch means what [`evan_format::edit::spec`] says it means, and a second reader of `0x20`
    /// in this file would be a second answer to the same question.
    fn value(&mut self, name: &'static str, text: &str) -> Result<(), String> {
        match name {
            "at" | "offset" | "frame" | "driver-mode" => return self.number(name, text),
            "remove" | "replace" | "insert-after" => return self.change(name, text),
            "tag" => self.tag = Some(text.to_string()),
            "attr" => self.attr = Some(text.to_string()),
            "payload" => self.payload = Some(text.to_string()),
            "patch" => self.patch = Some(text.to_string()),
            other => return Err(format!("--{other} takes no value")),
        }
        Ok(())
    }

    /// Records which of the three change switches was typed.
    ///
    /// Two of them is a refused command line and not a patch with two changes, because a person who
    /// typed `--remove 0x10 --replace 0x20` meant one of the two and cannot tell from the report
    /// which one this program guessed. Two changes are a `--patch` file.
    fn change(&mut self, verb: &'static str, text: &str) -> Result<(), String> {
        if let Some(other) = &self.change {
            return Err(format!(
                "--{verb} after --{}: a command line makes one change, and a --patch FILE makes \
                 as many as you like",
                other.verb
            ));
        }
        self.change = Some(Change {
            verb,
            offset: text.to_string(),
        });
        Ok(())
    }

    /// Asks the four ways of naming a change which one was meant.
    ///
    /// Named rather than `patch`, which is also the field `--patch` filled: the field is one of the
    /// four answers and this decides between all of them.
    ///
    /// They are refused against each other here, and not remembered and quietly ranked, for the same
    /// reason a switch on the wrong verb is refused: the report of a run that guessed looks exactly
    /// like the report of the run that was asked for.
    fn asked_for(&self) -> Result<Patch, String> {
        let fields = self.given_fields();
        if self.self_test {
            if self.change.is_some() || self.patch.is_some() {
                return Err(
                    "--self-test writes every record over itself: give it alone, or name the \
                     change you meant"
                        .to_string(),
                );
            }
            if !fields.is_empty() {
                return Err(format!(
                    "--self-test writes every record over itself, so {} has nothing to say here",
                    fields.join(", ")
                ));
            }
            if self.output.is_some() {
                return Err(
                    "--self-test reads the file you gave it and writes nothing: it is the claim \
                     that the file comes back, not a way to rewrite it"
                        .to_string(),
                );
            }
            return Ok(Patch::SelfTest);
        }
        if let Some(source) = &self.patch {
            if let Some(one) = &self.change {
                return Err(format!(
                    "--patch reads a change from a file, and --{} writes one on the command \
                     line: a command line is one patch",
                    one.verb
                ));
            }
            if !fields.is_empty() {
                return Err(format!(
                    "--patch FILE and {} are two ways to say one change: give the file, or give \
                     the change",
                    fields.join(", ")
                ));
            }
            return Ok(if source == "-" {
                Patch::Stdin
            } else {
                Patch::File(PathBuf::from(source))
            });
        }
        match &self.change {
            Some(one) => Ok(Patch::One {
                verb: one.verb,
                offset: one.offset.clone(),
                tag: self.tag.clone(),
                attr: self.attr.clone(),
                payload: self.payload.clone(),
            }),
            None => Err(
                "no change: evan edit takes --remove, --replace or --insert-after with an \
                 offset, or --patch FILE, or --self-test"
                    .to_string(),
            ),
        }
    }

    /// The change fields that carry a value, in the order a message should list them.
    ///
    /// Carrying a value is the same as being typed, because the parser refuses `--tag` with nothing
    /// after it before this is ever asked; it is the fill and not the typing that the refusals about
    /// a command line want to name.
    fn given_fields(&self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.tag.is_some() {
            names.push("--tag");
        }
        if self.attr.is_some() {
            names.push("--attr");
        }
        if self.payload.is_some() {
            names.push("--payload");
        }
        names
    }

    /// Stores one of the four numeric switches, with the type its name implies.
    fn number(&mut self, name: &str, text: &str) -> Result<(), String> {
        match name {
            "at" => {
                self.at = Some(text.parse::<i32>().map_err(|_| {
                    format!(
                        "--at {text}: a moment is a whole number of \
                                              centiseconds"
                    )
                })?);
            }
            "offset" => {
                self.offset = text.parse::<i32>().map_err(|_| {
                    format!("--offset {text}: an offset is a whole number of centiseconds")
                })?;
            }
            "frame" => {
                self.frame = Some(
                    text.parse::<usize>()
                        .map_err(|_| format!("--frame {text}: a frame number is not negative"))?,
                );
            }
            "driver-mode" => {
                let wide = text
                    .parse::<u32>()
                    .map_err(|_| format!("--driver-mode {text}: a driver mode is a byte"))?;
                let Ok(narrow) = u8::try_from(wide) else {
                    return Err(format!("--driver-mode {text}: it does not fit in a byte"));
                };
                self.policy.driver_mode = narrow;
            }
            other => return Err(format!("--{other} takes no value")),
        }
        Ok(())
    }

    /// Asks the verb for its command, once every argument has been placed.
    fn build(self, verb: &str) -> Parsed {
        // Asked before the verb table, because "which of the three outputs?" is the first
        // question a command line answers, and the answer is the same for every verb: one.
        if self.json && self.drawing {
            return Parsed::Bad("--json and --svg choose two different outputs".to_string());
        }
        for name in &self.given {
            if let Some(verbs) = verbs_for(name) {
                if !verbs.contains(&verb) {
                    return Parsed::Bad(format!(
                        "--{name} means something to {}, and you gave it to {verb}",
                        verbs.join(", ")
                    ));
                }
            }
        }
        // The four switches that change how a frame is *drawn* are accepted with `--svg` and
        // refused without it. A text report with `--points` in the command line would otherwise
        // look like a report that had been asked to mark its vertices, which is the same
        // untestable state as a switch on a verb that ignores it.
        if !self.drawing {
            for name in ["points", "bounds", "alpha", "named-only"] {
                if self.given.contains(&name) {
                    return Parsed::Bad(format!(
                        "--{name} changes a drawing: give --svg with it, or drop it"
                    ));
                }
            }
        }
        if self.at.is_some() && self.frame.is_some() {
            return Parsed::Bad("give either --at or --frame, and not both".to_string());
        }
        if self.at.is_some() && self.offset != 0 {
            return Parsed::Bad(
                "--at is already a moment on the clock: --offset only says how far into a \
                 numbered frame you want to be"
                    .to_string(),
            );
        }
        // The four ways of naming a change are asked for here, while every field is still in place:
        // which one was typed is a question about the whole command line, and the answer is wanted
        // before the file is moved out of `self`. A command line that names no change is refused
        // before it is refused for having no file, because the change is the half a person is more
        // likely to have mistyped.
        let asking = match verb {
            "edit" => match self.asked_for() {
                Ok(patch) => Some(patch),
                Err(why) => return Parsed::Bad(why),
            },
            _ => None,
        };
        let Some(path) = self.path else {
            return Parsed::Bad(format!("no file named: evan {verb} [OPTIONS] FILE"));
        };
        let form = if self.drawing {
            Form::Svg
        } else if self.json {
            Form::Json
        } else {
            Form::Text
        };
        let output = self.output;
        let policy = self.policy;
        let built = match verb {
            "info" => Ok(Command::Info(Report {
                path,
                json: self.json,
                output,
                policy,
            })),
            "pages" => Ok(Command::Pages(Report {
                path,
                json: false,
                output,
                policy,
            })),
            "dump" => Ok(Command::Dump(Dump {
                path,
                json: self.json,
                body: self.body,
                output,
                policy,
            })),
            "check" => Ok(Command::Check(Report {
                path,
                json: self.json,
                output,
                policy,
            })),
            "frame" => Ok(Command::Frame(Frame {
                path,
                at: self.at,
                frame: self.frame,
                offset: self.offset,
                form,
                svg: self.svg,
                policy,
                output,
            })),
            "edit" => Ok(Command::Edit(Edit {
                path,
                json: self.json,
                output,
                // Unwrapped where it was asked for: by here, `verb` being `edit` means the answer
                // was either a patch or a refusal that already went back.
                patch: asking.expect("asked for above, for this verb only"),
                report: self.report,
                policy,
            })),
            other => Err(format!(
                "unknown command {other}; --help lists the six this program has"
            )),
        };
        match built {
            Ok(command) => Parsed::Command(command),
            Err(why) => Parsed::Bad(why),
        }
    }
}
