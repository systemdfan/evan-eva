// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The edit report, tested against the files it is made about.
//!
//! These are the rules both front doors read out of one run of [`evan_view::edit`]: what a report
//! says, what a document says, and which findings are allowed to decide an answer. They live here
//! rather than beside either door for the reason the whole shared layer lives here - a terminal and
//! a page that described the same patch in two different words would leave a person deciding which
//! door to believe, and that is not a question about their patch.
//!
//! The kernel's own rules - what a splice does, what it refuses - are tested in
//! `crates/evan/tests/edit.rs`. Nothing here re-tests them: what is under test is the report of a
//! run, which is a different thing to get wrong.

use evan_format::{Level, Policy, Status};
use evan_view::edit::{self, Applied, Claim, Undo, Written};

// ---- the fixtures --------------------------------------------------------------

/// One record as it sits in a file: the tag, the attribute, the payload, whose length comes from the
/// framing's own table and is not written out here.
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

/// The smallest file with a page, a level, a duration and a shape to draw - the same shape the other
/// two test files write, because a report about a file should be tested against a file.
///
/// The four records start where the header ends: `'V`' at `0x0c`, `'I`' at `0x10`, `'P`' at `0x16`
/// and the `'L`' at `0x19`, with the `0xff 0xff` at `0x25` and the file 39 bytes long.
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

/// The same file with `count` more `'L`' records before the terminator, twelve bytes apiece.
///
/// A file with enough records in it to ask a patch for fourteen changes, which is the only way to
/// test what a report does with a patch longer than a screen.
fn long(count: usize) -> Vec<u8> {
    let mut out = show();
    out.truncate(out.len() - 2);
    for _ in 0..count {
        out.extend(record(b'L', 2, &spliced(0, &[(0, 0), (0, 0)])));
    }
    out.extend_from_slice(&[0xff, 0xff]);
    out
}

/// The same file with one `'R`' before the terminator: a record that names an object by counting the
/// objects before it, which is what the renumbering note is about.
fn copying() -> Vec<u8> {
    let mut out = show();
    out.truncate(out.len() - 2);
    out.extend(record(b'R', 15, &[0x01, 0x09, 0x42, 0x09, 0x05]));
    out.extend_from_slice(&[0xff, 0xff]);
    out
}

/// One record's payload as the patch grammar spells it: hex digits in pairs.
fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::new(), |built, byte| built + &format!("{byte:02x}"))
}

/// Reads a file, reads a patch, and reports. The way both doors do it, in one place here.
fn patched(data: &[u8], text: &str) -> Applied {
    let stream = evan_format::parse(data).expect("the fixtures are framed");
    edit::patch(
        "fixture.eva",
        Policy::default(),
        &stream,
        Level(0x0100),
        data,
        text,
    )
    .expect("these patches are ones the fixtures take")
}

/// A report's answer about a file that was asked to write nothing anywhere, which is every test here
/// except the one about writing.
fn nowhere() -> Written {
    Written::Nothing {
        ask: "--output FILE writes the patched file",
    }
}

/// One field of a document, for a test that wants one number and nothing else. No JSON parser: a
/// second reader of these documents would be a second thing to keep honest.
fn number(document: &str, key: &str) -> Option<String> {
    let (_, rest) = document.split_once(&format!("\"{key}\":"))?;
    let taken: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    (!taken.is_empty()).then_some(taken)
}

// ---- the report ----------------------------------------------------------------

#[test]
fn a_report_answers_the_four_questions_in_this_order() {
    let data = show();
    let made = patched(&data, "remove 0x19");
    let report = made.text(&made.problems(), &made.notes(), &nowhere());
    let lines: Vec<&str> = report.lines().collect();
    // What was asked, what came out, what it cost, and what this build claims about it - in that
    // order, with the label in the first column so a person scanning a screen finds the line they
    // came for. Both doors print these exact lines.
    assert_eq!(lines[0], "file     fixture.eva", "{report}");
    assert!(lines[1].starts_with("read     "), "{report}");
    assert_eq!(lines[2], "level    0x0100 declared", "{report}");
    assert!(lines[3].starts_with("patch    "), "{report}");
    let place = |label: &str| {
        lines
            .iter()
            .position(|line| line.starts_with(label))
            .unwrap_or_else(|| panic!("{label} belongs in the report: {report}"))
    };
    assert!(place("size") > place("patch"), "{report}");
    assert!(place("undo") > place("patch"), "{report}");
    assert!(place("size") > place("undo"), "{report}");
    assert!(place("records") > place("size"), "{report}");
    assert!(place("result") > place("records"), "{report}");
    assert!(place("written") > place("result"), "{report}");
    assert_eq!(
        lines.last().copied().expect("a last line"),
        "verdict  applied: the result walks, with the 3 record(s) the patch asked for",
        "{report}"
    );
}

#[test]
fn a_document_says_the_same_numbers_in_its_own_shape() {
    let data = show();
    let made = patched(&data, "insert-after 0x16 'L' 2 00000000000000a00000");
    let report = made.text(&made.problems(), &made.notes(), &nowhere());
    let document = made.json(&made.problems(), &made.notes(), &nowhere());
    assert!(document.contains("\"verb\":\"edit\""), "{document}");
    assert!(document.contains("\"ok\":true"), "{document}");
    // The same four counts, in both shapes. A script that compares a page's document with a
    // terminal's report should be diffing two lists and not re-deriving one from the other. The sizes
    // and the record counts are nested pairs in the document and arrows in the report, because a
    // before-and-after is one fact and not two.
    assert!(
        document.contains("\"size\":{\"file\":39,\"patched\":51}"),
        "{document}"
    );
    assert!(
        document.contains("\"records\":{\"file\":4,\"patched\":5}"),
        "{document}"
    );
    assert_eq!(
        number(&document, "added").as_deref(),
        Some("1"),
        "{document}"
    );
    assert_eq!(
        number(&document, "removed").as_deref(),
        Some("0"),
        "{document}"
    );
    assert!(report.contains("size     39 -> 51 bytes (+12)"), "{report}");
    assert!(report.contains("records  4 -> 5"), "{report}");
    // An offset is decimal in the document and hexadecimal in the report, which is the one place the
    // two shapes do not spell a number the same way: a script parses one and a person reads the other.
    assert!(
        document.contains("\"insertedAt\":[25]"),
        "where the new record landed: {document}"
    );
    assert!(report.contains("new      0x00000019"), "{report}");
    // The reading is in both, because every number below it depends on it.
    assert!(document.contains("\"hasContainer\":true"), "{document}");
    assert!(report.contains("with a container"), "{report}");
}

#[test]
fn a_report_prints_a_screen_of_a_patch_and_counts_the_rest() {
    // Fourteen changes is more than a screen, and the verdict is the line a person came for. The
    // lines are not hidden from anyone who wants them: the document carries all of them.
    let made = {
        let mut lines: Vec<String> = (0..12)
            .map(|count| format!("remove 0x{:x}", 0x25 + 12 * count))
            .collect();
        lines.push("remove 0x19".to_string());
        lines.push("remove 0x16".to_string());
        patched(&long(12), &lines.join("\n"))
    };
    let report = made.text(&made.problems(), &made.notes(), &nowhere());
    let shown = report
        .lines()
        .filter(|line| line.starts_with("         "))
        .count();
    assert_eq!(
        shown,
        12 + 1,
        "twelve lines and one about the rest:\n{report}"
    );
    assert!(report.contains("2 more: --json has every line"), "{report}");
    // The way back is not among those thirteen lines. Fourteen removals in a row have no undo of their
    // own - every copy would come back after the same surviving record - and a refusal is one line,
    // not a screen.
    assert!(report.contains("undo     none of its own:"), "{report}");
    assert!(
        report.contains("patch    14 changes, 14 record(s) removed"),
        "{report}"
    );
    let document = made.json(&made.problems(), &made.notes(), &nowhere());
    assert_eq!(
        number(&document, "changes").as_deref(),
        Some("14"),
        "{document}"
    );
    assert_eq!(
        number(&document, "removed").as_deref(),
        Some("14"),
        "{document}"
    );
    assert_eq!(
        document.matches("remove 0x").count(),
        14,
        "the document holds every line of it"
    );
}

#[test]
fn a_self_test_says_the_count_and_prints_nothing_else_about_the_changes() {
    // The changes of a self test are the file, written down a second time. Three thousand of them
    // would bury the one line that answers the question that was asked.
    let data = show();
    let stream = evan_format::parse(&data).expect("the fixture is framed");
    let made = edit::self_test(
        "fixture.eva",
        Policy::default(),
        &stream,
        Level(0x0100),
        &data,
    )
    .expect("the fixture comes back");
    let report = made.text(&made.problems(), &made.notes(), &nowhere());
    assert!(
        report.contains("patch    4 changes, one for every record in the file"),
        "{report}"
    );
    assert!(!report.contains("replace 0x"), "{report}");
    assert!(
        report.contains("verdict  held: the file came back byte for byte"),
        "{report}"
    );
    assert_eq!(
        made.claim,
        Claim::Reproduce {
            first: None,
            same_length: true
        },
        "the claim this run was making is in the report that answers it"
    );
    let document = made.json(&made.problems(), &made.notes(), &nowhere());
    assert!(
        document.contains("\"selfTest\":\"byte-exact\""),
        "{document}"
    );
    // And the patch text is empty rather than four lines of the file described twice.
    assert!(document.contains("\"patch\":\"\""), "{document}");
}

// ---- the way back --------------------------------------------------------------

#[test]
fn a_report_prints_the_way_back_beside_the_patch() {
    let made = patched(&show(), "remove 0x16");
    let report = made.text(&made.problems(), &made.notes(), &nowhere());
    assert!(
        report.contains("undo     1 change, counted in the patched file"),
        "{report}"
    );
    assert!(
        report.contains("         insert-after 0x00000010 'P' 0 32"),
        "the 'P' record comes back after the 'I' it followed: {report}"
    );
}

#[test]
fn the_undo_a_report_printed_takes_the_file_back_through_the_same_door() {
    // The claim an undo stack is built on, and it is tested through the door it would be used from:
    // the lines a report printed are handed back as a patch, and the file has to arrive where it
    // started. A replacement whose payload is a different length and an insertion behind it move every
    // byte after them, which is the case that makes an offset-by-position undo wrong.
    let data = show();
    let made = patched(
        &data,
        "replace 0x10 'I' 4 028001e0\ninsert-after 0x19 'L' 2 00000000000000a00000",
    );
    let back = match &made.undo {
        Some(Undo::Back(lines)) => lines.clone(),
        other => panic!("a replacement with an insertion behind it has an undo: {other:?}"),
    };
    assert_eq!(
        back,
        "replace 0x00000010 'I' 4 014000f0\nremove 0x00000025\n",
        "the replacement is written back where it still stands, and the added record is the one thing \
         found by position rather than by name"
    );
    let stream = evan_format::parse(&made.patched).expect("the patched file walks");
    let undone = edit::patch(
        "fixture.eva",
        Policy::default(),
        &stream,
        Level(0x0100),
        &made.patched,
        &back,
    )
    .expect("the undo is a patch this file takes");
    assert_eq!(undone.patched, data, "the lines are the way back");
    assert!(undone.problems().is_empty(), "{:?}", undone.problems());
}

#[test]
fn a_patch_with_no_undo_of_its_own_says_so_and_changes_nothing_else() {
    // The file's first record goes out, and there is nothing left in front of it to name. The patch
    // applied and the result walks, so the undo's absence is a fact about the change list and not a
    // claim that came false: neither the verdict nor the document's `ok` moves, and the sentence is
    // the kernel's, unchanged on the way out.
    let made = patched(&show(), "remove 0x0c");
    let why = match &made.undo {
        Some(Undo::Refused(why)) => why.clone(),
        other => panic!("nothing is in front of the first record: {other:?}"),
    };
    assert!(
        why.starts_with("0x0000000c is the file's first record"),
        "{why}"
    );
    assert!(made.problems().is_empty(), "{:?}", made.problems());
    let report = made.text(&made.problems(), &made.notes(), &nowhere());
    assert!(
        report.contains("undo     none of its own: 0x0000000c"),
        "{report}"
    );
    assert!(
        report.contains("verdict  applied: the result walks, with the 3 record(s)"),
        "{report}"
    );
    let document = made.json(&made.problems(), &made.notes(), &nowhere());
    assert!(document.contains("\"undo\":{\"why\":"), "{document}");
    assert!(document.contains("\"ok\":true"), "{document}");
}

#[test]
fn a_self_test_has_no_undo_because_the_patch_it_applied_was_the_file() {
    let data = show();
    let stream = evan_format::parse(&data).expect("the fixture is framed");
    let made = edit::self_test(
        "fixture.eva",
        Policy::default(),
        &stream,
        Level(0x0100),
        &data,
    )
    .expect("the fixture comes back");
    assert_eq!(made.undo, None, "{made:?}");
    let report = made.text(&made.problems(), &made.notes(), &nowhere());
    assert!(!report.contains("undo"), "{report}");
    let document = made.json(&made.problems(), &made.notes(), &nowhere());
    assert!(document.contains("\"undo\":null"), "{document}");
}

#[test]
fn a_host_that_arrives_holding_no_changes_is_told_what_that_undoes() {
    // `edit::changes` is the other door's entry point - a command line's switches become one `Op`
    // without a line of text to write down and re-read - and a host whose list is empty has to get an
    // answer that is neither a refusal nor a silence. The way back says what it takes, which is
    // nothing, and the bytes are the bytes.
    let data = show();
    let stream = evan_format::parse(&data).expect("the fixture is framed");
    let made = edit::changes(
        "fixture.eva",
        Policy::default(),
        &stream,
        Level(0x0100),
        &data,
        &[],
    )
    .expect("no change is still a run");
    assert_eq!(made.undo, Some(Undo::Back(String::new())), "{made:?}");
    assert_eq!(made.patched, data, "and no byte moved");
    let report = made.text(&made.problems(), &made.notes(), &nowhere());
    assert!(
        report.contains("undo     nothing at all, because the patch changed nothing"),
        "{report}"
    );
    assert!(made.problems().is_empty(), "{:?}", made.problems());
    let document = made.json(&made.problems(), &made.notes(), &nowhere());
    assert!(document.contains("\"undo\":{\"patch\":\"\"}"), "{document}");
}

#[test]
fn the_undo_of_a_patch_longer_than_a_screen_is_a_screen_too() {
    // Fourteen changes is two screens, and the restraint that keeps a long patch from burying the
    // verdict has to hold for the way back as well, since the undo of a long patch is exactly as long
    // as the patch. These are every other record: one is left in front of each, so the undo exists.
    let patch: Vec<String> = (0..14)
        .map(|count| format!("remove 0x{:x}", 0x25 + 24 * count))
        .collect();
    let made = patched(&long(30), &patch.join("\n"));
    let report = made.text(&made.problems(), &made.notes(), &nowhere());
    let lines: Vec<&str> = report.lines().collect();
    let undo = lines
        .iter()
        .position(|line| line.starts_with("undo"))
        .expect("an undo line");
    let indented = |block: &[&str]| {
        block
            .iter()
            .filter(|line| line.starts_with("         "))
            .count()
    };
    assert_eq!(
        indented(&lines[..undo]),
        12 + 1,
        "twelve lines and one about the rest:\n{report}"
    );
    assert_eq!(
        indented(&lines[undo..]),
        12 + 1,
        "and the same count for the way back:\n{report}"
    );
    assert!(
        report.contains("undo     14 changes, counted in the patched file"),
        "{report}"
    );
    assert_eq!(
        report.matches("2 more: --json has every line").count(),
        2,
        "{report}"
    );
    let document = made.json(&made.problems(), &made.notes(), &nowhere());
    assert_eq!(
        document.matches("insert-after 0x").count(),
        14,
        "the document holds every line of it"
    );
}

// ---- what decides the verdict --------------------------------------------------

#[test]
fn what_a_file_leaves_undecided_is_never_a_reason_to_refuse_a_file() {
    // Bytes past the terminator, a resynchronisation byte and copy records downstream of an insertion
    // are all true things about the result and none of them is this build getting anything wrong, so
    // they are notes: they go on the report and do not touch the verdict or the exit code.
    let mut data = show();
    data.extend_from_slice(b"trailer");
    let made = patched(&data, "remove 0x19");
    let notes = made.notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].contains("7 byte(s) past the terminator"),
        "{notes:?}"
    );
    assert!(made.problems().is_empty(), "{made:?}");
    let report = made.text(&made.problems(), &notes, &nowhere());
    assert!(
        report.contains("notes    1 the run leaves behind:"),
        "{report}"
    );
    assert!(
        report.starts_with("file") && report.contains("verdict  applied"),
        "{report}"
    );
}

#[test]
fn a_resynchronisation_byte_belongs_to_the_file_and_survives_a_removal() {
    // A `0x00` between two records is not part of either of them: the walk drops it to get back in
    // step, and a patch that splices records around it carries it across untouched. The report says
    // so, because a person comparing the file before and after should not have to work out where the
    // byte came from.
    let mut data = show();
    data.insert(0x19, 0);
    let made = patched(&data, "remove 0x1a");
    assert_eq!(made.resyncs_after, 1, "{made:?}");
    assert!(made.problems().is_empty(), "{:?}", made.problems());
    let notes = made.notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].contains("belong to the file and not to either neighbour"),
        "{notes:?}"
    );
    assert!(made.patched.contains(&0), "the byte is still in the file");
}

#[test]
fn the_copies_downstream_of_an_insertion_are_counted_and_not_renumbered() {
    // `apply` does not renumber the source offsets a copy record holds, and this is the reason the
    // note exists rather than a fix: a record added upstream may make the number mean the next object
    // along, which is a question about what the file was meant to show and not about whether the
    // splice worked.
    let made = patched(&copying(), "insert-after 0x10 'L' 2 00000000000000a00000");
    let shifted = made.shifted.expect("a copy record lies past the insertion");
    assert_eq!((shifted.after, shifted.copies), (0x10, 1), "{shifted:?}");
    let notes = made.notes();
    assert!(
        notes[0].contains("1 record(s) after 0x00000010"),
        "{notes:?}"
    );
    assert!(made.problems().is_empty(), "{:?}", made.problems());
    // Inserted downstream of the copy record, the same patch has nothing to warn about.
    let after = patched(&copying(), "insert-after 0x25 'L' 2 00000000000000a00000");
    assert_eq!(after.shifted, None, "{after:?}");
    assert!(after.notes().is_empty(), "{:?}", after.notes());
}

#[test]
fn a_claim_that_did_not_hold_is_a_problem_and_the_verdict_says_how_many() {
    // The three findings that decide the exit code are framing ones, and the report's last line is
    // not a positive sentence while any of them stands.
    let made = patched(&show(), "remove 0x19");
    let found = vec!["the patched file has no 0xff terminator".to_string()];
    let report = made.text(&found, &made.notes(), &nowhere());
    assert!(
        report.contains("verdict  1 claim(s) did not hold:"),
        "{report}"
    );
    assert!(
        report.ends_with("         the patched file has no 0xff terminator\n"),
        "{report}"
    );
    assert!(!report.contains("verdict  applied"), "{report}");
    let document = made.json(&found, &made.notes(), &nowhere());
    assert!(document.contains("\"ok\":false"), "{document}");
    assert!(document.contains("\"problems\":["), "{document}");
}

// ---- the two ways in ----------------------------------------------------------

#[test]
fn a_change_read_from_text_and_a_change_handed_over_are_one_file() {
    // The door a command line comes in through has already made an `Op`; the door a patch file comes
    // in through reads one. Both routes are tested here because the two doors' bytes have to be the
    // same bytes, and the only way to know they are is to make both and look.
    let data = show();
    let stream = evan_format::parse(&data).expect("the fixture is framed");
    let by_text = patched(&data, "insert-after 0x16 'L' 2 00000000000000a00000");
    let one = evan_format::edit::spec::parse("insert-after 0x16 'L' 2 00000000000000a00000")
        .expect("the same words as a patch file");
    let by_changes = edit::changes(
        "fixture.eva",
        Policy::default(),
        &stream,
        Level(0x0100),
        &data,
        &one,
    )
    .expect("the same change as a change");
    assert_eq!(by_text.patched, by_changes.patched, "two routes, one file");
    assert_eq!(by_text.inserted, by_changes.inserted);
    assert_eq!(by_text.notes(), by_changes.notes());
    // The one difference is that a self test has no lines to print, which is the only thing the two
    // entry points are allowed to disagree about.
    assert_eq!(
        by_text.patch,
        evan_format::edit::spec::render(&one),
        "the report keeps the patch it was given"
    );
}

#[test]
fn a_payload_is_the_bytes_the_record_holds_and_not_a_length() {
    // A patch spells a record's tag, attribute and payload and nothing else: the length comes from the
    // framing's table when the file is read back, which is why `014000f0` beside an `'I`' with
    // attribute 4 is a whole record and why a report's arithmetic is a claim about the walk rather
    // than about what was written.
    let data = show();
    let made = patched(
        &data,
        &format!("replace 0x10 'I' 4 {}", hex(&[0x02, 0x80, 0x01, 0xe0])),
    );
    assert_eq!(
        made.bytes_after,
        data.len(),
        "the same length, because the same length is what attribute 4 means"
    );
    assert_eq!(
        &made.patched[0x10..0x16],
        &[b'I', 4, 0x02, 0x80, 0x01, 0xe0][..]
    );
    let report = made.text(&made.problems(), &made.notes(), &nowhere());
    assert!(
        report.contains("size     39 -> 39 bytes\n"),
        "a patch that cost nothing says so once: {report}"
    );
    assert_eq!(made.status_after, Some(Status::End), "{made:?}");
}

#[test]
fn a_patch_that_was_read_and_refused_says_which_line_and_which_offset() {
    // The two refusals are two arms because they are two different sentences to fix, and neither is
    // re-worded on the way out: a person holding a patch file needs the line number, and a person who
    // named an offset needs the file's own numbers back.
    let grammar = edit::patch(
        "fixture.eva",
        Policy::default(),
        &evan_format::parse(&show()).expect("framed"),
        Level(0x0100),
        &show(),
        "remove 0x10\nnope\n",
    )
    .expect_err("not a patch");
    assert!(grammar.to_string().contains("line 2"), "{grammar}");
    let splice = edit::patch(
        "fixture.eva",
        Policy::default(),
        &evan_format::parse(&show()).expect("framed"),
        Level(0x0100),
        &show(),
        "remove 0x0",
    )
    .expect_err("not a record");
    assert!(splice.to_string().contains("0x00000000"), "{splice}");
    assert!(splice.to_string().contains("are 4 of them"), "{splice}");
}
