// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//! The boundary, checked from the host side: what the numbers mean, and what comes back.
//!
//! [`evan_wasm::run`] is called directly here, with bytes in a slice, because a verb's meaning
//! does not need a pointer. `crates/evan-wasm/smoke.mjs` is the other half: it loads the `.wasm`
//! a real build produced and goes through `eva_alloc`, `eva_run` and `eva_free`, which nothing
//! short of a wasm host can exercise. Between them the two cover the crate: this file says what
//! the numbers are for, that one says a host can actually reach them.

use std::path::Path;

use evan_wasm::{
    answer, json_wanted, reading, run, Answer, ABI, FLAG_ALPHA, FLAG_BODY, FLAG_BOUNDS, FLAG_BYTES,
    FLAG_DRIVER_SHIFT, FLAG_JSON, FLAG_NAMED_ONLY, FLAG_NO_CONTAINER, FLAG_POINTS, FLAG_SELF_TEST,
    FLAG_SVG, MOMENT_FIRST, VERBS, VERB_CHECK, VERB_DUMP, VERB_EDIT, VERB_FRAME, VERB_INFO,
    VERB_PAGES,
};

/// One record as it sits in a file.
fn record(tag: u8, attr: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag, attr];
    out.extend_from_slice(body);
    out
}

/// The smallest file with a page, a duration and a shape to draw: `'V`' `0x0100`, `'I`' 320×240,
/// `'P`' closing a 50cs page, a two-point `'L`', and the `ff ff` every sample ends with.
fn show() -> Vec<u8> {
    let name = b"EVA-Sharp ";
    let mut out = vec![b'#', name.len() as u8];
    out.extend_from_slice(name);
    out.extend(record(b'V', 2, &[0x01, 0x00]));
    out.extend(record(b'I', 4, &[0x01, 0x40, 0x00, 0xf0]));
    out.extend(record(b'P', 0, &[50]));
    let mut points = vec![0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    points.extend_from_slice(&160i16.to_be_bytes());
    points.extend_from_slice(&0i16.to_be_bytes());
    out.extend(record(b'L', 2, &points));
    out.extend_from_slice(&[0xff, 0xff]);
    out
}

/// A file whose pages were never closed, so there is nothing on any frame.
fn no_frames() -> Vec<u8> {
    let name = b"EVA-Sharp ";
    let mut out = vec![b'#', name.len() as u8];
    out.extend_from_slice(name);
    out.extend(record(b'V', 2, &[0x01, 0x00]));
    out.extend_from_slice(&[0xff, 0xff]);
    out
}

/// A sample from the repository, or `None` where they are not kept.
fn sample(name: &str) -> Option<Vec<u8>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/samples")
        .join(name);
    std::fs::read(path).ok()
}

/// One field of one document, for a test that wants a number and nothing else.
///
/// No JSON parser: this file only ever asks for one integer at a time, and a parser would be a
/// second reader to keep honest.
fn number(document: &str, key: &str) -> Option<String> {
    let (_, rest) = document.split_once(&format!("\"{key}\":"))?;
    let taken: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    (!taken.is_empty()).then_some(taken)
}

/// One verb's buffer: a patch, the `0x00` that ends it, and the file it is a patch for.
///
/// Written here rather than passed in as two arguments because the point of the shape is that a host
/// has one buffer and one length: a test that handed the two halves separately would not be testing
/// the split.
fn both(patch: &str, file: &[u8]) -> Vec<u8> {
    let mut out = patch.as_bytes().to_vec();
    out.push(0);
    out.extend_from_slice(file);
    out
}

/// A scratch directory, and the one arrangement the two-door test needs: the same bytes in a file.
fn scratch(what: &str, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("evan-wasm-{}-{what}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a writable scratch directory");
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("a writable scratch directory");
    path
}

// ---- the numbers themselves ----------------------------------------------------

#[test]
fn the_six_verbs_are_the_ones_the_command_has_in_the_order_it_lists_them() {
    // The numbers a host sends, checked against the words they stand for. `evan-cli` owns the
    // list's order through its `--help`, and a host reading `info` off index 0 is relying on
    // this test more than on anything else in the repository.
    assert_eq!(VERBS, ["info", "pages", "dump", "check", "frame", "edit"]);
    assert_eq!(
        [VERB_INFO, VERB_PAGES, VERB_DUMP, VERB_CHECK, VERB_FRAME, VERB_EDIT],
        [0, 1, 2, 3, 4, 5]
    );
    assert_eq!(
        ABI, 1,
        "a host that was built against another shape must be able to tell"
    );
}

#[test]
fn no_moment_means_the_first_frame_and_not_the_last() {
    // A host that has no moment to send sends `MOMENT_FIRST`, and the one thing that must not
    // happen is for a missing moment to be read as the last frame of a show: a page that opens on
    // its own ending is the bug this constant exists to avoid.
    let made = run(VERB_FRAME, MOMENT_FIRST, 0, &show());
    assert!(made.starts_with("read     as driver mode 0"), "{made}");
    assert!(made.contains("at 0cs"), "{made}");
    assert!(made.contains("frame 0"), "{made}");
}

#[test]
fn the_reading_a_call_asks_for_is_the_one_it_makes() {
    let plain = reading(0);
    assert_eq!(plain.driver_mode, 0);
    assert!(plain.has_container);

    let bare = reading(FLAG_NO_CONTAINER);
    assert!(!bare.has_container, "the switch means what it says");

    // The driver mode is a byte the dispatcher is handed, and it lives in the top byte of the
    // same word as the bits. A host that puts more than a byte there gets the low eight bits of
    // it, which is what `--driver-mode` refuses on a command line and a wasm host has to check
    // for itself; saying it here is the only way it stops being a surprise.
    assert_eq!(reading(7u32 << FLAG_DRIVER_SHIFT).driver_mode, 7);
    assert_eq!(reading(0x1FFu32 << FLAG_DRIVER_SHIFT).driver_mode, 0xFF);
}

#[test]
fn json_is_a_switch_and_not_a_verb() {
    assert!(json_wanted(FLAG_JSON));
    assert!(!json_wanted(FLAG_POINTS | FLAG_ALPHA));
}

// ---- the answers ---------------------------------------------------------------

#[test]
fn a_verb_that_does_not_exist_is_answered_and_not_guessed() {
    for verb in [6, 9, 40, u32::MAX] {
        let made = run(verb, MOMENT_FIRST, 0, &show());
        assert!(made.contains("\"error\""), "{verb} answered {made}");
        assert!(made.contains("not a verb"), "{verb} answered {made}");
        assert!(
            made.contains("info, pages, dump, check, frame, edit"),
            "the answer lists what this module does have: {made}"
        );
    }
}

#[test]
fn bytes_that_are_not_eva_come_back_as_a_document_naming_the_verb_asked() {
    let made = run(VERB_INFO, MOMENT_FIRST, 0, b"hello, not an EVA file at all");
    assert!(made.contains("\"verb\""), "{made}");
    assert!(made.contains("\"error\""), "{made}");
    // The verb is in the document even for the failure, because a host with two requests in
    // flight needs to know which one failed.
    assert!(made.contains("info"), "{made}");
}

#[test]
fn info_names_the_reading_that_made_its_numbers_in_both_forms() {
    let text = run(VERB_INFO, MOMENT_FIRST, 0, &show());
    assert!(
        text.starts_with("read     as driver mode 0, with a container"),
        "{text}"
    );
    let document = run(VERB_INFO, MOMENT_FIRST, FLAG_JSON, &show());
    assert!(document.contains("\"driverMode\":0"), "{document}");
    assert!(document.contains("\"hasContainer\":true"), "{document}");
    assert!(document.contains("\"page\""), "{document}");

    let other = run(
        VERB_INFO,
        MOMENT_FIRST,
        FLAG_NO_CONTAINER | FLAG_JSON,
        &show(),
    );
    assert!(other.contains("\"hasContainer\":false"), "{other}");
    assert!(other.contains("\"driverMode\":0"), "{other}");
}

#[test]
fn every_verb_answers_and_the_shapes_are_the_three_they_are_documented_as() {
    let data = show();
    let text = run(VERB_INFO, MOMENT_FIRST, 0, &data);
    assert!(text.contains("framing  end"), "{text}");

    let tables = run(VERB_PAGES, MOMENT_FIRST, 0, &data);
    assert!(tables.starts_with("read     "), "{tables}");
    assert!(tables.contains("page  hold"), "{tables}");

    let lines = run(VERB_DUMP, MOMENT_FIRST, 0, &data);
    assert_eq!(lines.lines().count(), 4, "{lines}");
    assert!(lines.starts_with("0x0000000c  V"), "{lines}");

    let deep = run(VERB_DUMP, MOMENT_FIRST, FLAG_BODY, &data);
    assert_eq!(deep.lines().count(), 8, "{deep}");

    let document = run(VERB_DUMP, MOMENT_FIRST, FLAG_JSON, &data);
    assert!(document.contains("\"verb\":\"dump\""), "{document}");
    assert!(document.contains("\"bodyIncluded\":true"), "{document}");
    assert_eq!(document.matches("\"offset\":").count(), 4, "{document}");

    let drawing = run(VERB_FRAME, MOMENT_FIRST, FLAG_SVG, &data);
    assert!(drawing.starts_with("<?xml"), "{drawing}");
    assert!(drawing.trim_end().ends_with("</svg>"), "{drawing}");

    // Asked two ways at once, the document wins: a host that sent both asked for two things and
    // got the one that is not a picture, which is what the module's docs say and this checks.
    let both = run(VERB_FRAME, MOMENT_FIRST, FLAG_SVG | FLAG_JSON, &data);
    assert!(both.starts_with('{'), "{both}");
}

#[test]
fn a_drawing_is_drawn_with_what_its_bits_asked_for() {
    let data = show();
    let plain = run(VERB_FRAME, MOMENT_FIRST, FLAG_SVG, &data);
    assert!(!plain.contains("show-points"), "{plain}");
    assert!(!plain.contains("fill-opacity"), "{plain}");

    let marked = run(VERB_FRAME, MOMENT_FIRST, FLAG_SVG | FLAG_POINTS, &data);
    assert!(marked.contains("show-points"), "{marked}");
    assert!(marked.contains("data-eva-mark="), "{marked}");

    let boxed = run(VERB_FRAME, MOMENT_FIRST, FLAG_SVG | FLAG_BOUNDS, &data);
    assert!(boxed.contains("show-bounds"), "{boxed}");

    let painted = run(VERB_FRAME, MOMENT_FIRST, FLAG_SVG | FLAG_ALPHA, &data);
    assert!(painted.contains("use-alpha"), "{painted}");
    assert!(painted.contains("fill-opacity"), "{painted}");

    let own = run(VERB_FRAME, MOMENT_FIRST, FLAG_SVG | FLAG_NAMED_ONLY, &data);
    assert!(own.contains("named-only"), "{own}");
}

#[test]
fn check_holds_for_a_file_this_reader_can_write_back() {
    let document = run(VERB_CHECK, MOMENT_FIRST, 0, &show());
    assert!(document.contains("\"verb\":\"check\""), "{document}");
    assert_eq!(
        number(&document, "records").as_deref(),
        Some("4"),
        "{document}"
    );
    assert_eq!(
        number(&document, "resyncs").as_deref(),
        Some("0"),
        "{document}"
    );
    assert_eq!(
        number(&document, "trailing").as_deref(),
        Some("0"),
        "{document}"
    );
    assert!(
        document.contains("\"walk\":{\"status\":\"end\""),
        "the framing claims are nested under `walk`, the same as `evan check --json`: {document}"
    );
    assert!(
        document.contains("\"problems\":[]"),
        "a clean file has nothing in `problems`, which is what `ok` counts: {document}"
    );
    assert!(
        document.contains("\"rewrite\":\"byte-exact\""),
        "{document}"
    );
    assert!(document.contains("\"ok\":true"), "{document}");
}

#[test]
fn check_counts_what_a_trailer_leaves_behind() {
    let mut data = show();
    data.extend_from_slice(b"trailer");
    let document = run(VERB_CHECK, MOMENT_FIRST, 0, &data);
    assert_eq!(
        number(&document, "trailing").as_deref(),
        Some("7"),
        "{document}"
    );
    // The rewrite is still byte-exact, because the records this build read do go back out as the
    // same bytes - the seven are on the far side of the terminator and nothing claimed them. The
    // verdict is what changes: a host that called `check` before trusting a file should not trust
    // one with bytes nobody accounted for.
    assert!(
        document.contains("\"rewrite\":\"byte-exact\""),
        "{document}"
    );
    assert!(document.contains("\"ok\":false"), "{document}");
}

#[test]
fn a_file_with_no_terminator_is_answered_before_any_verb_runs() {
    // Cut off where the terminator was and the walk has no end, which is not a finding to report
    // but a file this reader cannot walk at all. The answer is still a document that names the
    // verb, because a host with two requests in flight needs to know which one failed.
    let mut data = show();
    data.truncate(data.len() - 2);
    let document = run(VERB_CHECK, MOMENT_FIRST, 0, &data);
    assert!(document.contains("\"error\""), "{document}");
    assert!(document.contains("\"verb\":\"check\""), "{document}");
}

#[test]
fn a_file_that_never_declared_a_level_says_so_in_the_document() {
    // The reading a host cannot see in the bytes is the one this module assumed, so `level` and
    // `levelDeclared` are the only place it is written down at all.
    let name = b"EVA-Sharp ";
    let mut data = vec![b'#', name.len() as u8];
    data.extend_from_slice(name);
    data.extend(record(b'I', 4, &[0x01, 0x40, 0x00, 0xf0]));
    data.extend(record(b'P', 0, &[50]));
    data.extend_from_slice(&[0xff, 0xff]);

    let document = run(VERB_CHECK, MOMENT_FIRST, 0, &data);
    // `level` is what the file said, which is nothing, and `readAt` is what this build used. The
    // two are separate fields precisely so that a host cannot mistake an assumption for a fact -
    // and the assumption is a `problem`, because a report made at a guessed level is a report the
    // caller should know is thinner than it looks.
    assert!(document.contains("\"level\":null"), "{document}");
    assert_eq!(
        number(&document, "readAt").as_deref(),
        Some("256"),
        "{document}"
    );
    assert!(document.contains("\"levelDeclared\":false"), "{document}");
    assert!(
        document.contains("no 'V' record, so the level is assumed"),
        "{document}"
    );
    assert!(document.contains("\"ok\":false"), "{document}");

    // The same number the command line assumes. The two crates do not link each other at runtime
    // - a host that loads this module has no command line to consult - which is exactly why the
    // one way to catch a drift is a test that names both.
    assert_eq!(
        evan_wasm::DEFAULT_LEVEL,
        evan_cli::DEFAULT_LEVEL,
        "a file with no 'V' record would be read at two different levels by the two front doors"
    );
}

#[test]
fn a_moment_past_the_end_is_a_document_and_not_an_empty_frame() {
    let made = run(VERB_FRAME, 5000, FLAG_JSON, &show());
    assert!(made.contains("\"error\""), "{made}");
    assert!(made.contains("past the end"), "{made}");
    assert!(
        made.contains("50cs"),
        "and how long it actually runs: {made}"
    );

    let nothing = run(VERB_FRAME, MOMENT_FIRST, FLAG_JSON, &no_frames());
    assert!(nothing.contains("\"error\""), "{nothing}");
    assert!(nothing.contains("0 frame"), "{nothing}");
}

// ---- the sixth verb ------------------------------------------------------------

#[test]
fn a_patch_and_a_file_come_out_of_one_buffer_in_the_order_the_docs_promise() {
    let data = show();
    let made = run(VERB_EDIT, MOMENT_FIRST, 0, &both("remove 0x19", &data));
    assert!(
        made.contains("patch    1 change, one record removed"),
        "{made}"
    );
    assert!(made.contains("records  4 -> 3"), "{made}");
    // The bytes exist but were not asked for, and a report that did not say so would leave a host
    // looking for a file it never requested.
    assert!(made.contains("written  nothing"), "{made}");
    assert!(!made.contains("\"error\""), "{made}");
}

#[test]
fn a_host_that_asks_for_the_file_gets_the_file_and_not_a_word_about_it() {
    let data = show();
    let input = both("remove 0x19", &data);
    let Answer::Bytes(made) = answer(VERB_EDIT, MOMENT_FIRST, FLAG_BYTES, &input) else {
        panic!("a host that asked for bytes was not given any");
    };
    // The `'L'` record is two bytes of tag and attribute and ten of points.
    assert_eq!(
        made.len(),
        data.len() - 12,
        "the record is gone and so are its bytes"
    );
    assert_eq!(
        &made[..0x19],
        &data[..0x19],
        "nothing before the patch moved"
    );
    assert!(made.ends_with(&[0xff, 0xff]), "the terminator came across");
    // And what it handed back is a file the same module can check, which is the claim a page needs
    // before it offers a download: the patch did not just make bytes, it made a file.
    let document = run(VERB_CHECK, MOMENT_FIRST, FLAG_JSON, &made);
    assert!(document.contains("\"ok\":true"), "{document}");
    assert_eq!(
        number(&document, "records").as_deref(),
        Some("3"),
        "{document}"
    );
}

#[test]
fn a_patch_that_is_not_a_patch_is_answered_with_the_line_that_was_refused() {
    let made = run(VERB_EDIT, MOMENT_FIRST, 0, &both("nope", &show()));
    assert!(made.contains("\"error\""), "{made}");
    assert!(made.contains("line 1"), "the line is named: {made}");
    // The sentence is the kernel's, which is the whole reason there is one grammar: the same words
    // typed at a terminal are refused with the same words.
    assert!(made.contains("remove, replace or insert-after"), "{made}");
}

#[test]
fn a_buffer_with_too_little_in_it_says_which_half_is_missing() {
    // Two mistakes a host can make with one buffer, and they are answered apart because the fixes
    // are apart. Nothing to split at all - and a bare patch has no `0x00` in it - says the patch was
    // the whole call.
    let made = run(VERB_EDIT, MOMENT_FIRST, 0, b"remove 0x19");
    assert!(made.contains("\"error\""), "{made}");
    assert!(made.contains("no patch"), "{made}");

    // And a file sent with no patch in front of it is the more dangerous one, because a real file
    // does contain `0x00` bytes - the points in `show()` have five of them - so the split finds
    // something and the tail of a file is what gets read as one. It is refused, and the sentence
    // names the file rather than the patch, which is the half that is actually wrong here. A boundary
    // that guessed "the first part is a patch" would have answered with a report about nothing.
    let forgetful = run(VERB_EDIT, MOMENT_FIRST, 0, &show());
    assert!(forgetful.contains("\"error\""), "{forgetful}");
    assert!(
        forgetful.contains("the file beside the patch"),
        "the answer says which half it could not read: {forgetful}"
    );
}

#[test]
fn a_self_test_never_hands_back_a_file_holding_its_own_bytes() {
    // `FLAG_BYTES` beside `FLAG_SELF_TEST` would be a way to overwrite a file with itself while
    // believing you had changed it, so the bit is refused and the verdict is what comes back.
    let data = show();
    let made = answer(
        VERB_EDIT,
        MOMENT_FIRST,
        FLAG_BYTES | FLAG_SELF_TEST,
        &both("", &data),
    );
    let Answer::Text(report) = made else {
        panic!("a self-test handed back a file");
    };
    assert!(report.contains("verdict  held"), "{report}");
    assert!(report.contains("4 changes"), "{report}");
    assert!(report.contains("the self-test writes nothing"), "{report}");
}

#[test]
fn the_same_patch_at_a_terminal_and_in_a_module_is_the_same_file() {
    // The reason `evan_view::edit` exists at all. A page that downloaded one file and a terminal that
    // wrote another for the same words is the bug this whole layer is a correction of, and the only
    // way to know it has not come back is to make both and compare the bytes.
    let data = show();
    let path = scratch("doors", "show.eva", &data);
    let out = path.with_file_name("patched-by-command.eva");
    let made = evan_cli::run(&[
        "edit",
        path.to_str().expect("a path a test can spell"),
        "--remove",
        "0x19",
        "-o",
        out.to_str().expect("a path a test can spell"),
    ]);
    assert_eq!(made.code, evan_cli::Code::Ok, "{}", made.err);
    let by_command = std::fs::read(&out).expect("the file the command named");
    let Answer::Bytes(by_module) = answer(
        VERB_EDIT,
        MOMENT_FIRST,
        FLAG_BYTES,
        &both("remove 0x19", &data),
    ) else {
        panic!("the module did not hand back a file");
    };
    assert_eq!(
        by_command, by_module,
        "two doors, one patch, two different files"
    );
    // The report the command printed describes those very bytes.
    assert!(made.out.contains("(-12)"), "{}", made.out);
}

#[test]
fn both_doors_print_the_same_way_back_for_the_same_run() {
    // The undo is a line of the report, so it crosses the boundary like every other fact in it. A page
    // that worked its own undo out in JavaScript would be a second undo rule, and the two would drift
    // in the one place nobody thinks to check until somebody reaches for it in a panic.
    let data = show();
    let path = scratch("undo", "show.eva", &data);
    let command = evan_cli::run(&[
        "edit",
        path.to_str().expect("a path a test can spell"),
        "--remove",
        "0x19",
        "--json",
    ]);
    assert_eq!(command.code, evan_cli::Code::Ok, "{}", command.err);
    let Answer::Text(document) = answer(
        VERB_EDIT,
        MOMENT_FIRST,
        FLAG_JSON,
        &both("remove 0x19", &data),
    ) else {
        panic!("a document was asked for and something else came back");
    };
    assert_eq!(
        undo_field(&command.out),
        undo_field(&document),
        "two doors, one way back"
    );
    assert!(
        undo_field(&command.out).starts_with("{\"patch\":\"insert-after 0x00000016 'L' 2"),
        "{}",
        command.out
    );
}

/// The `"undo"` value of an edit document, cut out by the field that comes after it rather than
/// parsed: a second reader of these documents would be a second thing to keep honest.
fn undo_field(document: &str) -> &str {
    let taken = document
        .split_once("\"undo\":")
        .and_then(|(_, rest)| rest.split_once(",\"written\":"));
    match taken {
        Some((value, _)) => value,
        None => {
            panic!("the way back belongs in the document, and `written` comes after it: {document}")
        }
    }
}

// ---- the real files ------------------------------------------------------------

/// Every sample in the repository, through every verb.///
/// This is the same loop `crates/evan-cli/tests/cli.rs` runs, and it should agree with it: a
/// file the command line can draw and a wasm host cannot, or the reverse, means one of the two
/// is not going through the same code the other is.
#[test]
fn every_sample_here_answers_every_verb() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research/samples");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("{} is not here, nothing checked", dir.display());
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            path.file_name()
                .and_then(|name| name.to_str())
                .filter(|name| {
                    std::path::Path::new(name)
                        .extension()
                        .is_some_and(|ext| ext == "eva")
                })
                .map(str::to_string)
        })
        .collect();
    names.sort();
    assert!(!names.is_empty(), "{} holds no .eva files", dir.display());
    for name in names {
        let data = sample(&name).expect("a file the directory listing just gave");
        for verb in [VERB_INFO, VERB_PAGES, VERB_DUMP, VERB_CHECK, VERB_FRAME] {
            for flags in [0, FLAG_JSON, FLAG_SVG] {
                let made = run(verb, MOMENT_FIRST, flags, &data);
                assert!(
                    !made.is_empty(),
                    "{name} verb {verb} flags {flags} answered nothing"
                );
                assert!(
                    !made.contains("\"error\""),
                    "{name} verb {verb} flags {flags}: {}",
                    made.trim()
                );
            }
        }
        // The framing claims hold for every file here, which is the claim the whole corpus is
        // kept for. `check` is where the wasm host can ask it.
        let document = run(VERB_CHECK, MOMENT_FIRST, 0, &data);
        assert!(document.contains("\"ok\":true"), "{name}: {document}");
        assert!(
            document.contains("\"rewrite\":\"byte-exact\""),
            "{name}: {document}"
        );
        // And the claim an editor would rest on before it let a person save: that every record this
        // build read writes back as the bytes it came from. The same sweep
        // `crates/evan/tests/edit.rs` makes over all fourteen files, from the door a page uses.
        let edited = run(
            VERB_EDIT,
            MOMENT_FIRST,
            FLAG_JSON | FLAG_SELF_TEST,
            &both("", &data),
        );
        assert!(edited.contains("\"ok\":true"), "{name}: {edited}");
        assert!(
            edited.contains("\"selfTest\":\"byte-exact\""),
            "{name}: {edited}"
        );
    }
}

#[test]
fn a_sample_draws_at_a_moment_in_the_middle_of_it() {
    let Some(data) = sample("difc-zoom.eva") else {
        eprintln!("no sample to draw, nothing checked");
        return;
    };
    let first = run(VERB_FRAME, MOMENT_FIRST, FLAG_JSON, &data);
    let middle = run(VERB_FRAME, 100, FLAG_JSON, &data);
    assert!(first.contains("\"frame\":0"), "{first}");
    assert!(middle.contains("\"frame\":"), "{middle}");
    assert_ne!(
        first, middle,
        "a frame 100cs later should not be the identical document"
    );
}
