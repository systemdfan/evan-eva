// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//! The command line, run end to end: words in, a report and a status out.
//!
//! These tests call [`evan_cli::run`] and read what it returns rather than starting a process,
//! because the thing worth checking is the report and the status and not the plumbing that
//! connects them to a terminal. The binary itself has one job beyond that - it is to write two
//! streams and set an exit code - and `main.rs` is short enough to read.
//!
//! Every file here is written by hand, including the EVA fixtures, for the reason the core has
//! the same rule: a test that built its input with the writer under test would prove nothing
//! about a rewrite being byte-exact. The four `difc-*.eva` samples that are in the repository
//! are used where a real file is worth having, and the tests that need one say so and skip when
//! the directory is not there.

use std::path::{Path, PathBuf};

use evan_cli::args::{self, Parsed};
use evan_cli::check::Check;
use evan_cli::{run, Code, Policy};

// ---- the fixtures --------------------------------------------------------------

/// One record as it sits in a file: the tag, the attribute, the payload.
fn record(tag: u8, attr: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag, attr];
    out.extend_from_slice(body);
    out
}

/// A b16 as the file holds it.
fn b16(value: i16) -> [u8; 2] {
    value.to_be_bytes()
}

/// A `'L`' payload: the chain link, then the points.
fn spliced(link: i16, points: &[(i16, i16)]) -> Vec<u8> {
    let mut body = b16(link).to_vec();
    for (x, y) in points {
        body.extend_from_slice(&b16(*x));
        body.extend_from_slice(&b16(*y));
    }
    body
}

/// The smallest file with a page, a size, a duration and a shape to draw.
///
/// `#` + length + the header name, then `'V`' `0x0100`, `'I`' 320×240 px, `'P`' closing the
/// page at 50cs, and a two-point `'L`' whose attribute is its point count. The `0xff` `0x00`
/// terminator is the walk's end, so the file below is one the plug-in would have read to the
/// last byte.
fn show() -> Vec<u8> {
    let name = b"EVA-Sharp ";
    let mut out = vec![b'#', name.len() as u8];
    out.extend_from_slice(name);
    out.extend(record(b'V', 2, &[0x01, 0x00]));
    out.extend(record(b'I', 4, &[0x01, 0x40, 0x00, 0xf0]));
    out.extend(record(b'P', 0, &[50]));
    out.extend(record(b'L', 2, &spliced(0, &[(0, 0), (160, 0)])));
    out.extend_from_slice(&[0xff, 0xff]);
    out
}

/// A directory for one test's files, named so two tests cannot step on each other.
fn scratch(what: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("evan-cli-{}-{what}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    dir
}

/// Writes `bytes` into `scratch(what)` under `name` and hands back the path.
fn written(what: &str, name: &str, bytes: &[u8]) -> PathBuf {
    let path = scratch(what).join(name);
    std::fs::write(&path, bytes).expect("a writable scratch directory");
    path
}

/// The words of a command line, as `main` hands them over.
fn run_words(words: &[&str]) -> evan_cli::Outcome {
    run(words)
}

/// One number out of a JSON report, for a test that wants to compare two ways of counting.
///
/// No JSON parser, because the tests only ever ask for one integer at a time and a parser
/// would be a second reader to agree with.
fn counted(machine: &str, key: &str) -> Option<usize> {
    let (_, rest) = machine.split_once(&format!("\"{key}\":"))?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

// ---- the usage page ------------------------------------------------------------

#[test]
fn no_arguments_is_the_usage_page() {
    let made = run_words(&[]);
    assert_eq!(made.code, Code::Ok);
    assert!(made.err.is_empty(), "{}", made.err);
    assert!(
        made.out.starts_with("evan - Extended Vector Animation"),
        "{made:?}"
    );
    assert!(
        made.out.contains(
            "EVA / Extended Vector Animation is a format introduced by \
                               Sharp"
        ),
        "the disclaimer belongs on the usage page"
    );
}

#[test]
fn the_version_names_the_program_and_nothing_else() {
    let made = run_words(&["--version"]);
    assert_eq!(made.code, Code::Ok);
    assert!(made.out.starts_with("evan 0.1.0"), "{}", made.out);
    assert_eq!(
        made.out.matches("evan").count(),
        1,
        "one name, because a version line is not an advertisement: {}",
        made.out
    );
}

#[test]
fn the_usage_page_lists_every_switch_next_to_the_verbs_that_read_it() {
    // The parser and the page are one table read two ways, and this is the check that they are
    // still the same table. A switch in the code and not on the page is a switch nobody finds;
    // one on the page and not in the code is a lie.
    for (name, verbs) in args::switches() {
        let flag = format!("--{name}");
        assert!(args::USAGE.contains(&flag), "{flag} is missing from --help");
        let line = args::USAGE
            .lines()
            .find(|line| line.trim_start().starts_with(&flag))
            .unwrap_or_else(|| panic!("{flag} should start a line of its own"));
        // A switch every verb reads is written "(all five commands)" rather than spelled out
        // five times on one line; the shorthand is only allowed when it really is all five.
        let shorthand = line.contains("all five commands");
        for verb in *verbs {
            assert!(
                shorthand || line.contains(verb),
                "{flag} is read by {verb}, and the page does not say so: {line}"
            );
        }
        if shorthand {
            assert_eq!(
                verbs.len(),
                args::VERBS.len(),
                "{flag} claims every command reads it, and the table says {verbs:?}"
            );
        }
    }
    for verb in args::VERBS {
        assert!(args::USAGE.contains(verb), "{verb} is missing from --help");
    }
    // The switches a drawing is drawn with mean nothing on a text report, and the page says so
    // in the same words the parser refuses them with.
    for name in ["points", "bounds", "alpha", "named-only"] {
        let line = args::USAGE
            .lines()
            .find(|line| line.trim_start().starts_with(&format!("--{name}")))
            .unwrap_or_else(|| panic!("--{name} should start a line of its own"));
        assert!(line.contains("with --svg"), "{line}");
    }
}

#[test]
fn a_switch_this_program_does_not_read_is_named_back() {
    let made = run_words(&["info", "--colourful", "anything.eva"]);
    assert_eq!(made.code, Code::Usage);
    assert!(made.err.contains("--colourful"), "{}", made.err);
    assert!(made.err.contains("--help"), "{}", made.err);
    assert!(
        made.err.ends_with('\n'),
        "a last line needs a newline: {:?}",
        made.err
    );
    assert!(
        made.out.is_empty(),
        "nothing belongs on stdout: {}",
        made.out
    );
}

#[test]
fn two_outputs_are_not_one_choice() {
    for words in [
        &["info", "--json", "--svg", "x.eva"][..],
        &["frame", "--json", "--svg", "x.eva"][..],
    ] {
        let made = run_words(words);
        assert_eq!(made.code, Code::Usage, "{words:?}");
        assert!(made.err.contains("--json"), "{}", made.err);
    }
}

#[test]
fn a_switch_from_another_verb_is_refused_with_the_verb_it_belongs_to() {
    // The whole reason for the table: `evan info --body` would otherwise produce a normal
    // report and leave a person believing it had been asked for one with the payloads in it.
    for (words, wants) in [
        (vec!["info", "--body", "x.eva"], "dump"),
        (vec!["dump", "--at", "12", "x.eva"], "frame"),
        (vec!["pages", "--json", "x.eva"], "info"),
        (vec!["check", "--points", "x.eva"], "frame"),
    ] {
        let made = run_words(&words);
        assert_eq!(made.code, Code::Usage, "{words:?}");
        assert!(
            made.err.contains(wants),
            "{words:?} should say which verb wants it: {}",
            made.err
        );
    }
}

#[test]
fn a_moment_and_a_frame_number_are_two_questions() {
    let made = run_words(&["frame", "--at", "100", "--frame", "3", "x.eva"]);
    assert_eq!(made.code, Code::Usage);
    assert!(made.err.contains("--at"), "{}", made.err);
    assert!(made.err.contains("--frame"), "{}", made.err);

    // A moment is already a place on the clock, so an offset with it has no meaning.
    let made = run_words(&["frame", "--at", "100", "--offset", "5", "x.eva"]);
    assert_eq!(made.code, Code::Usage);
    assert!(made.err.contains("--offset"), "{}", made.err);
}

#[test]
fn a_number_where_a_number_belongs_is_the_only_kind_accepted() {
    assert!(matches!(
        args::parse(&["frame", "--at", "soon", "x.eva"]),
        Parsed::Bad(why) if why.contains("--at")
    ));
    assert!(matches!(
        args::parse(&["frame", "--frame", "-2", "x.eva"]),
        Parsed::Bad(why) if why.contains("--frame")
    ));
    assert!(matches!(
        args::parse(&["info", "--driver-mode", "300", "x.eva"]),
        Parsed::Bad(why) if why.contains("byte")
    ));
    // `--name=value` and `--name value` are the same switch, and both are checked the same way.
    assert!(matches!(
        args::parse(&["frame", "--offset=left", "x.eva"]),
        Parsed::Bad(why) if why.contains("--offset")
    ));
    assert!(matches!(
        args::parse(&["frame", "--offset", "5", "x.eva"]),
        Parsed::Command(..)
    ));
    // A switch left without its value is the command line's fault, not the file's.
    assert!(matches!(
        args::parse(&["frame", "--at"]),
        Parsed::Bad(why) if why.contains("needs a value")
    ));
}

#[test]
fn a_second_file_is_not_silently_ignored() {
    let made = run_words(&["info", "one.eva", "two.eva"]);
    assert_eq!(made.code, Code::Usage);
    assert!(made.err.contains("two.eva"), "{}", made.err);
}

#[test]
fn no_file_named_says_what_the_verb_wants() {
    for verb in args::VERBS {
        let made = run_words(&[verb]);
        assert_eq!(made.code, Code::Usage, "{verb} with no file");
        assert!(made.err.contains(verb), "{}", made.err);
    }
}

// ---- the reports ---------------------------------------------------------------

#[test]
fn info_says_which_reading_produced_the_numbers() {
    let path = written("info", "show.eva", &show());
    let made = run_words(&["info", path.to_str().expect("utf-8")]);
    assert_eq!(made.code, Code::Ok, "{}", made.err);
    assert!(
        made.out
            .starts_with("read     as driver mode 0, with a container"),
        "{}",
        made.out
    );
    assert!(made.out.contains("framing  "), "{}", made.out);
    assert!(made.out.contains("level    0x0100"), "{}", made.out);
    assert!(made.out.contains("page     320 x 240 px"), "{}", made.out);
    assert!(made.out.contains("1 frames"), "{}", made.out);
}

#[test]
fn the_reading_a_report_depends_on_is_the_one_it_prints() {
    let path = written("read", "show.eva", &show());
    let plain = run_words(&["info", path.to_str().expect("utf-8")]);
    let other = run_words(&["info", "--no-container", path.to_str().expect("utf-8")]);
    assert!(plain.out.contains("with a container"), "{}", plain.out);
    assert!(
        other.out.contains("with nothing to attach objects to"),
        "{}",
        other.out
    );
    // A driver mode is a byte the caller passes, and a report that ignored it would be a
    // number without the unit it was measured in.
    let mode = run_words(&["info", "--driver-mode", "5", path.to_str().expect("utf-8")]);
    assert!(mode.out.contains("as driver mode 5"), "{}", mode.out);
    assert_eq!(mode.code, Code::Ok, "{}", mode.err);
}

#[test]
fn dump_lines_and_dump_records_are_the_same_records() {
    let path = written("dump", "show.eva", &show());
    let text = run_words(&["dump", path.to_str().expect("utf-8")]);
    assert_eq!(text.code, Code::Ok, "{}", text.err);
    // The four records, in file order, each with the offset it starts at.
    let lines: Vec<&str> = text.out.lines().collect();
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert!(lines[0].starts_with("0x0000000c  V"), "{}", lines[0]);
    assert!(lines[1].starts_with("0x00000010  I"), "{}", lines[1]);
    assert!(lines[2].starts_with("0x00000016  P"), "{}", lines[2]);
    assert!(lines[3].starts_with("0x00000019  L"), "{}", lines[3]);

    let machine = run_words(&["dump", "--json", path.to_str().expect("utf-8")]);
    assert_eq!(machine.code, Code::Ok, "{}", machine.err);
    assert_eq!(
        machine.out.matches("\"offset\":").count(),
        lines.len(),
        "{machine:?}"
    );
    assert!(machine.out.contains("\"level\":256"), "{}", machine.out);
    assert!(
        machine.out.contains("\"levelDeclared\":true"),
        "{}",
        machine.out
    );
    // `'L`' carries two points, and the attribute is the count the framing reads.
    assert!(machine.out.contains("\"attr\":2"), "{}", machine.out);
}

#[test]
fn body_adds_the_decoder_under_every_line_and_nothing_else() {
    let path = written("body", "show.eva", &show());
    let plain = run_words(&["dump", path.to_str().expect("utf-8")]);
    let deep = run_words(&["dump", "--body", path.to_str().expect("utf-8")]);
    let with_bodies = &deep.out;
    assert_eq!(
        deep.out.lines().count(),
        plain.out.lines().count() * 2,
        "{with_bodies}"
    );
    assert!(
        with_bodies.contains("PageSize { width_px: 320, height_px: 240"),
        "{with_bodies}"
    );
    assert!(
        with_bodies.contains("Level { level: Level(0x0100)"),
        "{with_bodies}"
    );
    // Every payload line is under the record it belongs to, so the two cannot be read apart.
    for pair in deep.out.lines().collect::<Vec<&str>>().chunks(2) {
        assert!(pair[0].starts_with("0x"), "{pair:?}");
        assert!(pair[1].starts_with("          "), "{pair:?}");
    }
}

#[test]
fn pages_lists_the_pages_and_the_frames_the_file_made() {
    let path = written("pages", "show.eva", &show());
    let made = run_words(&["pages", path.to_str().expect("utf-8")]);
    assert_eq!(made.code, Code::Ok, "{}", made.err);
    assert!(
        made.out.starts_with("read     as driver mode 0"),
        "{}",
        made.out
    );
    assert!(made.out.contains("page  hold"), "{}", made.out);
    assert!(made.out.contains("50cs"), "{}", made.out);
    assert!(made.out.contains("frame start"), "{}", made.out);
}

// ---- the checks ----------------------------------------------------------------

#[test]
fn check_reports_a_byte_exact_rewrite_and_exits_zero() {
    let path = written("check", "show.eva", &show());
    let made = run_words(&["check", path.to_str().expect("utf-8")]);
    assert_eq!(made.code, Code::Ok, "{}: {}", made.code.value(), made.out);
    assert!(made.out.contains("rewrite  byte-exact"), "{}", made.out);
    assert!(made.out.contains("walk     end"), "{}", made.out);
    assert!(
        made.out.contains("verdict  held"),
        "a file this build reads end to end should say so: {}",
        made.out
    );
    let machine = run_words(&["check", "--json", path.to_str().expect("utf-8")]);
    assert!(
        machine.out.contains("\"rewrite\":\"byte-exact\""),
        "{machine:?}"
    );
    assert!(machine.out.contains("\"ok\":true"), "{machine:?}");
    assert!(machine.out.ends_with("}\n"), "{machine:?}");
}

#[test]
fn check_says_so_when_bytes_are_left_after_the_terminator() {
    let mut bytes = show();
    bytes.extend_from_slice(b"trailer");
    let path = written("trailing", "show.eva", &bytes);
    let made = run_words(&["check", path.to_str().expect("utf-8")]);
    // A claim about this build's own reading failed, which is what exit 1 is for.
    assert_eq!(made.code, Code::Found);
    assert!(
        made.out.contains("byte(s) after the terminator"),
        "{}",
        made.out
    );
    // The rewrite is still byte-exact, and that is the whole point of splitting the two claims:
    // the records this build read do go back out as the same bytes, and the seven trailer bytes
    // were never part of the reading. Saying "NOT byte-exact" as well would count one fact twice
    // and name 0x74 - a byte the writer never claimed - as the first difference. This is the rule
    // `evan check --json` and the wasm module's `check` verb carry, because `evan_view::check` is
    // the only place it is written.
    assert!(made.out.contains("rewrite  byte-exact"), "{}", made.out);
    // The report still goes out whole: a person needs to read what did not hold.
    assert!(made.out.contains("verdict"), "{}", made.out);
    let machine = run_words(&["check", "--json", path.to_str().expect("utf-8")]);
    assert!(machine.out.contains("\"ok\":false"), "{machine:?}");
    assert!(
        machine.out.contains("\"rewrite\":\"byte-exact\""),
        "{machine:?}"
    );
    assert_eq!(
        machine.out.matches("\"problems\":[\"").count(),
        1,
        "the trailer, named once: {machine:?}"
    );
}

#[test]
fn check_notices_a_walk_that_never_reached_the_terminator() {
    // [`evan_format::parse`] will not hand back an unterminated stream - it returns an error
    // instead, which the verbs turn into exit 3 - so this is a `Stream` with one field changed,
    // to see how the claim is written. It is the same claim the reader would make about a file it
    // could walk but never finish, and `check` is the verb that has to say it.
    let data = show();
    let parsed = evan_format::parse(&data).expect("the fixture parses");
    // `Header` is `Copy`, so the frame keeps the bytes it names and the walk is taken apart.
    let walked = evan_format::Stream {
        header: parsed.header,
        walk: evan_format::Walk {
            status: evan_format::Status::Unterminated,
            ..parsed.walk.clone()
        },
    };
    let mut builder =
        evan_format::Builder::new(evan_format::Level(0x0100), evan_format::Policy::default());
    for entry in walked.records() {
        builder.push(entry);
    }
    let checked = Check::of(
        "handmade.eva",
        Policy::default().into(),
        &data,
        &walked,
        &builder.finish(),
        1,
        50,
    );
    let problems = checked.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("no 0xff terminator"), "{problems:?}");
    // The bytes it never read are counted in that one sentence. Saying "bytes after the
    // terminator" as well would report a terminator this walk never reached.
    assert!(
        !problems[0].contains("after the terminator"),
        "{problems:?}"
    );
}

#[test]
fn a_file_that_is_not_eva_is_not_a_report() {
    let path = written("magic", "not-eva.eva", b"hello, not an EVA file");
    let made = run_words(&["info", path.to_str().expect("utf-8")]);
    assert_eq!(made.code, Code::Unreadable);
    assert!(made.err.contains("not-eva.eva"), "{}", made.err);
    assert!(
        made.err.contains("0x68"),
        "the byte that is wrong: {}",
        made.err
    );
    assert!(made.out.is_empty(), "{}", made.out);
}

#[test]
fn a_file_that_cannot_be_opened_says_so_with_its_name() {
    let made = run_words(&["info", "no-such-directory/none.eva"]);
    assert_eq!(made.code, Code::Unreadable);
    assert!(made.err.contains("no-such-directory"), "{}", made.err);
}

// ---- the frames ----------------------------------------------------------------

#[test]
fn a_frame_is_a_report_a_document_or_a_drawing() {
    let path = written("frame", "show.eva", &show());
    let name = path.to_str().expect("utf-8");

    let report = run_words(&["frame", name]);
    assert_eq!(report.code, Code::Ok, "{}", report.err);
    assert!(report.out.starts_with("source   "), "{}", report.out);
    assert!(
        report.out.contains("read     as driver mode 0"),
        "{}",
        report.out
    );
    assert!(
        report
            .out
            .contains("shown    frame 0, which is where the show starts"),
        "{}",
        report.out
    );
    assert!(report.out.contains("draw list, 1 items"), "{}", report.out);

    let document = run_words(&["frame", "--json", name]);
    assert!(document.out.starts_with("{\"eva\":1"), "{}", document.out);
    assert!(document.out.ends_with("}\n"), "{}", document.out);

    let drawing = run_words(&["frame", "--svg", name]);
    assert_eq!(drawing.code, Code::Ok, "{}", drawing.err);
    assert!(
        drawing.out.starts_with("<?xml version=\"1.0\""),
        "{}",
        drawing.out
    );
    // The page the file declared, in both units: viewBox in the format's own sixteenths and
    // width and height in the pixels a browser wants.
    assert!(
        drawing
            .out
            .contains("width=\"320\" height=\"240\" viewBox=\"0 0 5120 3840\""),
        "{}",
        drawing.out
    );
    assert!(drawing.out.contains("<polygon"), "{}", drawing.out);
}

#[test]
fn a_drawing_can_be_marked_boxed_painted_and_written_to_a_file() {
    let path = written("svg", "show.eva", &show());
    let name = path.to_str().expect("utf-8");
    let made = run_words(&["frame", "--svg", "--points", "--bounds", "--alpha", name]);
    assert_eq!(made.code, Code::Ok, "{}", made.err);
    assert!(made.out.contains("show-points is on"), "{}", made.out);
    assert!(made.out.contains("show-bounds is on"), "{}", made.out);
    assert!(made.out.contains("use-alpha is on"), "{}", made.out);
    assert!(made.out.contains("data-eva-mark="), "{}", made.out);
    assert!(made.out.contains("fill-opacity"), "{}", made.out);

    let out = scratch("svg").join("frame.svg");
    let written = run_words(&[
        "frame",
        "--svg",
        "--points",
        name,
        "-o",
        out.to_str().expect("utf-8"),
    ]);
    assert_eq!(written.code, Code::Ok, "{}", written.err);
    // Standard output says where it went and how much, and nothing else.
    assert_eq!(written.out.lines().count(), 1, "{}", written.out);
    assert!(written.out.contains("frame.svg"), "{}", written.out);
    assert!(written.out.contains("bytes"), "{}", written.out);
    let saved = std::fs::read_to_string(&out).expect("the file the tool named");
    assert!(saved.starts_with("<?xml"), "{saved}");
    assert!(saved.contains("data-eva-mark="), "{saved}");
}

#[test]
fn the_switches_that_change_a_drawing_are_refused_on_the_other_two() {
    // A report with `--points` in it would be a report that looked like it had marks.
    let path = written("switches", "show.eva", &show());
    let name = path.to_str().expect("utf-8");
    for switch in ["--points", "--bounds", "--alpha", "--named-only"] {
        let made = run_words(&["frame", switch, name]);
        assert_eq!(made.code, Code::Usage, "{switch} on a text report");
        assert!(made.err.contains(switch), "{}", made.err);
    }
}

#[test]
fn a_moment_is_located_and_a_number_is_checked() {
    let mut bytes = show();
    // A second page, closed at 50cs more, so the show runs 100cs over two frames and a moment
    // in the middle of the second one has somewhere to be.
    let second = {
        let mut more = record(b'P', 0, &[50]);
        more.extend(record(b'L', 2, &spliced(0, &[(320, 0), (480, 0)])));
        more
    };
    bytes.splice((bytes.len() - 2).., second);
    bytes.extend_from_slice(&[0xff, 0xff]);
    let path = written("at", "two.eva", &bytes);
    let name = path.to_str().expect("utf-8");

    let pages = run_words(&["pages", name]);
    assert_eq!(pages.code, Code::Ok, "{}", pages.err);
    let report = run_words(&["frame", "--at", "75", name]);
    assert_eq!(report.code, Code::Ok, "{}", report.err);
    assert!(
        report.out.contains("shown    at 75cs on the show's clock"),
        "{}",
        report.out
    );
    assert!(
        report.out.contains("frame 1"),
        "75cs is in frame 1: {}",
        report.out
    );
    assert!(report.out.contains("25cs into it"), "{}", report.out);

    let numbered = run_words(&["frame", "--frame", "1", "--offset", "25", name]);
    assert_eq!(numbered.code, Code::Ok, "{}", numbered.err);
    assert!(numbered.out.contains("frame 1"), "{}", numbered.out);
    // The two ways of asking land on the same frame, which is what makes either one checkable.
    let at = report.out.lines().find(|line| line.starts_with("frame "));
    let same = numbered.out.lines().find(|line| line.starts_with("frame "));
    assert_eq!(at, same, "the same moment, asked two ways");

    let made = run_words(&["frame", "--frame", "9", name]);
    assert_eq!(made.code, Code::Usage, "frame 9 is past the end");
    assert!(made.err.contains("no frame 9"), "{}", made.err);
    let made = run_words(&["frame", "--at", "5000", name]);
    assert_eq!(made.code, Code::Usage);
    assert!(made.err.contains("past the end"), "{}", made.err);
    assert!(
        made.err.contains("100cs"),
        "say how long it is: {}",
        made.err
    );
}

#[test]
fn a_file_with_no_frame_to_show_is_explained() {
    // A page that no `'P`' ever closed, and no objects: there is nothing on any frame, and the
    // tool should say that rather than print an empty drawing.
    let name = b"EVA-Sharp ";
    let mut bytes = vec![b'#', name.len() as u8];
    bytes.extend_from_slice(name);
    bytes.extend(record(b'V', 2, &[0x01, 0x00]));
    bytes.extend_from_slice(&[0xff, 0xff]);
    let path = written("empty", "empty.eva", &bytes);
    let made = run_words(&["frame", path.to_str().expect("utf-8")]);
    assert_eq!(made.code, Code::Usage, "{}", made.out);
    assert!(made.err.contains("nothing to show"), "{}", made.err);
    assert!(
        made.err.contains("evan check"),
        "say where to look: {}",
        made.err
    );
}

// ---- the corpus ----------------------------------------------------------------

/// Every sample in the repository, checked and drawn.
///
/// This is the loop the whole milestone is judged by: the framing, the rewrite and the three
/// renderings have to hold for fourteen real files, and a claim that only survives a fixture of
/// my own making is worth what it cost to write.
#[test]
fn every_sample_here_checks_holds_and_draws() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research/samples");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("{} is not here, nothing checked", dir.display());
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "eva"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "{} holds no .eva files", dir.display());
    for path in &paths {
        let name = path.to_str().expect("utf-8");
        let checked = run_words(&["check", name]);
        assert_eq!(
            checked.code,
            Code::Ok,
            "{}: {}\n{}",
            path.display(),
            checked.err,
            checked.out
        );
        assert!(checked.out.contains("byte-exact"), "{}", checked.out);

        let dumped = run_words(&["dump", name]);
        assert_eq!(dumped.code, Code::Ok, "{}", dumped.err);
        // The dump prints one line per record, and the check counts them out of the same walk:
        // the two numbers are the same fact obtained two ways, which is the point of having both.
        let machine = run_words(&["check", "--json", name]);
        assert_eq!(
            counted(&machine.out, "records"),
            Some(dumped.out.lines().count()),
            "{}: the dump and the check disagree about how many records there are",
            path.display()
        );

        let middle = run_words(&["frame", "--svg", name]);
        assert_eq!(middle.code, Code::Ok, "{}: {}", path.display(), middle.err);
        assert!(
            middle.out.starts_with("<?xml"),
            "{}: {}",
            path.display(),
            middle.out
        );
        assert!(middle.out.ends_with("</svg>\n"), "{}", path.display());
    }
}
