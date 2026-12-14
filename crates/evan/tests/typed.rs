// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The record layer: field values, byte-exact re-encoding, and coverage.
//!
//! The three corpus tests are the load-bearing ones. Re-encoding every record of
//! every sample and comparing bytes catches a field read at the wrong offset, a
//! field that read past its own record, and a field that was dropped - none of
//! which a hand-written field assertion catches, because a hand-written assertion
//! only looks at the offsets it happens to mention.
//!
//! The corpus is other people's artwork and is not in git, so these tests skip
//! files that are absent and assert that the four committed `difc-*.eva` files were
//! found. `research/samples/README.md` says how to rebuild the rest; on a machine
//! with all 14 files, `every_record_re_encodes_to_the_bytes_it_came_from` prints the
//! total it checked.
//!
//! Hand-built records below say so where their `attr` contradicts
//! [`payload_length`]: the walk guarantees they cannot come from a file, and what
//! they exercise is the decoder's behaviour on a record someone else assembled.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use evan_format::body::{is_no_op, remap_legacy_code, Command, Hinting, Points, Rect};
use evan_format::write::{encode_stream, Writer};
use evan_format::{
    fixed_payload_length, parse, payload_length, Body, Level, Record, EMBEDDED_MAGIC, TAG_BINARY,
};

/// The four files that are in git, so "no sample on disk" cannot pass silently.
const COMMITTED_SAMPLES: usize = 4;

fn samples_dir() -> PathBuf {
    // `..` in a path is fine for the filesystem, and `Path::normalize` is unstable.
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research/samples")
}

/// Every `.eva` in the corpus directory, sorted so a failure reads the same twice.
fn present() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = match fs::read_dir(samples_dir()) {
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

fn name_of(path: &Path) -> String {
    path.file_name()
        .expect("name")
        .to_string_lossy()
        .into_owned()
}

/// A record that was not read from a file.
fn record(tag: u8, attr: u8, body: &[u8]) -> Record<'_> {
    Record {
        offset: 0,
        tag,
        attr,
        body,
    }
}

fn decoded(tag: u8, attr: u8, body: &[u8]) -> Body<'_> {
    Body::decode(&record(tag, attr, body))
}

/// The b16s of a point array, in file order.
fn points_bytes(points: &[(i16, i16)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (x, y) in points {
        out.extend_from_slice(&x.to_be_bytes());
        out.extend_from_slice(&y.to_be_bytes());
    }
    out
}

/// A `'L`'s payload: the b16 link, then its points.
fn vector_payload(points: &[(i16, i16)]) -> Vec<u8> {
    let mut out = Vec::from([0u8, 0]);
    out.extend_from_slice(&points_bytes(points));
    out
}

/// The 33 bytes `'A`'s fields occupy, in file order, with a distinct value per field.
fn cast_payload() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001u16.to_be_bytes()); // link
    out.push(3); // key-frame count
    out.extend_from_slice(&0x0100u16.to_be_bytes()); // linked page
    out.push(1); // motion graph
    out.push(2); // deepest layer
    out.extend_from_slice(&points_bytes(&[(7, 9), (11, 13), (15, 17)]));
    out.extend_from_slice(&19i16.to_be_bytes());
    for value in [65_536i32, -131_072, 360_000] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    out
}

// -- the corpus ------------------------------------------------------------

#[test]
fn every_record_re_encodes_to_the_bytes_it_came_from() {
    let mut records = 0_usize;
    let mut tags: BTreeMap<u8, usize> = BTreeMap::new();
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let what = name_of(&path);
        let stream = parse(&data).unwrap_or_else(|error| panic!("{what}: {error}"));
        for found in stream.records() {
            let body = Body::decode(found);
            let payload = body.encode();
            if payload != found.body {
                // Report the first difference, because "319 bytes differ" says
                // nothing about which field moved.
                let at = payload
                    .iter()
                    .zip(found.body)
                    .position(|(got, want)| *got != *want)
                    .unwrap_or_else(|| payload.len().min(found.body.len()));
                panic!(
                    "{what}: '{}' attr {} at 0x{:x} re-encoded differently\n\
                     first difference at payload offset {at}: gave {:?}, the file has {:?}\n\
                     decoded as {body:?}",
                    found.tag as char,
                    found.attr,
                    found.offset,
                    payload.get(at..at + 4).unwrap_or(&[]),
                    found.body.get(at..at + 4).unwrap_or(&[]),
                );
            }
            *tags.entry(found.tag).or_insert(0) += 1;
            records += 1;
        }
    }
    println!(
        "{records} record(s) over {} tag(s) re-encoded byte-exactly",
        tags.len()
    );
    assert!(
        records >= COMMITTED_SAMPLES,
        "fewer records than the four committed samples contain"
    );
    assert!(
        tags.len() > 10,
        "the committed samples alone cover more than ten tags, saw {}",
        tags.len()
    );
}

#[test]
fn no_record_in_the_corpus_is_left_unread() {
    // `Raw` is not a bug in itself - a known tag whose payload is shorter than its
    // own `attr` has to come back that way - but on these files it would mean a
    // field the plug-in really reads went unexplained.
    let mut ignored: BTreeMap<char, usize> = BTreeMap::new();
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let stream = parse(&data).expect("parseable");
        for found in stream.records() {
            let body = Body::decode(found);
            if is_no_op(found.tag) {
                *ignored.entry(found.tag as char).or_insert(0) += 1;
            }
            if body.is_known() {
                continue;
            }
            assert!(
                is_no_op(found.tag),
                "'{}' attr {} at 0x{:x}: a tag the dispatcher has a case for came back \
                 unread, so a field the plug-in reads went unexplained",
                found.tag as char,
                found.attr,
                found.offset
            );
        }
    }
    println!(
        "{} record(s) are dispatcher no-ops: {ignored:?}",
        ignored.values().sum::<usize>()
    );
}

#[test]
fn rebuilding_a_file_through_the_writer_reproduces_it_byte_for_byte() {
    // The plug-in never seeks, so the file *is* the record sequence
    // (`docs/format/framing.md`). Reproducing all fourteen is a far stronger check
    // than reproducing a dozen hand-built records, and it is the guarantee an editor
    // needs: rewriting one object must not disturb any other.
    let mut checked = 0;
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let what = name_of(&path);
        let stream = parse(&data).unwrap_or_else(|error| panic!("{what}: {error}"));
        assert_eq!(
            encode_stream(&stream),
            data,
            "{what}: rebuilding the stream changed its bytes"
        );

        // The same through the builder, which is the surface a tool uses.
        let mut writer = Writer::from_header(&stream.header);
        for found in stream.records() {
            writer.push_record(found);
        }
        assert_eq!(
            writer.finish(),
            data,
            "{what}: Writer and encode_stream differ"
        );
        checked += 1;
    }
    println!("{checked} sample(s) rebuilt byte-for-byte");
    assert!(
        checked >= COMMITTED_SAMPLES,
        "not enough samples to prove anything"
    );
}

#[test]
fn a_typed_record_never_outgrows_the_length_its_tag_declares() {
    // The writer will not refuse a record whose payload contradicts its tag, so this
    // checks that decode/encode never *create* that situation.
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let what = name_of(&path);
        let stream = parse(&data).expect("parseable");
        for found in stream.records() {
            let encoded = Body::decode(found).encode();
            let want = if found.tag == TAG_BINARY {
                // A `'b`'s LENGTH comes from its own inline size, not from `attr`.
                8 + usize::try_from(found.u32(4).expect("an inline size")).expect("in range")
            } else {
                payload_length(found.tag, found.attr)
            };
            assert_eq!(
                encoded.len(),
                want,
                "{what}: '{}' attr {} re-encoded to {} byte(s), not the {} its tag declares",
                found.tag as char,
                found.attr,
                encoded.len(),
                want
            );
        }
    }
}

// -- fields ----------------------------------------------------------------

#[test]
fn a_vector_keeps_its_points_signed_and_in_order() {
    // `disp:631-666`. The plug-in reads coordinates as `(short)` and scales them by
    // 0x10, so the values it works with are sixteenths of a pixel and can be negative.
    let payload = vector_payload(&[(-100, 200), (0, 0x7fff)]);
    let body = decoded(b'L', 2, &payload);
    let Body::Vector { link, points, rest } = body else {
        panic!("a vector payload decoded as {body:?}");
    };
    assert_eq!(link, 0);
    assert_eq!(rest, &[] as &[u8], "a vector left unread bytes behind");
    assert_eq!(points.len(), 2);
    assert_eq!(points.get(0).expect("p0").x, -100);
    assert_eq!(points.get(0).expect("p1").y, 200);
    assert_eq!(points.get(1).expect("p2").y, 0x7fff);
    assert_eq!(points.iter().count(), 2);
    assert_eq!(points.get(2), None, "past the end reads nothing");
}

#[test]
fn a_record_whose_attribute_lies_about_its_length_loses_nothing() {
    // The walk guarantees `body.len() == payload_length(tag, attr)`, so this is the
    // hand-built case: a vector that claims forty points and carries two bytes. The
    // fields that were readable are reported, the rest are absent rather than
    // invented, and the bytes come back unchanged either way.
    let body = decoded(b'L', 40, b"\x00\x00");
    let Body::Vector { link, points, rest } = body else {
        panic!("not a vector: {body:?}");
    };
    assert_eq!(link, 0);
    assert!(
        points.is_empty(),
        "forty points were claimed, none were there"
    );
    assert_eq!(rest, &[] as &[u8]);
    assert_eq!(body.encode(), b"\x00\x00".to_vec());
}

#[test]
fn a_short_record_of_a_known_tag_is_not_silently_typed() {
    // The other direction: a record that cannot supply the prefix its tag makes
    // mandatory has no fields at all. The plug-in would read into the following
    // record here, which a reader that wants the file back unchanged must not do.
    assert_eq!(
        decoded(b'A', 33, b"\x00\x01\x03"),
        Body::Raw(b"\x00\x01\x03")
    );
    assert_eq!(decoded(b'X', 0xff, b"\x00\x00"), Body::Raw(b"\x00\x00"));
    assert_eq!(decoded(b'!', 4, b"\x00"), Body::Raw(b"\x00"));
    assert_eq!(
        decoded(b'D', 11, b"\x00\x00\x00\x01\x00\x02"),
        Body::Raw(b"\x00\x00\x00\x01\x00\x02")
    );
    assert_eq!(decoded(b'P', 1, b""), Body::Raw(b""));
}

#[test]
fn the_copy_records_source_follows_the_level() {
    // `disp:773-790`. The direction is settled by the corpus rather than by `difc`:
    // 1101 of its 1148 `'R`' records carry `attr = 0`, and a *source* of 0 resolves
    // to no object at all (`0x100040d0.c:24-45` returns -1), so under the other
    // reading most of the corpus would build nothing.
    let body = decoded(b'R', 3, b"\x02\x12\x34\x00\x64");
    let Body::Translated(copy) = body else {
        panic!("not a translated copy: {body:?}");
    };
    assert_eq!(copy.x, 0x1234);
    assert_eq!(copy.y, 100);
    assert_eq!(copy.rest, &[] as &[u8], "'R`'s LENGTH is fixed at 5");
    assert_eq!(copy.source(Level(2)), 2, "from level 2, p[0] is the source");
    assert_eq!(copy.position(Level(2)), 3, "and the attribute the position");
    assert_eq!(copy.source(Level(1)), 3, "below level 2 the two swap");
    assert_eq!(copy.position(Level(1)), 2);
    assert_eq!(copy.source(Level(0x104)), 2, "the corpus' level");
    assert_eq!(body.encode(), b"\x02\x12\x34\x00\x64".to_vec());
}

#[test]
fn colours_are_twelve_bytes_counting_the_attribute() {
    // `disp:869-871` hands the attribute and the payload to `0x100044d0` separately,
    // and that builder copies twelve bytes starting with the attribute
    // (`0x100044d0.c:24-35`). `'X`'s LENGTH is 11, so the record is twelve bytes
    // counting its attribute, and `Body::encode` must not write that byte out again.
    let payload = b"\x22\x33\x44\x55\x66\x77\x88\x99\xaa\xbb\xcc";
    let Body::Colours { fill0, fill1, pen } = decoded(b'X', 0x11, payload) else {
        panic!("not colours: {:?}", decoded(b'X', 0x11, payload));
    };
    assert_eq!(
        (fill0.r, fill0.g, fill0.b, fill0.a),
        (0x11, 0x22, 0x33, 0x44)
    );
    assert_eq!(
        (fill1.r, fill1.g, fill1.b, fill1.a),
        (0x55, 0x66, 0x77, 0x88)
    );
    assert_eq!((pen.r, pen.g, pen.b, pen.a), (0x99, 0xaa, 0xbb, 0xcc));
    assert_eq!(fixed_payload_length(b'X'), Some(11));
    assert_eq!(
        decoded(b'X', 0x11, payload).encode(),
        payload.to_vec(),
        "the attribute byte must not be repeated in the payload"
    );
    // Below 0x101 the plug-in copies the first colour's alpha over the second's, and
    // clears the pen's style byte on a text object (`0x100044d0.c:44-49`); that is a
    // builder effect, so the record is decoded exactly as the file stored it.
    let Body::Colours { fill1, .. } = decoded(b'X', 0x11, payload) else {
        unreachable!()
    };
    assert_eq!(fill1.a, 0x88, "as stored, not as the plug-in rewrites it");
}

#[test]
fn a_cast_decodes_all_of_its_fields() {
    let payload = cast_payload();
    assert_eq!(payload.len(), 33, "the fixture itself");
    assert_eq!(
        payload_length(b'A', 33),
        33,
        "'A`'s LENGTH is its attribute"
    );
    let Body::Cast(cast) = decoded(b'A', 33, &payload) else {
        panic!("not a cast: {:?}", decoded(b'A', 33, &payload));
    };
    assert_eq!(cast.link, 1);
    assert_eq!(cast.count, 3);
    assert_eq!(cast.base, 0x100);
    assert_eq!(cast.motion_attr, 1);
    assert_eq!(cast.max_layer, 2);
    assert_eq!((cast.u0, cast.v0), (7, 9));
    assert_eq!((cast.x1, cast.y1), (11, 13));
    assert_eq!((cast.r, cast.wd, cast.hd), (15, 17, 19));
    // The three angles stay stored integers, because the unit is a level property
    // and the order the plug-in applies them in is unresolved (docs/STATUS.md).
    assert_eq!(
        (cast.phi, cast.theta, cast.psi),
        (65_536, -131_072, 360_000)
    );
    assert_eq!(cast.tail, &[] as &[u8]);
    assert_eq!(
        cast.psi * 4,
        i32::try_from(Level(0x100).angle_units_per_turn()).expect("a turn"),
        "a quarter turn in the modern unit"
    );
    assert_eq!(
        Level(0x90).angle_units_per_turn(),
        2_949_120,
        "1/8192 of a degree"
    );
    assert_eq!(decoded(b'A', 33, &payload).encode(), payload);
}

#[test]
fn a_command_keeps_its_code_separate_from_its_rectangle() {
    // `disp:324-337`, builder `0x10008170`. `difc` counts the attribute as a field,
    // which is why it says the code is the tenth byte; the binary reads it at
    // `payload[10]` (`0x10008170.c:44` reads the rect from `payload[2]`).
    let body = decoded(b'D', 11, b"\x00\x00\x00\x01\x00\x02\x00\x03\x00\x04\x0b");
    let Body::Command(command) = body else {
        panic!("not a command: {body:?}");
    };
    assert_eq!(command.link, 0);
    assert_eq!(
        (command.rect.left, command.rect.top),
        (1, 2),
        "the rectangle starts at payload offset 2"
    );
    assert_eq!(
        (command.rect.right, command.rect.bottom),
        (3, 4),
        "and is not derived from the page size"
    );
    assert_eq!(
        command.code, 0x0b,
        "the command is p[10], not the attribute"
    );
    assert_eq!(command.args, &[] as &[u8]);
    assert_eq!(command.para(), None, "no room for a parameter here");
    assert_eq!(body.encode().len(), 11);
}

#[test]
fn old_files_rename_some_command_codes() {
    // `0x10008170.c:46-63`: below level 1 the plug-in rewrites the code before
    // storing it, so the same byte means a different command.
    let jump = Command {
        link: 0,
        rect: Rect::default(),
        code: 0x08,
        args: b"",
    };
    assert_eq!(jump.code_for(Level(0)), 0x24, "the pre-level-1 spelling");
    assert_eq!(
        jump.code_for(Level(1)),
        0x08,
        "from level 1 the byte is the code"
    );
    assert_eq!(remap_legacy_code(0x09), 6);
    assert_eq!(remap_legacy_code(0x18), 6);
    assert_eq!(remap_legacy_code(0x19), 6);
    assert_eq!(remap_legacy_code(0x17), 4);
    assert_eq!(remap_legacy_code(0x1a), 0);
    assert_eq!(
        remap_legacy_code(0x0b),
        0x0b,
        "an unmapped code passes through"
    );
}

#[test]
fn a_command_with_an_argument_keeps_it_whole() {
    // Codes 1, 2, 0x1f and 0x23 read a b16 at payload offset 11, and only from
    // level 0x90 up (`0x10008170.c:94-106`).
    let payload = b"\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x05";
    let Body::Command(command) = decoded(b'D', 13, payload) else {
        panic!("not a command");
    };
    assert_eq!(command.code, 1);
    assert_eq!(command.para(), Some(5));
    assert_eq!(command.text(), b"\x00\x05", "the same bytes, as text");
    assert_eq!(decoded(b'D', 13, payload).encode(), payload.to_vec());
}

#[test]
fn a_text_object_keeps_its_box_and_every_byte_of_its_string() {
    // `disp:832-846`. The plug-in copies the payload through `0x100083a0` and its
    // length comes from the record, not from a terminator, so a name containing
    // 0x00 survives rather than being cut at it.
    let payload = b"\x00\x00\x00\x64\x00\xc8\x01\x90\x02\x58ab\x00z";
    let Body::Text { link, rect, text } = decoded(b'T', 14, payload) else {
        panic!("not text: {:?}", decoded(b'T', 14, payload));
    };
    assert_eq!(link, 0);
    assert_eq!(
        (rect.left, rect.top, rect.right, rect.bottom),
        (100, 200, 400, 600)
    );
    assert_eq!(text, b"ab\x00z");
    assert_eq!(decoded(b'T', 14, payload).encode(), payload.to_vec());
}

#[test]
fn a_page_carrying_object_names_a_kind_and_a_name() {
    // `disp:667-740`. Bytes are kept undecoded: the code page is Shift-JIS and
    // `0x1001c160` rewrites separators before the name is used.
    let Body::File { kind, name, rest } = decoded(b'O', 10, b"\x01file.bmp\x00") else {
        panic!("not a file: {:?}", decoded(b'O', 10, b"\x01file.bmp\x00"));
    };
    assert_eq!(kind, 1);
    assert_eq!(name, b"file.bmp");
    assert_eq!(rest, b"\x00", "the terminator is part of the record");
    assert_eq!(
        Body::decode(&record(b'O', 0, b"")),
        Body::FilePlaceholder,
        "an empty `'O`' is the placeholder whose bytes arrive in the next record"
    );
    // A name with no terminator runs to the end of the record.
    let Body::File { name, rest, .. } = decoded(b'O', 3, b"\x02ab") else {
        panic!("not a file");
    };
    assert_eq!(name, b"ab");
    assert_eq!(rest, &[] as &[u8]);
}

#[test]
fn a_label_is_left_alone() {
    // `disp:791-831`. A comment may contain anything, including the terminator pair.
    assert_eq!(decoded(b'S', 6, b"a\xff\xfeb"), Body::Label(b"a\xff\xfeb"));
}

#[test]
fn a_link_count_is_read_as_stored_and_never_resolved() {
    // `disp:163-181` reads a b32 and walks that many `+0x1e` links backwards from the
    // current object. Whether the list can satisfy the count is the builder's problem.
    let Body::Link { count, rest } = decoded(b'!', 4, b"\x00\x00\x00\x05") else {
        panic!("not a link: {:?}", decoded(b'!', 4, b"\x00\x00\x00\x05"));
    };
    assert_eq!(count, 5);
    assert_eq!(rest, &[] as &[u8]);
    assert_eq!(
        decoded(b'!', 4, b"\x00\x00\x00\x00"),
        Body::Link {
            count: 0,
            rest: &[]
        },
        "a zero count leaves the link unset (`disp:168-175`)"
    );
}

#[test]
fn a_page_size_is_two_b16s_and_the_unit_is_the_plug_ins() {
    // `disp:472-503`: the plug-in stores `u16(p[0]) << 4`, which is where the 1/16 px
    // unit every other record type uses comes from.
    let Body::PageSize {
        width_px,
        height_px,
        rest,
    } = decoded(b'I', 4, b"\x00\x04\x00\x05")
    else {
        panic!("not a page size");
    };
    assert_eq!((width_px, height_px), (4, 5));
    assert_eq!(rest, &[] as &[u8]);
}

#[test]
fn a_stored_brush_pair_is_not_interpreted() {
    // `disp:294-318`: the first b16 goes to `doc+0x12e0`, the second's high byte to
    // `doc+0x12e2` shifted up by 8, and bit 0 of the second selects which of two
    // default sets lands in the page's fields at `+0x114`, `+0x118` and `+0x11c`
    // (`dispatcher:295-317`). `difc` describes a brush style and a hatch index at
    // these offsets, but the dispatcher has no branch on `attr` here that could tell
    // the two forms apart, so the pair is stored and nothing more is claimed.
    let payload = b"\x12\x34\x8a\x01";
    let Body::Brush {
        first,
        second,
        rest,
    } = decoded(b'B', 4, payload)
    else {
        panic!("not a brush: {:?}", decoded(b'B', 4, payload));
    };
    assert_eq!(first, 0x1234);
    assert_eq!(second, 0x8a01);
    assert_eq!(
        u32::from(second >> 8) * 256,
        0x8a00,
        "the plug-in's own scaling of the high byte"
    );
    assert_eq!(second & 1, 1, "bit 0 is the selector");
    assert_eq!(rest, &[] as &[u8]);
    assert_eq!(decoded(b'B', 4, payload).encode(), payload.to_vec());
}

#[test]
fn a_page_colour_is_a_selector_and_three_bytes() {
    // `disp:872-879`: only selector 1 is handled, and then only when the record's
    // target is the page. `difc` names only that one selector.
    let Body::PageColour {
        selector,
        colour,
        rest,
    } = decoded(b'Z', 4, b"\x01\x02\x03\x04")
    else {
        panic!(
            "not a page colour: {:?}",
            decoded(b'Z', 4, b"\x01\x02\x03\x04")
        );
    };
    assert_eq!(selector, 1);
    assert_eq!(colour, [2, 3, 4]);
    assert_eq!(rest, &[] as &[u8]);
}

#[test]
fn point_flags_keep_every_byte() {
    // `disp:319-342` hands the payload, the current object and its own attribute byte
    // to `0x10003f40`, which uses each byte's bits as per-point flags - `'C'` bit 0,
    // `'E'` bit 1 - and a zero length means "clear that bit on every point".
    assert_eq!(decoded(b'C', 0, b""), Body::PointFlags(b""));
    assert_eq!(decoded(b'E', 2, b"\x03\x01"), Body::PointFlags(b"\x03\x01"));
}

#[test]
fn a_hint_record_exposes_its_metrics_without_losing_the_rest() {
    // `disp:409-471`: `difc` documents 11 payload bytes and the plug-in reads 2, then
    // 10, then 13, gated on the attribute.
    let payload = b"\x00\x08\x00\x0c\x00\x1e\x00\x03\xff\xfe\x01";
    let Body::Hinting(body) = decoded(b'H', 11, payload) else {
        panic!("not hinting: {:?}", decoded(b'H', 11, payload));
    };
    assert_eq!((body.abiu, body.box_flags), (0x00, 0x08));
    let metrics = body
        .metrics()
        .expect("ten bytes are enough for the metrics");
    assert_eq!(metrics.height, 12);
    assert_eq!(metrics.width, 30);
    assert_eq!(metrics.external_leading, 3);
    assert_eq!(metrics.kern, -2, "the b16 is signed");
    assert_eq!(body.strikeout(), Some(1), "the byte at payload offset 10");
    assert_eq!(body.shape_again(), None, "this record stops there");
    assert_eq!(body.struct_plus_16(), None);
    assert_eq!(decoded(b'H', 11, payload).encode(), payload.to_vec());

    let Body::Hinting(short) = decoded(b'H', 2, b"\x00\x08") else {
        panic!("two bytes are the fixed prefix");
    };
    assert_eq!(short.metrics(), None, "a short record invents nothing");
    assert_eq!(short.tail, &[] as &[u8]);
    assert_eq!(
        Hinting {
            abiu: 1,
            box_flags: 2,
            tail: b""
        }
        .metrics(),
        None
    );
}

#[test]
fn a_string_is_stored_rather_than_interpreted() {
    // `disp:504-568`. The first byte is an index on a linked page and a plain stored
    // byte on a text object, so the variant hands out the text and keeps the rest.
    let Body::String { index, text, rest } = decoded(b'J', 4, b"\x02\xff\xfe\x00") else {
        panic!("not a string: {:?}", decoded(b'J', 4, b"\x02\xff\xfe\x00"));
    };
    assert_eq!(index, 2);
    assert_eq!(text, b"\xff\xfe", "Shift-JIS bytes, undecoded");
    assert_eq!(rest, b"\x00", "including the terminator");
}

#[test]
fn the_four_copy_records_are_two_kinds_not_four() {
    // `'F`'s and `'U`'s LENGTH is fixed at 2 and the source index is a b16 in the
    // payload; `'s`'s and `'u`'s LENGTH is 0 and the attribute *is* the index, which
    // also stays the position the copy splices in at.
    let Body::CopyFromPayload { source, rest } = decoded(b'F', 2, b"\x00\x05") else {
        panic!("not a copy: {:?}", decoded(b'F', 2, b"\x00\x05"));
    };
    assert_eq!(source, 5);
    assert_eq!(rest, &[] as &[u8]);
    assert_eq!(
        decoded(b's', 5, b""),
        Body::CopyFromAttribute(b""),
        "for the lowercase pair the attribute is the index"
    );
    assert_eq!(fixed_payload_length(b'F'), Some(2));
    assert_eq!(payload_length(b's', 5), 0);
    // A hand-built `'U`'s extra bytes are not the decoder's to explain.
    assert_eq!(
        decoded(b'U', 6, b"\x00\x05abcd"),
        Body::CopyFromPayload {
            source: 5,
            rest: b"abcd"
        }
    );
}

#[test]
fn the_lowercase_group_carries_its_value_in_the_attribute() {
    // `disp:1002-1049` and `payload_length`: LENGTH is 0 above `LOWERCASE`, so the
    // whole value is the attribute byte and there is no payload to read.
    for tag in b'a'..=b'z' {
        if tag == TAG_BINARY {
            // `'b`'s LENGTH is not 0: it is the one lowercase tag that carries a
            // payload, and a five-byte one is not a valid inline block.
            assert_eq!(decoded(tag, 5, b"12345"), Body::Raw(b"12345"));
            continue;
        }
        let body = decoded(tag, 9, b"");
        assert!(
            matches!(
                body,
                Body::NoFields(_) | Body::Ignored(_) | Body::CopyFromAttribute(_)
            ),
            "'{}' with an empty payload decoded as {body:?}",
            tag as char
        );
        assert_eq!(
            body.encode(),
            Vec::new(),
            "'{}' invented a payload",
            tag as char
        );
    }
    assert_eq!(payload_length(b'f', 9), 0);
}

#[test]
fn an_unhandled_tag_keeps_its_payload() {
    // `disp:177-181`: no case, so the LENGTH is honoured and the bytes dropped.
    // Above `LOWERCASE` that LENGTH is 0, so a payload here is a hand-built record;
    // 0x80 is a real one, and `docs/format/records.md` calls the whole range the
    // format's forward-compatibility mechanism.
    assert_eq!(decoded(b'|', 5, b"12345"), Body::Ignored(b"12345"));
    assert_eq!(decoded(b'\x80', 3, b"abc"), Body::Ignored(b"abc"));
    assert!(is_no_op(0x80), "no case means no effect");
    assert!(
        is_no_op(b'g'),
        "'g`'s 146 corpus records reach no case at all"
    );
    assert!(!is_no_op(b'5'), "the digits clear the current object");
    assert!(!is_no_op(b'L'), "a tag with a handler is not a no-op");
}

#[test]
fn a_resource_is_carried_verbatim() {
    // `disp:118-153`. The bytes are any file format - PNG, BMP, WAV, MIDI, another
    // EVA - and a player that assumed a bitmap would misread 270 of the corpus' 280
    // blobs (`docs/STATUS.md`).
    let mut payload = Vec::from(EMBEDDED_MAGIC);
    payload.extend_from_slice(&6u32.to_be_bytes());
    payload.extend_from_slice(b"\x89PNGxx");
    let Body::Resource { size, blob } = decoded(b'b', 0, &payload) else {
        panic!("not a resource: {:?}", decoded(b'b', 0, &payload));
    };
    assert_eq!(size, 6, "the size that framed the blob");
    assert_eq!(blob, b"\x89PNGxx");
    assert_eq!(decoded(b'b', 0, &payload).encode(), payload);
    // Without the eight header bytes there is nothing to carry.
    assert_eq!(
        decoded(b'b', 0, b"\xff\xff\x4e\x00"),
        Body::Raw(b"\xff\xffN\x00")
    );
}

#[test]
fn a_point_array_never_drops_or_invents_a_byte() {
    // `Points` keeps whole pairs and the variant keeps the remainder, so `encode()`
    // is still the record's own bytes. `'Q`'s LENGTH is its attribute, so a payload
    // that is not a whole number of pairs is a file that can really occur.
    let mut payload = Vec::from([0u8, 0]);
    payload.extend_from_slice(&points_bytes(&[(1, 2)]));
    payload.extend_from_slice(b"\xaa\xbb\xcc");
    let attr = payload.len() as u8;
    let Body::Graph { points, rest, .. } = decoded(b'Q', attr, &payload) else {
        panic!("not a graph: {:?}", decoded(b'Q', attr, &payload));
    };
    assert_eq!(points.len(), 1);
    assert_eq!(
        rest, b"\xaa\xbb\xcc",
        "the odd bytes are reported, not swallowed"
    );
    assert_eq!(decoded(b'Q', attr, &payload).encode(), payload);
    assert_eq!(
        Points::new(b"\x00\x01").len(),
        0,
        "a half pair is not a point"
    );
    assert!(Points::new(b"").is_empty());
    assert_eq!(Points::new(b"\x00\x01\x00\x02").get(1), None);
}

#[test]
fn a_gradient_keeps_as_many_points_as_attr_and_the_payload_both_allow() {
    // `disp:569-606` reads up to four pairs; below four the builder derives the
    // missing ones as `(gp0 + gp1 + 1) / 2` (`0x10006110.c:600-612`), which is an M2
    // question. Above four the extra bytes are not points the plug-in would read.
    let four = points_bytes(&[(1, 2), (3, 4), (5, 6), (7, 8)]);
    let Body::GradientPoints { points, rest } = decoded(b'K', 16, &four) else {
        panic!("not points: {:?}", decoded(b'K', 16, &four));
    };
    assert_eq!(points.len(), 4);
    assert_eq!(rest, &[] as &[u8]);

    let five = points_bytes(&[(1, 2), (3, 4), (5, 6), (7, 8), (9, 10)]);
    let Body::GradientPoints { points, rest } = decoded(b'K', 20, &five) else {
        panic!("not points");
    };
    assert_eq!(points.len(), 4, "the plug-in reads four and no more");
    assert_eq!(
        rest,
        &five[16..],
        "the fifth pair stays unread rather than invented"
    );
    assert_eq!(decoded(b'K', 20, &five).encode(), five);

    // An attribute smaller than the payload bounds what is read.
    let Body::GradientPoints { points, rest } = decoded(b'K', 4, &four) else {
        panic!("not points");
    };
    assert_eq!(points.len(), 1, "attr asked for one pair");
    assert_eq!(rest, &four[4..]);
}

#[test]
fn the_level_record_is_a_newtype_and_not_a_number() {
    // `disp:863-868`: the plug-in stores the b16 verbatim, and -6 is a consequence of
    // its high byte rather than a field in the record.
    let Body::Level { level, rest } = decoded(b'V', 2, b"\x01\x04") else {
        panic!("not a level: {:?}", decoded(b'V', 2, b"\x01\x04"));
    };
    assert_eq!(level, Level(0x0104));
    assert_eq!(rest, &[] as &[u8]);
    assert_eq!(decoded(b'V', 2, b"\x01\x04").encode(), vec![1, 4]);
}

#[test]
fn the_no_payload_group_splits_where_the_dispatcher_splits_it() {
    // Two tags can have an empty payload for different reasons: the dispatcher has a
    // `case` that reads only the attribute (an attribute record, `NoFields`), or it
    // has no `case` at all and the bytes are dropped (a no-op, `Ignored`). The
    // distinction only shows up in the classification, so it is checked against the
    // two groups the dispatcher really has.
    //
    // The attribute records are the lowercase `case` labels that are not the copies
    // (`'s`', `'u`'), not the resource (`'b`'), and not in the shared no-op case
    // (`'#`', `'N`', `'Y`', `'j`', `'n`', `'x`'); the digits reach `default:`, which
    // clears the current object for them (`dispatcher:177-181`), so they are not
    // no-ops either.
    for &tag in b"0123456789acdefiorqtvwyz" {
        assert!(
            matches!(
                decoded(tag, 9, b""),
                Body::NoFields(_) | Body::CopyFromAttribute(_)
            ),
            "'{}' is a dispatcher case that reads only the attribute byte",
            tag as char
        );
        assert!(
            !is_no_op(tag),
            "'{}' has an effect, so it is not a no-op",
            tag as char
        );
    }
    // A lowercase byte with no `case`, and an uppercase one above the range the
    // dispatcher names: both are consumed on LENGTH and dropped.
    for &tag in b"gklmph{|}" {
        assert_eq!(
            decoded(tag, 5, b""),
            Body::Ignored(b""),
            "'{}' reaches no case",
            tag as char
        );
        assert!(is_no_op(tag), "'{}' has no effect", tag as char);
    }
    // The shared no-op case at `dispatcher:182-187` has a `case`, so `has_handler`
    // is true and `is_no_op` is still true: the case breaks without doing anything.
    for &tag in b"#NYjnx" {
        assert!(is_no_op(tag), "'{}' is the shared no-op case", tag as char);
    }
}

#[test]
fn the_small_records_are_their_whole_payload() {
    // `'@`'s two b16s (`disp:253-272`) and `'G`'s link (`disp:359-408`).
    let Body::Member { link, value, rest } = decoded(b'@', 4, b"\x00\x01\x00\x02") else {
        panic!("not a member: {:?}", decoded(b'@', 4, b"\x00\x01\x00\x02"));
    };
    assert_eq!((link, value), (1, 2));
    assert_eq!(rest, &[] as &[u8]);
    let Body::Ghost { link, rest } = decoded(b'G', 2, b"\x00\x03") else {
        panic!("not a ghost: {:?}", decoded(b'G', 2, b"\x00\x03"));
    };
    assert_eq!(link, 3, "the link field every builder record starts with");
    assert_eq!(rest, &[] as &[u8]);
    // The digits clear the current object and carry no payload at all.
    assert_eq!(decoded(b'5', 0, b""), Body::NoFields(b""));
    assert_eq!(decoded(b'w', 4, b""), Body::NoFields(b""));
}

// -- writing ---------------------------------------------------------------

#[test]
fn a_writer_refuses_a_name_the_plug_in_would_reject() {
    // `0x10004a90.c` compares the first three header bytes against "EVA".
    assert!(Writer::with_name(b"MPEG").is_none());
    assert!(Writer::with_name(b"EV").is_none());
    assert!(Writer::with_name(b"EVA").is_some());
    assert_eq!(Writer::default().as_slice(), b"#\x0aEVA evan  ");
}

#[test]
fn a_header_is_reproduced_so_a_rewritten_file_keeps_its_producer() {
    // Every corpus file says "EVA-Sharp "; rewriting its records must not turn that
    // into a claim that evan wrote someone else's show.
    let data = b"#\x0aEVA-Sharp V\x02\x01\x10P\x00d\xff\xff";
    let stream = parse(data).expect("a parseable stream");
    let mut writer = Writer::from_header(&stream.header);
    for found in stream.records() {
        writer.push_record(found);
    }
    assert_eq!(
        writer.finish(),
        data.to_vec(),
        "a round trip through the Writer must be a no-op"
    );
    assert_eq!(encode_stream(&stream), data.to_vec());
}

#[test]
fn a_written_file_ends_with_the_pair_every_sample_ends_with() {
    // All 14 files end `ff ff`; the second byte is the terminator's attribute, which
    // the dispatcher reads and never uses (`disp:1063-1064`).
    assert_eq!(evan_format::TERMINATOR, [0xff, 0xff]);
    let mut writer = Writer::new();
    assert!(!writer.is_empty(), "a writer always starts with its header");
    assert_eq!(writer.len(), 12);
    writer.push_body(b'V', 2, &decoded(b'V', 2, b"\x01\x00"));
    assert_eq!(writer.len(), 16, "the header and one four-byte record");
    assert_eq!(
        writer.finish(),
        vec![
            b'#', 0x0a, b'E', b'V', b'A', b' ', b'e', b'v', b'a', b'n', b' ', b' ', b'V', 2, 1, 0,
            0xff, 0xff
        ]
    );
}

#[test]
fn padding_between_records_is_the_resync_byte_only() {
    // `disp:77-88` drops one 0x00 at a time to realign; anything else there would be
    // read as a tag, so a writer restoring a file's padding restores exactly that.
    let mut writer = Writer::new();
    writer.push(b'V', 2, b"\x01\x00").push_resync_padding(3);
    assert_eq!(&writer.as_slice()[16..], &[0, 0, 0]);
}

#[test]
fn a_record_with_no_payload_encodes_to_nothing() {
    // A record that carried no bytes must not gain any.
    assert_eq!(Body::encode(&Body::FilePlaceholder), Vec::new());
    assert_eq!(Body::encode(&Body::Label(b"")), Vec::new());
    assert_eq!(Body::encode(&Body::Raw(b"")), Vec::new());
    assert_eq!(Body::encode(&Body::NoFields(b"")), Vec::new());
    assert_eq!(Body::encode(&Body::Ignored(b"")), Vec::new());
    assert_eq!(Body::encode(&Body::CopyFromAttribute(b"")), Vec::new());
    assert_eq!(Body::encode(&Body::PointFlags(b"")), Vec::new());
}
