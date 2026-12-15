// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//! `evan` - a reader, a checker and a renderer for EVA (Extended Vector Animation), the
//! vector animation format Sharp introduced.
//!
//! ```text
//! evan info  9vae-00wara.eva
//! evan frame 9vae-00wara.eva --at 120 --svg -o frame-120.svg
//! ```
//!
//! ## What this crate is, and is not
//!
//! It is the front door to two libraries: [`evan_format`] answers what the bytes are, and
//! [`evan_view`] renders them as text, JSON or SVG. Neither of them prints anything - that is
//! the arrangement the core is testable by, and the reason [`crate::run`] returns a string
//! instead of calling `println!`. Anything that wants to show an EVA file a different way
//! calls the same two libraries.
//!
//! It is not a player. There is no clock here, no window, and no decoded picture: the
//! plug-in's timer interval was never recovered, so a file's own centiseconds are all the
//! timing anyone can honestly show. See `docs/STATUS.md` for what is recovered and what is
//! not.
//!
//! ## The six verbs
//!
//! [`args::USAGE`] is the list, and `tests/cli.rs` checks that it matches what
//! [`crate::parse`] accepts. The reason all six exist, rather than one `--verbose` switch:
//! `check` is the one that says whether this build can be trusted with the file at all, and a
//! command that reports its own doubts should not be the same command that draws a pretty
//! picture. The sixth, [`crate::args::Command::Edit`], is there for a different reason again: it
//! is the only verb whose `--output` names a file of bytes rather than a file of report, which is
//! why the parser refuses its change switches on the other five.
//!
//! ## Reading order
//!
//! [`crate::parse`] for the command line, [`crate::run`] for what each command does, and
//! [`evan_view::check`] for the claims that get tested.

pub mod args;
pub mod verbs;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

pub use args::{parse, Command, Form, Parsed, Policy};

pub use check::Check;
/// The claims, and the report and document that state them.
///
/// Re-exported rather than spelled out here, and it used to be spelled out here: the wasm host
/// needs the same answer to "should I believe this?", and while each front door had its own list
/// of claims they drifted - the command counted a scene with no frames and an assumed level, the
/// module did not, so one file could be clean at a terminal and refused in a page. One [`Check`]
/// is the only way an exit code and an `"ok"` field keep meaning the same thing.
pub use evan_view::check;

/// The exit status, as the four numbers the usage page promises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// The command ran.
    Ok,
    /// `check`, or `edit`'s own claims, found something.
    Found,
    /// The command line, a moment past the end of the show, or a patch this file would not take.
    ///
    /// One number for all three, because from where a person stands they are the same finding: the
    /// file is fine and what was asked of it was not. A script that needs to know which of the three
    /// it got should read the sentence, which names the switch, the moment or the patch line.
    Usage,
    /// A file this program was asked to read, or to write, and could not.
    Unreadable,
}

impl Code {
    /// The number to hand the shell.
    #[must_use]
    pub fn value(self) -> i32 {
        match self {
            Self::Ok => 0,
            Self::Found => 1,
            Self::Usage => 2,
            Self::Unreadable => 3,
        }
    }
}

/// What running the program produced: a status, and the two streams.
///
/// Strings rather than writers, because a test of a command-line tool should read what a
/// person would read, and because a verb that has to write to a `dyn Write` cannot also be
/// called by a test that wants the text. The binary writes these out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The status to exit with.
    pub code: Code,
    /// What belongs on standard output.
    pub out: String,
    /// What belongs on standard error.
    pub err: String,
}

impl Outcome {
    /// A report that worked.
    fn ok(out: impl Into<String>) -> Self {
        Self {
            code: Code::Ok,
            out: out.into(),
            err: String::new(),
        }
    }

    /// A report that ran and found the file wanting. `check` reaches it, and so does `edit` when its
    /// patch did not leave the file it was meant to leave; the other verbs report what they found
    /// *inside* their own output instead, because a person asking for a frame is not asking whether
    /// the frame is well-formed.
    fn found(out: impl Into<String>) -> Self {
        Self {
            code: Code::Found,
            out: out.into(),
            err: String::new(),
        }
    }

    /// A command line that has no answer.
    ///
    /// Every message that goes to standard error ends with a newline, because these are the
    /// strings a person reads at a shell prompt and a last line without one runs the prompt
    /// into the sentence.
    fn usage(err: impl Into<String>) -> Self {
        Self {
            code: Code::Usage,
            out: String::new(),
            err: ended(err),
        }
    }

    /// A file this program cannot read.
    fn unreadable(err: impl Into<String>) -> Self {
        Self {
            code: Code::Unreadable,
            out: String::new(),
            err: ended(err),
        }
    }
}

/// The same text, with exactly one newline at the end.
fn ended(text: impl Into<String>) -> String {
    let mut text = text.into();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// Runs a command line. `args` is everything after the program's own name.
///
/// Every verb reads its file here, at the last moment, so that a bad command line is refused
/// before anything is opened.
#[must_use]
pub fn run(args: &[&str]) -> Outcome {
    match parse(args) {
        Parsed::Help => Outcome {
            code: Code::Ok,
            out: args::USAGE.to_string(),
            err: String::new(),
        },
        Parsed::Version => Outcome::ok(format!("{}\n", args::version())),
        Parsed::Bad(why) => Outcome::usage(format!("{why}\n\ntry --help")),
        Parsed::Command(command) => act(&command),
    }
}

/// Runs one command. Split from [`run`] so a test can build a [`Command`] directly.
fn act(command: &Command) -> Outcome {
    match verbs::run(command) {
        // `edit` has already written what it was told to write: its `--output` is the patched file,
        // and the verb wrote those bytes before it formatted the report, because the report says how
        // many there were. Every other verb's `--output` is the report itself, which is what
        // `write_out` writes.
        Ok(report) if matches!(command, Command::Edit(_)) => Outcome::ok(report),
        Ok(report) if command.output().is_some() => write_out(command, &report),
        Ok(report) => Outcome::ok(report),
        Err(verbs::Refusal::Unreadable(why)) => Outcome::unreadable(why),
        // A patch that was read and refused, and a record that is not where the patch said one
        // begins, are one finding to a person holding a command line: the file is fine and what was
        // asked of it was not. They share the exit code, so they share the arm and the sentence.
        Err(verbs::Refusal::PastEnd(why) | verbs::Refusal::BadPatch(why)) => Outcome::usage(why),
        Err(verbs::Refusal::Found(report)) => Outcome::found(report),
    }
}

/// Writes a report where the person asked for it, because a drawing is not a terminal.
///
/// The report itself goes to the file and nothing but its name and length goes to standard
/// output, so that `evan frame --svg -o f.svg && less f.svg` says what happened without also
/// filling the terminal with the thing that was just written down.
fn write_out(command: &Command, report: &str) -> Outcome {
    let path = command
        .output()
        .expect("only called when --output was given");
    match crate::write_bytes(path, report.as_bytes()) {
        Ok(bytes) => Outcome::ok(format!("{} {bytes} bytes\n", path.display())),
        Err(why) => Outcome::unreadable(why.to_string()),
    }
}

/// A file this program was asked to read and could not.
///
/// The two kinds are kept apart because the fixes are different: one is a `chmod` or a typo,
/// the other is a file that is not EVA and a bug report against this reader.
#[derive(Debug)]
pub enum Failure {
    /// The bytes never arrived.
    Io {
        /// What was opened.
        path: PathBuf,
        /// What the operating system said.
        cause: io::Error,
    },
    /// The bytes arrived and are not a stream this reader can walk.
    Format {
        /// What was read.
        path: PathBuf,
        /// What the walk said.
        cause: evan_format::Error,
    },
    /// A file this program was asked to make and could not. Kept apart from [`Failure::Io`] because
    /// the message a person needs is the other tense: one is "I could not look at it", this is "I
    /// could not put it there", and the second one is worth more bytes - a patch that was refused
    /// because the output could not be written is a patch that did not happen.
    Writing {
        /// What was to be written.
        path: PathBuf,
        /// What the operating system said.
        cause: io::Error,
    },
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, cause } => write!(f, "cannot read {}: {cause}", path.display()),
            Self::Format { path, cause } => write!(
                f,
                "{} is not a stream this reader can walk: {cause}",
                path.display()
            ),
            Self::Writing { path, cause } => write!(f, "cannot write {}: {cause}", path.display()),
        }
    }
}

impl std::error::Error for Failure {}

/// Reads a file, the one place in this crate that reads a disk.
pub(crate) fn read(path: &Path) -> Result<Vec<u8>, Failure> {
    std::fs::read(path).map_err(|cause| Failure::Io {
        path: path.to_path_buf(),
        cause,
    })
}

/// Reads a patch file.
///
/// A file of records is bytes and a file of changes is text, so this is the one read that insists on
/// UTF-8. A patch that is not valid UTF-8 is refused as the unreadable file it is, and not patched
/// from whatever the bytes could be coaxed into saying: a change nobody can read back is not a
/// change.
pub(crate) fn read_text(path: &Path) -> Result<String, Failure> {
    let bytes = read(path)?;
    String::from_utf8(bytes).map_err(|cause| Failure::Io {
        path: path.to_path_buf(),
        cause: io::Error::new(io::ErrorKind::InvalidData, cause.utf8_error()),
    })
}

/// Reads a patch from standard input, which is what `--patch -` asks for.
///
/// The name of the thing that failed is `-`, which is what a person typed and what a shell calls it.
pub(crate) fn read_stdin() -> Result<String, Failure> {
    use std::io::Read as _;
    let mut text = String::new();
    io::stdin()
        .read_to_string(&mut text)
        .map_err(|cause| Failure::Io {
            path: PathBuf::from("-"),
            cause,
        })?;
    Ok(text)
}

/// Writes bytes to a file, and says how many went.
///
/// Bytes and not a `&str`, because this is where a patched file is written and a patched file is not
/// text: a report goes out through [`write_out`] and this is the other kind of thing.
pub(crate) fn write_bytes(path: &Path, bytes: &[u8]) -> Result<usize, Failure> {
    std::fs::write(path, bytes)
        .map(|()| bytes.len())
        .map_err(|cause| Failure::Writing {
            path: path.to_path_buf(),
            cause,
        })
}

/// Reads a file, walks it, folds it into a scene, and hands all three to `f`.
///
/// The shape exists because of one borrow: the stream points into the bytes, and the scene
/// points into the stream, so a function that read a file and returned the pair would have to
/// return a self-referential struct. Passing a continuation instead keeps all three borrows
/// inside one stack frame - and every verb is then one call, which is also why none of them
/// can forget to read the file the same way.
///
/// The scene is built from [`evan_format::Builder`] with the caller's [`Policy`], so the
/// report and the drawing are known to be reading the file the same way.
pub(crate) fn inspect<T>(
    path: &Path,
    policy: Policy,
    f: impl FnOnce(&[u8], &evan_format::Stream<'_>, &evan_format::Scene<'_>) -> T,
) -> Result<T, Failure> {
    let data = read(path)?;
    let stream = evan_format::parse(&data).map_err(|cause| Failure::Format {
        path: path.to_path_buf(),
        cause,
    })?;
    let mut builder =
        evan_format::Builder::new(stream.level().unwrap_or(DEFAULT_LEVEL), policy.into());
    for record in stream.records() {
        builder.push(record);
    }
    let scene = builder.finish();
    Ok(f(&data, &stream, &scene))
}

/// The level a stream with no `'V`' record is read at.
///
/// The plug-in leaves `doc+0x16c` at whatever its allocator gave it, and every sample that has
/// no `'V`' record is one the others say was written by the same tool, so `0x0100` is the
/// reading that matches them. `crates/evan/tests/corpus.rs` reads it the same way, and
/// [`crate::check`] reports it as a finding rather than letting it pass unnoticed.
///
/// Public because `crates/evan-wasm` assumes the same level for the same reason, and the only
/// way to know two crates still agree is to have one of them check.
pub const DEFAULT_LEVEL: evan_format::Level = evan_format::Level(0x0100);
