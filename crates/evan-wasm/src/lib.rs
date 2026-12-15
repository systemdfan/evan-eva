// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//! EVA in a wasm host: bytes in, one JSON document out.
//!
//! This crate adds no understanding of the format. It is the narrowest possible boundary between
//! [`evan_format`], which knows what the bytes are, and a host that is not Rust: five exported
//! functions, four of which are memory and a version, and one of which does the work. Everything
//! a host sees is produced by the same [`evan_view`] code the command line prints, so the picture
//! a page shows and the picture `evan frame --svg` writes are one drawing, and a bug found in one
//! is a bug in both.
//!
//! # The boundary
//!
//! ```text
//! eva_abi()                                             -> 1  the shape of these five
//! eva_version(out, out_len)                             -> bytes needed for "0.1.0"
//! eva_alloc(len)                                        -> a pointer, or null
//! eva_free(ptr, len)                                    -> nothing
//! eva_run(verb, moment, flags, in, in_len, out, out_len) -> bytes the answer needs
//! ```
//!
//! [`eva_run`] is the whole interface. Its answer is a report, a JSON document, an SVG drawing or,
//! for `edit` with [`FLAG_BYTES`], the patched file, and the caller chooses with `flags`. The `out`
//! buffer is the host's, which is why nothing here hands back a pointer to memory the caller cannot
//! size: the length is the return value every time, and a host calls once with `out_len` of `0` to
//! size and once more to fill, the way `snprintf` is used. An answer is never NUL-terminated - its
//! length is the answer.
//!
//! # The one buffer, and the one verb with two things in it
//!
//! Six verbs read one `in` buffer as a file, and a seventh reading would have meant a second
//! exported function or a length prefix every caller had to remember. `edit` needs two inputs - the
//! patch and the file - so its buffer holds both, in this order:
//!
//! ```text
//! [ patch text ][ 0x00 ][ file bytes ]
//! ```
//!
//! The first `0x00` byte is the boundary, and it is unambiguous because a patch line is printable
//! ASCII: [`evan_format::edit::spec`] reads only digits, letters, `'`, `-`, `#` and spaces, so no
//! patch can contain the byte that ends it. A file cannot begin one either - it begins `#` - but
//! that does not matter, since the split is made at the first zero and everything after it is the
//! file whatever it starts with.
//!
//! # The numbers, and why they are numbers
//!
//! A verb is an index into [`VERBS`], a moment is a signed count of centiseconds, and the
//! switches are bits. A string argument would have meant text in the module's data section that a
//! host has to spell identically; a struct argument would have meant a layout a host has to
//! reproduce. A number that is wrong is answered by a document that says what it was, which is
//! the only failure a boundary can afford.
//!
//! # Why no handle, no context, no callback
//!
//! A long-lived object across this boundary would have to be freed by a host that may never free
//! it, and a callback into the host would mean this module depends on functions it cannot check
//! exist. A file is a few kilobytes and reading one takes microseconds, so every call starts from
//! the bytes: there is no state here to leak, and a page can draw a hundred frames without
//! owning anything between two of them. An edit is the same call in this respect: it returns new
//! bytes rather than changing anything it kept, which is why a page can offer "undo" by keeping
//! the buffer it already had.

use std::alloc::{alloc, Layout};
use std::fmt::Write as _;
use std::slice;

use evan_format::plan::{self, Timeline};
use evan_format::{Builder, Level, Policy, Scene, Stream};
use evan_view::edit::Written;
use evan_view::{check::Check, json, svg, text};

/// Which five functions, with which argument lists, return what.
///
/// A host built against `1` that loads a module answering `2` should refuse the module rather
/// than misread every call, so this is the first thing worth asking it.
///
/// Still `1` after `edit`: a verb is an index a host asks for and [`VERBS`] is the list of them, so
/// a sixth entry is not a new shape of anything. What would need a new number is a call whose
/// arguments changed shape, and [`eva_run`]'s did not - only what one of its buffers holds.
pub const ABI: u32 = 1;

/// No moment asked for: draw the first frame.
///
/// A moment is an `i32` count of centiseconds, not an `i64`, and not a frame number: the core's
/// entire clock is `i32` centiseconds, a page's own hold is 16 bits in the file, and an `i64`
/// parameter would mean a JavaScript host passing `BigInt` for a number that has never come near
/// exceeding a few hundred thousand.
pub const MOMENT_FIRST: i32 = -1;

/// The six verbs, as the numbers [`eva_run`] takes, in the order `evan` lists them.
pub const VERBS: [&str; 6] = ["info", "pages", "dump", "check", "frame", "edit"];

/// `info`: what this build makes of the file.
pub const VERB_INFO: u32 = 0;
/// `pages`: every page, and the frame each one belongs to.
pub const VERB_PAGES: u32 = 1;
/// `dump`: one entry per record, in file order.
pub const VERB_DUMP: u32 = 2;
/// `check`: whether this build's own claims about the file came true.
pub const VERB_CHECK: u32 = 3;
/// `frame`: one moment, as a report, a document or a drawing.
pub const VERB_FRAME: u32 = 4;
/// `edit`: a patch, applied. Reads two things from one buffer, which [`VERB_EDIT`] documents.
pub const VERB_EDIT: u32 = 5;

/// The JSON document rather than the text report.
pub const FLAG_JSON: u32 = 1 << 0;
/// An SVG drawing rather than a report. Ignored when [`FLAG_JSON`] is also set, which is a
/// command line the command line refuses outright; a host that sends both gets JSON, and this is
/// where it says so.
pub const FLAG_SVG: u32 = 1 << 1;
/// Read as a caller with nothing to attach objects to.
pub const FLAG_NO_CONTAINER: u32 = 1 << 2;
/// Put the decoder's view of each payload under each line. `dump` only; `dump --json` has the
/// payloads already, and says so with `bodyIncluded`.
pub const FLAG_BODY: u32 = 1 << 3;
/// Paint the fourth colour byte as opacity. The plug-in's solid path does not: see
/// `docs/draw-path.md` 5.6 before trusting what this draws.
pub const FLAG_ALPHA: u32 = 1 << 4;
/// Mark every blended vertex.
pub const FLAG_POINTS: u32 = 1 << 5;
/// Draw each item's box instead of its shape.
pub const FLAG_BOUNDS: u32 = 1 << 6;
/// Draw only the frame's own page's objects.
pub const FLAG_NAMED_ONLY: u32 = 1 << 7;
/// Hand back the patched file instead of the report about it. `edit` only.
///
/// A page with a "download the patched file" button wants bytes and nothing else, and the other
/// five verbs have no bytes to hand back, so the bit means nothing beside them. It is answered with
/// the document anyway when the patch found something wrong: bytes that a report says are wrong are
/// not a file to hand a stranger, and a host that asked for one still deserves to hear why it did
/// not get it.
pub const FLAG_BYTES: u32 = 1 << 8;
/// The patch is every record in the file written over itself. `edit` only.
///
/// [`FLAG_BYTES`] is refused by this one, which is not a stinginess about bits: a self-test that
/// "passed" hands back the file it was given, so writing it out would be a way to overwrite a file
/// with itself while believing you had changed it.
pub const FLAG_SELF_TEST: u32 = 1 << 9;
/// The dispatcher's seventh argument lives in the top byte, because it is a byte.
pub const FLAG_DRIVER_SHIFT: u32 = 24;

/// What a call hands back: a document, or the patched file.
///
/// Two arms because two kinds of thing cross this boundary and they are not interchangeable - a host
/// that wrote an SVG into a file it named `.eva` would get nothing back out of the plug-in, and one
/// that printed a file as a status line would fill a terminal with bytes nobody can read. A host that
/// asked for bytes and was refused gets [`Answer::Text`] saying why, so the answer is always honest
/// about which of the two it is.
#[derive(Debug, Clone)]
pub enum Answer {
    /// A report, a JSON document or a drawing. Text, and the host may print it.
    Text(String),
    /// Bytes, and the host should keep them as a file. `edit` with [`FLAG_BYTES`], and nothing else.
    Bytes(Vec<u8>),
}

impl Answer {
    /// The bytes to hand a host, whichever kind this is: a document's are its UTF-8.
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Text(text) => text.as_bytes(),
            Self::Bytes(bytes) => bytes,
        }
    }
}

/// Runs one verb over one file, and hands back a document.
///
/// This is [`answer`] with the one flag that could have asked for bytes taken out of `flags` first,
/// which is the only way a function returning a `String` can be honest: a patched file is bytes, and
/// a lossy conversion of one into a `String` would be a file with its bad bytes replaced. A test or a
/// program that wants the bytes - a download, a save - wants [`answer`], and this is the shape for
/// everyone else.
#[must_use]
pub fn run(verb: u32, moment: i32, flags: u32, data: &[u8]) -> String {
    match answer(verb, moment, flags & !FLAG_BYTES, data) {
        Answer::Text(document) => document,
        // Unreachable by construction: the only flag that produced `Bytes` was removed one line
        // above. A `String` cannot hold what would arrive here, which is the whole reason it is here.
        Answer::Bytes(_) => unreachable!("FLAG_BYTES was taken out before the call"),
    }
}

/// Runs one verb over one buffer, and hands back the document or the file it produced.
///
/// `verb` is an index into [`VERBS`]; anything else is answered by a document that says so rather
/// than by guessing which verb was meant. `moment` is a centisecond on the show's clock, or
/// [`MOMENT_FIRST`]. `flags` is the `FLAG_` constants or'd together. `data` is a whole file, except
/// for [`VERB_EDIT`], whose buffer is a patch, a `0x00` byte and a file - see its documentation.
#[must_use]
pub fn answer(verb: u32, moment: i32, flags: u32, data: &[u8]) -> Answer {
    let Some(name) = VERBS.get(verb as usize).copied() else {
        return Answer::Text(unknown(verb));
    };
    // Asked before anything is read, because this verb's buffer is not a file: a `parse` of it would
    // refuse a perfectly good patch for not beginning with `#`.
    if verb == VERB_EDIT {
        return edit(data, flags);
    }
    let Ok(stream) = evan_format::parse(data) else {
        return Answer::Text(failed(name, "not a stream this reader can walk"));
    };
    let level = stream.level().unwrap_or(DEFAULT_LEVEL);
    let read = reading(flags);
    let mut builder = Builder::new(level, read);
    for entry in stream.records() {
        builder.push(entry);
    }
    let scene = builder.finish();
    // Every arm but the last is one of the six, and the last exists only because `verb` is a
    // number a host made up: the `VERBS.get` above has already answered anything outside 0..5, so
    // this match cannot reach it. `info` is the least wrong answer to a verb that does not exist.
    Answer::Text(match verb {
        VERB_INFO if json_wanted(flags) => json::file(&stream, &scene, data.len(), &read) + "\n",
        VERB_PAGES => format!("{}{}", text::read_line(&read), text::pages(&scene)),
        VERB_DUMP if json_wanted(flags) => format!("{}\n", json::dump(&stream, level, &read)),
        VERB_DUMP => dump_text(&stream, level, flags),
        VERB_CHECK => check(&stream, &scene, data, read),
        VERB_FRAME => frame(&scene, moment, flags, &read),
        _ => format!(
            "{}{}",
            text::read_line(&read),
            text::info(&stream, &scene, data.len())
        ),
    })
}

/// The version of this module, for a page that should show its number next to a drawing.
///
/// # Safety
///
/// `out` must be writable for `out_len` bytes, or null with `out_len` of `0`.
#[no_mangle]
pub unsafe extern "C" fn eva_version(out: *mut u8, out_len: usize) -> usize {
    write(env!("CARGO_PKG_VERSION").as_bytes(), out, out_len)
}

/// Answers [`ABI`].
///
/// A function rather than a data export, because a data section whose layout a host must know is
/// a second interface to keep in step.
#[no_mangle]
pub extern "C" fn eva_abi() -> u32 {
    ABI
}

/// Gives a host `len` bytes to write a file into, or null if there are none to give.
///
/// The host writes the file, calls [`eva_run`], and hands the block back to [`eva_free`]. The
/// alternative - a pointer into the host's own memory - is the one thing at a boundary like this
/// that cannot be checked from inside, so the only path offered is one where every pointer
/// started here.
#[no_mangle]
pub extern "C" fn eva_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::null_mut();
    }
    let Ok(layout) = Layout::from_size_align(len, 1) else {
        return std::ptr::null_mut();
    };
    // The global allocator directly, rather than a `Vec`: a `Vec`'s pointer cannot be handed back
    // with a length that is not its capacity, and a host that got one of the two wrong would
    // corrupt this module's heap instead of its own.
    unsafe { alloc(layout) }
}

/// Takes back what [`eva_alloc`] gave. Passing anything else is undefined.
///
/// # Safety
///
/// `ptr` and `len` must be exactly the pair [`eva_alloc`] returned together.
#[no_mangle]
pub unsafe extern "C" fn eva_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    if let Ok(layout) = Layout::from_size_align(len, 1) {
        unsafe { std::alloc::dealloc(ptr, layout) };
    }
}

/// Runs one verb over one file.
///
/// `verb` is an index into [`VERBS`]; anything else is answered by a document that says so rather
/// than by guessing which verb was meant. `moment` is a centisecond on the show's clock, or
/// [`MOMENT_FIRST`]. `flags` is the `FLAG_` constants or'd together. `bytes` is a whole file - or,
/// for [`VERB_EDIT`], a patch, a `0x00` byte and a file, in that order.
///
/// Returns the number of bytes the answer needs. It is written into `out` when `out_len` is at
/// least that many, and nothing is written when it is not, so a host can size a buffer without
/// filling one.
///
/// # Safety
///
/// `bytes` must be readable for `in_len` bytes and `out` writable for `out_len`, or null with a
/// length of zero. The lengths are the host's, which is why [`eva_alloc`] exists: a block that
/// came from here is the one arrangement where a pointer and its length are known to agree.
#[no_mangle]
pub unsafe extern "C" fn eva_run(
    verb: u32,
    moment: i32,
    flags: u32,
    bytes: *const u8,
    in_len: usize,
    out: *mut u8,
    out_len: usize,
) -> usize {
    let data: &[u8] = if bytes.is_null() {
        &[]
    } else {
        unsafe { slice::from_raw_parts(bytes, in_len) }
    };
    let made = answer(verb, moment, flags, data);
    write(made.as_bytes(), out, out_len)
}

/// The level a file that never says is read at.
///
/// The same reading `evan-cli` uses, restated because the two crates do not link each other at
/// runtime: a host that loads this module has no command line to consult. Public so
/// `tests/abi.rs` can check the two still agree, which is the only way a drift is caught - the
/// files that would show it, the ones in `research/samples` with no `'V`' record, are not in the
/// repository.
pub const DEFAULT_LEVEL: Level = Level(0x0100);

/// The caller's [`FLAG_NO_CONTAINER`] and driver-mode byte, as a reading.
#[must_use]
pub fn reading(flags: u32) -> Policy {
    Policy {
        driver_mode: (flags >> FLAG_DRIVER_SHIFT) as u8,
        has_container: flags & FLAG_NO_CONTAINER == 0,
        fps: None,
    }
}

/// Whether a text verb was asked for its document instead.
#[must_use]
pub const fn json_wanted(flags: u32) -> bool {
    flags & FLAG_JSON != 0
}

/// One record per line, in the text report's own words, with the decoder's view under each when
/// [`FLAG_BODY`] is set.
fn dump_text(stream: &Stream<'_>, level: Level, flags: u32) -> String {
    let with_body = flags & FLAG_BODY != 0;
    let mut out = String::new();
    for entry in stream.records() {
        let _ = writeln!(out, "{}", text::record(entry, level));
        if with_body {
            let _ = writeln!(out, "          {}", text::record_body(entry));
        }
    }
    out
}

/// The claims a host would otherwise have to make for itself, in one document.
///
/// [`evan_view::check::Check`] is the whole function, on purpose: this is byte for byte the
/// document `evan check --json` prints, including `"problems"` and `"notes"` and what counts as a
/// problem - that the walk reached the terminator, that nothing was dropped to resynchronise,
/// that none was left unread, that the rewrite is identical, that a level was declared, that
/// there is a frame to draw at all. Two doors used to keep two lists of those and drifted, so that
/// a file with no frames was clean in a page and refused at a terminal; one [`Check`] is the only
/// way `"ok"` and the exit code keep meaning one thing.
///
/// The `file` field is empty here, because across this boundary there is no path - a host has
/// bytes, and what it calls them is its own.
fn check(stream: &Stream<'_>, scene: &Scene<'_>, data: &[u8], read: Policy) -> String {
    let timeline = Timeline::new(scene);
    let checked = Check::of(
        "",
        read,
        data,
        stream,
        scene,
        timeline.frames.len(),
        timeline.total_cs,
    );
    let problems = checked.problems();
    let notes = checked.notes();
    let mut out = checked.json(&problems, &notes);
    out.push('\n');
    out
}

/// A patch, applied, and either the file it made or a report about it.
///
/// Two things come out of one buffer, split at the first `0x00`: a patch line is only ever printable
/// ASCII, so no patch can hold that byte and the split cannot land in the middle of one. Everything
/// past it is the file, whatever it begins with.
///
/// The reading back of the result, the arithmetic and the wording are all [`evan_view::edit`], the
/// same two functions `evan edit` calls, which is what makes a page's download and `evan edit -o` one
/// answer instead of two that a person has to diff.
///
/// [`FLAG_JSON`] chooses the document over the report and [`FLAG_BYTES`] the file over both, except
/// beside [`FLAG_SELF_TEST`] - a self-test's file is the file it was given, and handing it back as a
/// download would be a way to overwrite a file with itself while believing it had been changed. A
/// patch that found something wrong is answered with the document even when bytes were asked for:
/// bytes a report says are wrong are not a file to hand a stranger.
fn edit(input: &[u8], flags: u32) -> Answer {
    let Some(at) = input.iter().position(|byte| *byte == 0) else {
        return Answer::Text(failed(
            "edit",
            "no patch: this verb's buffer is a patch, a 0x00 byte and the file",
        ));
    };
    let (patch, rest) = input.split_at(at);
    let data = &rest[1..];
    let Ok(patch) = std::str::from_utf8(patch) else {
        return Answer::Text(failed(
            "edit",
            "the patch is not text this reader can read, and a change nobody can read back is not \
             a change",
        ));
    };
    let Ok(stream) = evan_format::parse(data) else {
        return Answer::Text(failed(
            "edit",
            "the file beside the patch is not a stream this reader can walk",
        ));
    };
    let read = reading(flags);
    let made = if flags & FLAG_SELF_TEST != 0 {
        evan_view::edit::self_test("", read, &stream, DEFAULT_LEVEL, data)
    } else {
        evan_view::edit::patch("", read, &stream, DEFAULT_LEVEL, data, patch)
    };
    // A refusal is the kernel's own sentence, in a document, and not a re-worded one: whoever wrote
    // the patch needs the line and the offset it names, and a host needs `"error"` to branch on.
    let made = match made {
        Ok(made) => made,
        Err(why) => return Answer::Text(failed("edit", &why.to_string())),
    };
    let problems = made.problems();
    let notes = made.notes();
    // The file, and not a word about it - unless the report has something to say about it. A
    // self-test's file is the file that went in, so handing it back would be a way to overwrite a
    // file with itself while believing it had changed; and bytes a report calls wrong are not a file
    // to hand somebody. Both are answered with the report instead, which says what happened.
    //
    // The second condition is one this build cannot currently reach beside a patch that applied:
    // [`evan_format::edit::apply`] refuses a result that does not walk, and `check`'s findings are
    // not nested here. It stays because a boundary's promise is about what it hands back, and not
    // about which kernel happens to be underneath it today.
    if flags & FLAG_BYTES != 0 && flags & FLAG_SELF_TEST == 0 && problems.is_empty() {
        return Answer::Bytes(made.patched);
    }
    let ask = if flags & FLAG_SELF_TEST != 0 {
        "the self-test writes nothing: it is the claim that the file comes back"
    } else if flags & FLAG_BYTES != 0 {
        "no bytes: the report above says what stopped them"
    } else {
        "set FLAG_BYTES to be handed the patched file"
    };
    let written = Written::Nothing { ask };
    Answer::Text(if json_wanted(flags) {
        format!("{}\n", made.json(&problems, &notes, &written))
    } else {
        made.text(&problems, &notes, &written)
    })
}

/// One moment, in whichever of the three shapes was asked for.
///
/// Only a moment is asked for, and not a frame number: `--frame N --offset CS` is the question a
/// person checking the frame numbering asks, and `evan check` is the verb for that. A host draws
/// at a time.
fn frame(scene: &Scene<'_>, moment: i32, flags: u32, read: &Policy) -> String {
    let timeline = Timeline::new(scene);
    let at = moment.max(0);
    let Some(found) = timeline.locate(at) else {
        return failed(
            "frame",
            &format!(
                "{at}cs is past the end of a show that runs {}cs over {} frame(s)",
                timeline.total_cs,
                timeline.frames.len(),
            ),
        );
    };
    let made = plan::plan_at(scene, &found);
    if json_wanted(flags) {
        let mut out = json::plan(&made);
        out.push('\n');
        return out;
    }
    if flags & FLAG_SVG != 0 {
        return svg::Svg {
            use_alpha: flags & FLAG_ALPHA != 0,
            show_points: flags & FLAG_POINTS != 0,
            show_bounds: flags & FLAG_BOUNDS != 0,
            named_only: flags & FLAG_NAMED_ONLY != 0,
        }
        .render(scene, &made, scene.document.size);
    }
    format!(
        "{}shown    at {at}cs on the show's clock: frame {}, {}cs into its {}cs hold\n{}",
        text::read_line(read),
        found.frame,
        found.elapsed_cs,
        found.hold_cs,
        text::plan(&made)
    )
}

/// A document saying no, in the shape a host can branch on.
fn failed(verb: &str, why: &str) -> String {
    format!(
        "{{\"eva\":1,\"verb\":{},\"error\":{}}}\n",
        json::bytes(verb.as_bytes()),
        json::bytes(why.as_bytes())
    )
}

/// A document saying `that is not a verb this module has`.
fn unknown(verb: u32) -> String {
    let why = format!("{verb} is not a verb: this module has {}", VERBS.join(", "));
    format!("{{\"eva\":1,\"error\":{}}}\n", json::bytes(why.as_bytes()))
}

/// Writes an answer when the buffer holds it, and always says how big it is.
///
/// A document and a patched file are both bytes to a host, which is the only reason one function can
/// serve both; which of the two it is comes from the flags the host already sent.
fn write(bytes: &[u8], out: *mut u8, out_len: usize) -> usize {
    let need = bytes.len();
    if need <= out_len && !out.is_null() {
        let target = unsafe { slice::from_raw_parts_mut(out, need) };
        target.copy_from_slice(bytes);
    }
    need
}
