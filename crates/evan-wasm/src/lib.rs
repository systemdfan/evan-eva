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
//! eva_run(verb, moment, flags, in, in_len, out, out_len) -> bytes the document needs
//! ```
//!
//! [`eva_run`] is the whole interface. Its document is a report, a JSON document or an SVG, and
//! the caller chooses with `flags`. The `out` buffer is the host's, which is why nothing here
//! hands back a pointer to memory the caller cannot size: the length is the return value every
//! time, and a host calls once with `out_len` of `0` to size and once more to fill, the way
//! `snprintf` is used. A document is never NUL-terminated - its length is the answer.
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
//! owning anything between two of them.

use std::alloc::{alloc, Layout};
use std::fmt::Write as _;
use std::slice;

use evan_format::plan::{self, Timeline};
use evan_format::{Builder, Level, Policy, Scene, Stream};
use evan_view::{check::Check, json, svg, text};

/// Which five functions, with which argument lists, return what.
///
/// A host built against `1` that loads a module answering `2` should refuse the module rather
/// than misread every call, so this is the first thing worth asking it.
pub const ABI: u32 = 1;

/// No moment asked for: draw the first frame.
///
/// A moment is an `i32` count of centiseconds, not an `i64`, and not a frame number: the core's
/// entire clock is `i32` centiseconds, a page's own hold is 16 bits in the file, and an `i64`
/// parameter would mean a JavaScript host passing `BigInt` for a number that has never come near
/// exceeding a few hundred thousand.
pub const MOMENT_FIRST: i32 = -1;

/// The five verbs, as the numbers [`eva_run`] takes, in the order `evan` lists them.
pub const VERBS: [&str; 5] = ["info", "pages", "dump", "check", "frame"];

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
/// The dispatcher's seventh argument lives in the top byte, because it is a byte.
pub const FLAG_DRIVER_SHIFT: u32 = 24;

/// Runs one verb over one file.
///
/// `verb` is an index into [`VERBS`]; anything else is answered by a document that says so rather
/// than by guessing which verb was meant. `moment` is a centisecond on the show's clock, or
/// [`MOMENT_FIRST`]. `flags` is the `FLAG_` constants or'd together. `bytes` is a whole file.
///
/// Returns the number of bytes the document needs. It is written into `out` when `out_len` is at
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
    write(&run(verb, moment, flags, data), out, out_len)
}

/// The version of this module, for a page that should show its number next to a drawing.
///
/// # Safety
///
/// `out` must be writable for `out_len` bytes, or null with `out_len` of `0`.
#[no_mangle]
pub unsafe extern "C" fn eva_version(out: *mut u8, out_len: usize) -> usize {
    write(env!("CARGO_PKG_VERSION"), out, out_len)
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

/// Runs a verb over bytes and hands back the document.
///
/// This is what [`eva_run`] wraps, and it is public because the meaning of a verb needs no
/// pointer: a test that wants to know what `dump` says needs bytes and two numbers.
#[must_use]
pub fn run(verb: u32, moment: i32, flags: u32, data: &[u8]) -> String {
    let Some(name) = VERBS.get(verb as usize).copied() else {
        return unknown(verb);
    };
    let Ok(stream) = evan_format::parse(data) else {
        return failed(name, "not a stream this reader can walk");
    };
    let level = stream.level().unwrap_or(DEFAULT_LEVEL);
    let read = reading(flags);
    let mut builder = Builder::new(level, read);
    for entry in stream.records() {
        builder.push(entry);
    }
    let scene = builder.finish();
    // Every arm but the last is one of the five, and the last exists only because `verb` is a
    // number a host made up: the `VERBS.get` above has already answered anything outside 0..4, so
    // this match cannot reach it. `info` is the least wrong answer to a verb that does not exist.
    match verb {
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
    }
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

/// Writes a document when the buffer holds it, and always says how big it is.
fn write(text: &str, out: *mut u8, out_len: usize) -> usize {
    let need = text.len();
    if need <= out_len && !out.is_null() {
        let target = unsafe { slice::from_raw_parts_mut(out, need) };
        target.copy_from_slice(text.as_bytes());
    }
    need
}
