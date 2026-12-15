// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The claims, tested against the files they are made about.
//!
//! These tests moved here with [`evan_view::check`], and they are the reason it moved: the exit
//! code a terminal shows and the `"ok"` a page branches on are both `problems` being empty, so
//! what decides them belongs where both front doors can reach it and nowhere else. A rule stated
//! twice has already been shown to drift - one door counted a scene with no frames as a problem
//! and the other did not - so each rule is stated once here, in the words the reports use.

use evan_format::plan::Timeline;
use evan_format::scene::Dropped;
use evan_format::{Builder, Level, Needs, Policy, Status, Stream, Walk};
use evan_view::check::Check;

// ---- the fixtures --------------------------------------------------------------

/// One record as it sits in a file: the tag, the attribute, the payload. The payload's length
/// comes from the framing's own table, so it is not written out here - see
/// `docs/format/framing.md`, and the same helper in `crates/evan-cli/tests/cli.rs`.
fn record(tag: u8, attr: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag, attr];
    out.extend_from_slice(body);
    out
}

/// A b16 as the file holds it.
fn b16(value: i16) -> [u8; 2] {
    value.to_be_bytes()
}

/// A `'L`' payload: the link word, then the points.
fn spliced(link: i16, points: &[(i16, i16)]) -> Vec<u8> {
    let mut body = b16(link).to_vec();
    for (x, y) in points {
        body.extend_from_slice(&b16(*x));
        body.extend_from_slice(&b16(*y));
    }
    body
}

/// The smallest file with a page, a level, a duration and a shape to draw - the same shape
/// `crates/evan-cli/tests/cli.rs` writes, because a claim about a file should be tested against a
/// file and not against a struct.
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

/// Reads `data` the way both front doors read it and asks it the questions.
///
/// The frames and the duration come from a [`Timeline`] the same way `evan check` makes one - a
/// check that never tried to build a timeline could not report that a file has no frames.
fn ask(data: &[u8]) -> Check {
    let stream = evan_format::parse(data).expect("the fixture is framed");
    let mut builder = Builder::new(Level(0x0100), Policy::default());
    for entry in stream.records() {
        builder.push(entry);
    }
    let scene = builder.finish();
    let timeline = Timeline::new(&scene);
    Check::of(
        "fixture.eva",
        Policy::default(),
        data,
        &stream,
        &scene,
        timeline.frames.len(),
        timeline.total_cs,
    )
}

// ---- the claims ----------------------------------------------------------------

#[test]
fn a_file_the_walk_read_whole_has_nothing_to_complain_about() {
    let data = show();
    let checked = ask(&data);
    assert!(checked.problems().is_empty(), "{checked:?}");
    let report = checked.text(&[], &[]);
    assert!(
        report.contains("verdict  held"),
        "the text form says the same thing as the empty list: {report}"
    );
    assert!(checked.json(&[], &[]).contains("\"ok\":true"));
    // The rewrite is the claim a host cannot make for itself without a writer, so it is the one
    // worth pinning to a number rather than to a word.
    assert_eq!(checked.rewrite, None, "{checked:?}");
    assert_eq!(checked.trailing, 0);
    assert_eq!(checked.consumed, data.len());
    assert_eq!(checked.level, Some(Level(0x0100)));
    assert_eq!(checked.read_at, Level(0x0100), "declared, so used");
}

#[test]
fn bytes_past_the_terminator_are_a_framing_problem_and_not_a_rewrite_one() {
    let mut data = show();
    data.extend_from_slice(b"trailer");
    let checked = ask(&data);

    assert_eq!(checked.trailing, 7, "{checked:?}");
    // The records this build read do go back out as the same bytes: the seven are past the
    // terminator, and nothing in the reading claimed them. Calling that a rewrite that differs
    // would count one fact twice and name `t` as a byte the writer was wrong about.
    assert_eq!(checked.rewrite, None, "{checked:?}");

    let problems = checked.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("byte(s) after the terminator"),
        "{problems:?}"
    );
    let document = checked.json(&problems, &checked.notes());
    assert!(
        document.contains("\"rewrite\":\"byte-exact\""),
        "{document}"
    );
    assert!(document.contains("\"trailing\":7"), "{document}");
    assert!(document.contains("\"ok\":false"), "{document}");
}

#[test]
fn a_walk_that_never_found_the_terminator_says_so_once() {
    // `evan_format::parse` will not hand back an unterminated stream - it returns an `Error`, and
    // both front doors turn that into a refusal rather than a report - so this is a `Stream` with
    // one field changed, to see how the claim is worded. It is the same claim about a file a
    // reader could start walking and never finish.
    let data = show();
    let parsed = evan_format::parse(&data).expect("the fixture is framed");
    let walked = Stream {
        header: parsed.header,
        walk: Walk {
            status: Status::Unterminated,
            ..parsed.walk.clone()
        },
    };
    let mut builder = Builder::new(Level(0x0100), Policy::default());
    for entry in walked.records() {
        builder.push(entry);
    }
    let scene = builder.finish();
    let timeline = Timeline::new(&scene);
    let checked = Check::of(
        "cut.eva",
        Policy::default(),
        &data,
        &walked,
        &scene,
        timeline.frames.len(),
        timeline.total_cs,
    );

    let problems = checked.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("no 0xff terminator"), "{problems:?}");
    // One sentence, because the bytes the walk never reached are that sentence's business: a
    // second one about bytes "after the terminator" would name a terminator this walk never found.
    assert!(
        !problems[0].contains("after the terminator"),
        "{problems:?}"
    );
    // The rewrite is still exact over what was read; the missing two bytes are the terminator this
    // reader writes and the walk never found, and that is the framing sentence's business.
    assert_eq!(checked.rewrite, None, "{checked:?}");
}

#[test]
fn a_level_that_was_assumed_is_reported_as_an_assumption() {
    let name = b"EVA-Sharp ";
    let mut data = vec![b'#', name.len() as u8];
    data.extend_from_slice(name);
    data.extend(record(b'I', 4, &[0x01, 0x40, 0x00, 0xf0]));
    data.extend(record(b'P', 0, &[50]));
    data.extend(record(b'L', 2, &spliced(0, &[(0, 0), (160, 0)])));
    data.extend_from_slice(&[0xff, 0xff]);
    let checked = ask(&data);

    // `level` is what the file said, which is nothing, and `read_at` is what this build used. The
    // two fields exist separately so that an assumption cannot be read as a fact.
    assert_eq!(checked.level, None, "{checked:?}");
    assert_eq!(checked.read_at, Level(0x0100), "{checked:?}");
    let problems = checked.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("no 'V' record, so the level is assumed"),
        "{problems:?}"
    );
    let document = checked.json(&problems, &[]);
    assert!(document.contains("\"level\":null"), "{document}");
    assert!(document.contains("\"levelDeclared\":false"), "{document}");
    assert!(document.contains("\"readAt\":256"), "{document}");
    assert!(document.contains("\"ok\":false"), "{document}");
}

#[test]
fn a_scene_with_no_frames_is_a_problem_because_there_is_nothing_to_draw() {
    let name = b"EVA-Sharp ";
    let mut data = vec![b'#', name.len() as u8];
    data.extend_from_slice(name);
    data.extend(record(b'V', 2, &[0x01, 0x00]));
    data.extend(record(b'I', 4, &[0x01, 0x40, 0x00, 0xf0]));
    data.extend_from_slice(&[0xff, 0xff]);
    let checked = ask(&data);

    let problems = checked.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("no frame"), "{problems:?}");
    assert_eq!(checked.scene.frames, 0, "{checked:?}");
    assert_eq!(checked.scene.total_cs, 0, "{checked:?}");
}

#[test]
fn what_the_file_asked_for_is_a_note_and_never_a_problem() {
    // Nearly every real file wants a gradient, a font or a motion table, and `docs/STATUS.md`
    // lists those as not recovered. A verdict that counted them would be `false` for almost every
    // file in existence, which is the same as telling the caller nothing - so they are counted
    // separately, here, and the split is pinned rather than assumed.
    let checked = ask(&show());
    assert!(checked.notes().is_empty(), "{checked:?}");

    let wanting = evan_view::check::Check {
        dropped: Dropped {
            unmodelled: 3,
            ..Dropped::default()
        },
        needs: vec![(4, Needs::MotionTable), (7, Needs::CastCorners)],
        ..checked.clone()
    };
    assert_eq!(wanting.problems(), checked.problems());
    assert!(
        wanting.json(&[], &wanting.notes()).contains("\"ok\":true"),
        "a note cannot change a verdict"
    );

    let notes = wanting.notes();
    assert_eq!(notes.len(), 2, "{notes:?}");
    let text = checked.text(&[], &notes);
    assert!(text.contains("notes    2 the file asked for:"), "{text}");
    assert!(text.contains("motion-table"), "{text}");
    assert!(
        wanting
            .text(&[], &notes)
            .contains("3 record(s) asked for something"),
        "{text}"
    );
}

#[test]
fn one_file_produces_one_reading_in_the_words_both_doors_use() {
    // The check report opens with the same sentence `evan info` and the wasm module's `frame`
    // report use, because a file has one reading and a report that described another would be a
    // second opinion about the same bytes.
    let checked = ask(&show());
    let report = checked.text(&[], &[]);
    let line = report
        .lines()
        .find(|line| line.starts_with("read     "))
        .expect("the reading line is always printed");
    assert_eq!(
        line,
        format!("read     {}", evan_view::text::reading(&Policy::default()))
    );
    assert!(checked.json(&[], &[]).contains("\"read\":"));
}

#[test]
fn the_report_names_the_file_and_the_document_carries_the_same_name() {
    // A wasm host has no path, so the line is left out rather than printed blank, and the document
    // says `""` - which is its own answer, and not the same as a missing field.
    let checked = ask(&show());
    assert!(checked.text(&[], &[]).contains("file     fixture.eva"));
    let data = show();
    let stream = evan_format::parse(&data).expect("framed");
    let mut builder = Builder::new(Level(0x0100), Policy::default());
    for entry in stream.records() {
        builder.push(entry);
    }
    let scene = builder.finish();
    let timeline = Timeline::new(&scene);
    let nameless = Check::of(
        "",
        Policy::default(),
        &data,
        &stream,
        &scene,
        timeline.frames.len(),
        timeline.total_cs,
    );
    assert!(
        !nameless.text(&[], &[]).contains("file     "),
        "{}",
        nameless.text(&[], &[])
    );
    assert!(nameless.json(&[], &[]).contains("\"file\":\"\""));
    assert_eq!(
        nameless.problems(),
        checked.problems(),
        "a name is not a claim"
    );
}
