// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The three renderings of one plan agree with each other and with what the core knows,
//! including what it does not know.
//!
//! These tests are why the reports are functions over core types instead of prints: a
//! drawing, a page of text and a machine-readable document have to come from one walk of
//! one plan, and the way to check that is to make all three and compare the counts. The
//! corpus test at the end is the loop the whole milestone is checked with - a claim that
//! survives the framing of fourteen real files is worth more than the same claim about one
//! fixture.
//!
//! Every coordinate asserted here is written in the unit the format stores, sixteenths of a
//! pixel, because that is the unit all three outputs use: see [`evan_view::point`] for why
//! none of them converts.

use std::path::PathBuf;

use evan_format::plan::{plan_with, FramePlan, PlayerEvent, Timeline};
use evan_format::{Builder, Level, Policy, Record, Scene, COORD_LIMIT};
use evan_view::{json, svg, text};

// ---- the fixtures --------------------------------------------------------------

/// A record that owns its body, so a fixture is one `Vec` and a scene borrows nothing.
fn owned(tag: u8, attr: u8, body: &[u8]) -> Record<'static> {
    Record {
        offset: 0,
        tag,
        attr,
        body: Box::leak(body.to_vec().into_boxed_slice()),
    }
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

/// A `'L`' record, whose attribute is its point count (`dispatcher:74-108`).
fn line(link: i16, points: &[(i16, i16)]) -> Record<'static> {
    owned(b'L', points.len() as u8, &spliced(link, points))
}

/// Builds a scene, failing loudly if the walk stops: every fixture here is a file the
/// dispatcher would have accepted.
fn build(records: Vec<Record<'static>>) -> Scene<'static> {
    let mut builder = Builder::new(Level(0x0100), Policy::default());
    for record in records {
        assert!(builder.push(&record), "the walk stopped");
    }
    builder.finish()
}

/// A line moving right, on three pages: the smallest file with a real key-frame pair, plus
/// the page size, label and colour block a report has something to say about.
///
/// The three lines are `(0,0)-(0,16)`, `(256,0)-(256,16)` and `(512,0)-(512,16)` in
/// sixteenths, so the middle of the first pair is the round number `384,0` that
/// `crates/evan/tests/plan.rs` pins, and `'X`' follows the object it styles because that is
/// the order the dispatcher's `current` object makes work.
fn show() -> Scene<'static> {
    build(vec![
        owned(b'I', 4, &[0x01, 0x40, 0x00, 0xf0]),
        owned(b'S', 4, b"open"),
        line(0, &[(0, 0), (0, 16)]),
        // `'X`' is eleven bytes with the record's own attribute as the block's first byte,
        // so fill 0 is `#123456`; below level `0x101` the eighth byte is copied from the
        // fourth, so fill 1 is `#00ffff` and not the `#00ffff00` the bytes alone would give.
        owned(
            b'X',
            0x12,
            &[
                0x34, 0x56, 0x00, 0x00, 0xff, 0xff, 0x00, 0xff, 0x00, 0x00, 0x02,
            ],
        ),
        owned(b'P', 0, &[10]),
        line(1, &[(256, 0), (256, 16)]),
        owned(b'P', 0, &[20]),
        line(1, &[(512, 0), (512, 16)]),
    ])
}

/// A plan with nothing in either list, which is what a frame whose objects were all hidden
/// comes down to.
fn empty(frame: usize) -> FramePlan<'static> {
    FramePlan {
        frame,
        elapsed_cs: 0,
        hold_cs: 0,
        start_cs: 0,
        items: Vec::new(),
        side: Vec::new(),
        events: Vec::new(),
        hidden: 1,
        cut_links: 0,
    }
}

// ---- the text report -----------------------------------------------------------

#[test]
fn the_pages_are_listed_with_the_durations_the_file_gave_them() {
    let report = text::pages(&show());
    assert!(report.starts_with("page  hold"), "{report}");
    // The first 'P' stamps its duration on the host's own node, so both durations show up
    // and the third page, which no 'P' ever closed, keeps the default the allocator left.
    assert!(report.contains("10cs"), "{report}");
    assert!(report.contains("20cs"), "{report}");
    assert!(report.contains("label \"open\""), "{report}");
    assert!(report.contains("frame"), "{report}");
}

#[test]
fn a_record_line_carries_the_offset_the_tag_and_what_the_bytes_mean() {
    let record = line(0, &[(0, 0), (160, 320)]);
    let line = text::record(&record, Level(0x0100));
    // The length is LENGTH('L', 2) = 2 points * 4 bytes + the link word.
    assert!(
        line.starts_with("0x00000000  L    attr 0x02     10B"),
        "{line}"
    );
    // The points are the file's own numbers, not a pixel reading of them.
    assert!(line.contains("polyline link 0 2 [0,0 160,320]"), "{line}");
}

#[test]
fn a_page_size_says_the_pixels_and_the_unit_every_other_coordinate_is_in() {
    let record = owned(b'I', 4, &[0x01, 0x40, 0x00, 0xf0]);
    let line = text::record(&record, Level(0x0100));
    assert!(line.contains("page size 320 x 240 px"), "{line}");
    assert!(line.contains("5120 x 3840"), "{line}");
}

#[test]
fn a_plan_line_names_the_objects_the_pair_block_holds_and_the_weight_it_came_to() {
    let scene = show();
    let plan = plan_with(&scene, 0, 5);
    let report = text::plan(&plan);
    assert!(report.starts_with("frame 0"), "{report}");
    assert!(report.contains("draw list, 2 items"), "{report}");
    assert!(report.contains("side list, 0 items"), "{report}");

    // Item 0 is the object 'X' styled, so its three colour references are the file's.
    let styled = text::item(&plan.items[0]);
    assert!(styled.contains("named=0"), "{styled}");
    assert!(styled.contains("fill #123456 #00ffff"), "{styled}");
    assert!(styled.contains("pen #ff0000"), "{styled}");
    assert!(styled.contains("pen width"), "{styled}");

    // Item 1 is a real pair: the middle of the frame is the middle of the two key frames,
    // which is the arithmetic `functions/0x100101c0.c:100-108` and `0x1000b300.c:40-41`
    // agree on, and the blended box is derived because 'L' alone keeps one stored.
    let pair = text::item(&plan.items[1]);
    assert!(pair.contains("named=1"), "{pair}");
    assert!(pair.contains("toward/128 drawn"), "{pair}");
    assert!(pair.contains("2 points"), "{pair}");
    assert!(pair.contains("blended 384,0,384,16"), "{pair}");
    assert!(!pair.contains("graph"), "{pair}");
}

// ---- the JSON ------------------------------------------------------------------

#[test]
fn a_plan_as_json_names_the_items_the_text_report_counted_in_the_same_units() {
    let scene = show();
    let plan = plan_with(&scene, 0, 5);
    let document = json::plan(&plan);
    assert!(document.starts_with("{\"eva\":1,\"frame\":0"), "{document}");
    assert!(document.ends_with('}'), "{document}");
    assert!(document.contains("\"role\":\"shape\""), "{document}");
    assert_eq!(document.matches("\"role\":").count(), 2, "{document}");
    assert_eq!(document.matches("\"points\":").count(), 2, "{document}");
    // The pair's blended points, in sixteenths, exactly as `text::item` printed them.
    assert!(
        document.contains("\"points\":[[384,0],[384,16]]"),
        "{document}"
    );
    assert!(document.contains("\"pair\":\"pair\""), "{document}");
    assert!(document.contains("\"weight\":128"), "{document}");
}

#[test]
fn text_travels_as_bytes_because_this_project_cannot_read_cp932() {
    assert_eq!(json::bytes(b"open"), "\"open\"");
    assert_eq!(json::bytes(&[0x82, 0xa0]), "\"\\u0082\\u00a0\"");
    assert_eq!(json::bytes(b"a\"b"), "\"a\\\"b\"");
    assert_eq!(json::bytes(b"a\\b"), "\"a\\\\b\"");
    assert_eq!(json::bytes(b""), "\"\"");
}

#[test]
fn a_file_as_json_says_how_many_frames_and_objects_it_landed() {
    let scene = show();
    let document = json::file(&stream_of(b"evan test"), &scene, 11, &Policy::default());
    // One frame per 'P', and the page the last line left open, which is the timeline the
    // core's own tests pin (`crates/evan/tests/plan.rs`).
    assert!(document.contains("\"pages\":3,\"frames\":2"), "{document}");
    assert!(
        document.contains("\"list\":\"vectors\",\"objects\":3"),
        "{document}"
    );
    assert!(document.contains("\"widthPx\":320"), "{document}");
    assert!(document.contains("\"width\":5120"), "{document}");
    assert!(document.contains("\"level\":{\"value\":256"), "{document}");
}

/// A stream that names the fixture, over a walk nobody ran.
///
/// A fixture scene is not parsed from bytes, so this is the minimum a report needs: the
/// framing facts. [`evan_format::Status::End`] is set here because [`text::info`] says what
/// the walk claimed, and a fixture that claimed nothing would report nothing.
fn stream_of(name: &[u8]) -> evan_format::Stream<'static> {
    let name: &'static [u8] = Box::leak(name.to_vec().into_boxed_slice());
    evan_format::Stream {
        header: evan_format::Header {
            name,
            size: name.len(),
        },
        walk: evan_format::Walk {
            records: Vec::new(),
            status: evan_format::Status::End,
            end: name.len(),
            resyncs: Vec::new(),
        },
    }
}

// ---- the drawing ---------------------------------------------------------------

#[test]
fn a_frame_draws_what_the_draw_path_would_reach_on_the_page_the_file_declared() {
    let scene = show();
    let plan = plan_with(&scene, 0, 0);
    let document = svg::Svg::default().render(&scene, &plan, scene.document.size);
    assert!(document.starts_with("<?xml"), "{document}");
    // The page in px on the outside, in the format's own unit inside, so not one coordinate
    // of the file is scaled to make the drawing.
    assert!(
        document.contains("width=\"320\" height=\"240\""),
        "{document}"
    );
    assert!(document.contains("viewBox=\"0 0 5120 3840\""), "{document}");
    assert!(document.contains("data-eva-role=\"shape\""), "{document}");
    assert!(document.contains("points=\"256,0 256,16\""), "{document}");
    // `'Z`' never ran here, so the page has no background element and says nothing about one.
    assert!(
        !document.contains("data-eva-role=\"background\""),
        "{document}"
    );
    assert!(document.ends_with("</svg>\n"), "{document}");
}

#[test]
fn the_fourth_colour_byte_is_carried_and_not_applied() {
    let scene = show();
    let plan = plan_with(&scene, 0, 0);
    let untouched = svg::Svg::default().render(&scene, &plan, scene.document.size);
    assert!(!untouched.contains("fill-opacity"), "{untouched}");
    // The pen's fourth byte is `0x02`, which the solid path masks off before the brush is
    // made (`functions/0x1001a340.c:20`), so it is a datum and not an opacity.
    assert!(
        untouched.contains("data-eva-pen-alpha=\"0x02\""),
        "{untouched}"
    );
    assert!(
        untouched.contains("data-eva-fill-alpha=\"0x00\""),
        "{untouched}"
    );
    let painted = svg::Svg {
        use_alpha: true,
        ..svg::Svg::default()
    }
    .render(&scene, &plan, scene.document.size);
    assert!(painted.contains("fill-opacity="), "{painted}");
    assert!(painted.contains("use-alpha is on"), "{painted}");
    assert!(!painted.contains("data-eva-pen-alpha="), "{painted}");
}

#[test]
fn a_frame_that_draws_nothing_is_still_a_document_with_no_page_to_draw_on() {
    let scene = show();
    let document = svg::Svg::default().render(&scene, &empty(3), None);
    assert!(document.contains("no 'I' record"), "{document}");
    assert!(document.contains("viewBox=\"0 0 16 16\""), "{document}");
    assert!(
        document.contains("1 hidden by the frame test"),
        "{document}"
    );
    assert!(!document.contains("<polygon"), "{document}");
}

#[test]
fn the_diagnostics_a_caller_turns_on_are_said_in_the_document_they_produce() {
    let scene = show();
    let plan = plan_with(&scene, 0, 5);
    let marked = svg::Svg {
        show_points: true,
        ..svg::Svg::default()
    }
    .render(&scene, &plan, scene.document.size);
    assert!(marked.contains("data-eva-mark="), "{marked}");
    assert!(marked.contains("show-points is on"), "{marked}");
    let boxed = svg::Svg {
        show_bounds: true,
        ..svg::Svg::default()
    }
    .render(&scene, &plan, scene.document.size);
    assert!(boxed.contains("<rect"), "{boxed}");
    assert!(!boxed.contains("<polygon"), "{boxed}");
    assert!(boxed.contains("show-bounds is on"), "{boxed}");
}

// ---- the corpus ----------------------------------------------------------------

fn samples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research/samples")
}

fn present() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(samples_dir()) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "eva"))
            .collect(),
        Err(_) => Vec::new(),
    };
    paths.sort();
    paths
}

/// One corpus file, built the way the CLI builds it: parse, then fold, then plan.
///
/// The bytes are leaked so the stream, the scene and the plan can all come back from one
/// function; a test leaking fourteen files is the cheaper mistake.
fn open(path: &std::path::Path) -> (&'static [u8], evan_format::Stream<'static>, Scene<'static>) {
    let data: &'static [u8] = Box::leak(std::fs::read(path).expect("readable").into_boxed_slice());
    let stream = evan_format::parse(data).expect("parsable");
    let mut builder = Builder::new(stream.level().unwrap_or(Level(0x0100)), Policy::default());
    for record in stream.records() {
        builder.push(record);
    }
    (data, stream, builder.finish())
}

/// Every file, rendered three ways, with the counts the three agree on.
///
/// The counts are the point: a report that quietly dropped an unresolved need would still
/// produce a plausible document, and this is the only place the three are put next to each
/// other.
#[test]
fn every_corpus_file_survives_all_three_renderings_and_reports_the_same_needs() {
    let files = present();
    if files.is_empty() {
        eprintln!("no corpus files here, nothing checked");
        return;
    }
    for path in &files {
        let (data, stream, scene) = open(path);
        let timeline = Timeline::new(&scene);
        assert!(
            !timeline.frames.is_empty(),
            "{} has no frame",
            path.display()
        );

        let info = text::info(&stream, &scene, data.len());
        assert!(info.contains("framing  "), "{}: {info}", path.display());
        assert!(info.contains("needs    "), "{}: {info}", path.display());

        let document = json::file(&stream, &scene, data.len(), &Policy::default());
        assert!(
            document.starts_with('{') && document.ends_with('}'),
            "{document}"
        );
        assert!(!document.contains(",]"), "a trailing comma in {document}");
        assert!(!document.contains(",}"), "a trailing comma in {document}");

        // One frame from the middle, where a blend is actually underway.
        let plan = plan_with(&scene, timeline.frames.len() / 2, 0);
        let needing = plan
            .walked()
            .filter(|item| item.needs().is_some())
            .map(|item| item.drawn.index)
            .collect::<Vec<usize>>();
        // A command event says its own meaning is unresolved, which is a `needs` too and is
        // counted where a reader will look for it - in the plan's list.
        let commands = plan
            .events
            .iter()
            .filter(|event| matches!(event, PlayerEvent::Command { .. }))
            .count();

        assert_eq!(
            text::plan(&plan).matches("needs ").count(),
            needing.len(),
            "{}: the text report and the plan disagree about {needing:?}",
            path.display()
        );
        let machine = json::plan(&plan);
        assert_eq!(
            machine.matches("\"needs\":").count(),
            needing.len() + 1 + commands,
            "{}: the JSON and the plan disagree about {needing:?}",
            path.display()
        );
        let picture = svg::Svg::default().render(&scene, &plan, scene.document.size);
        // A document paints only the kinds the draw path has a case for, so it can carry no
        // more needs than the items it painted.
        let painted_needing = plan
            .walked()
            .filter(|item| item.role.is_drawn() && item.needs().is_some())
            .count();
        assert_eq!(
            picture.matches("data-eva-needs=").count(),
            painted_needing,
            "{}: the drawing and the plan disagree",
            path.display()
        );
        assert!(picture.ends_with("</svg>\n"), "{}", path.display());
    }
}

/// The one thing a drawing can get wrong silently: a coordinate that could not have come
/// from the arithmetic the plug-in does.
///
/// Only a *blended* coordinate is bounded. The clamp to [`COORD_LIMIT`] is on the blended
/// value (`functions/0x1000b300.c:43-45`), and the identity branch returns the stored value
/// before it (`:36-38`), so a file may hold a point outside the limit and the plug-in draws
/// it: `9vae-05munch.eva` frame 0 has one at `-32272,3854`.
#[test]
fn no_point_a_blend_produced_is_outside_the_limit_the_plug_in_clamped_to() {
    for path in present() {
        let (_, _, scene) = open(&path);
        for frame in &Timeline::new(&scene).frames {
            let plan = plan_with(&scene, frame.index, 0);
            for item in plan.walked() {
                if item.pair != evan_format::plan::PairFlag::Pair {
                    continue;
                }
                for point in item.points() {
                    assert!(
                        i32::from(point.x).abs() <= i32::from(COORD_LIMIT)
                            && i32::from(point.y).abs() <= i32::from(COORD_LIMIT),
                        "{} frame {} blended a point at {},{} past the clamp",
                        path.display(),
                        frame.index,
                        point.x,
                        point.y
                    );
                }
            }
        }
    }
}
