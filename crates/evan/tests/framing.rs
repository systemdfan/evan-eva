// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! Port of `tests/test_reader.py`, one Rust test per Python test.
//!
//! The Python implementation is the oracle this crate is checked against, so these
//! assertions are kept in lockstep with it rather than re-derived. Every expected
//! length is a claim about `npeva32.dll` Ver. 2.81 as much as about this code; the
//! rule behind each group is in [`evan_format::framing`].

use evan_format::{iter_records, parse, Error, Level, Record, Status, TAG_END};

/// One record as it appears on disk: tag, attr, then LENGTH bytes.
fn record(tag: u8, attr: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![tag, attr];
    out.extend_from_slice(payload);
    out
}

/// A whole file: the `#` header, the records, then the `0xff` terminator.
fn file_of(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"#\x0aEVA-Sharp ".to_vec();
    for part in parts {
        out.extend_from_slice(part);
    }
    out.extend_from_slice(&[TAG_END, 0x00]);
    out
}

fn first(data: &[u8]) -> Record<'_> {
    // `Record` is `Copy`, and its bytes borrow from `data` rather than from the
    // `Stream`, so copying one out of the temporary is sound.
    *parse(data)
        .expect("parses")
        .records()
        .first()
        .expect("at least one record")
}

fn size_of(tag: u8, attr: u8) -> usize {
    first(&file_of(&[record(tag, attr, &[0; 40])])).size()
}

// --- HeaderTest ---------------------------------------------------------------

#[test]
fn magic_length_and_first_offset() {
    let data = file_of(&[record(b'V', 2, b"\x01\x01")]);
    let stream = parse(&data).expect("parses");
    assert_eq!(stream.header.size, 10);
    assert_eq!(stream.header.name, b"EVA-Sharp ");
    assert_eq!(stream.header.first_record_offset(), 12);
    assert_eq!(stream.records()[0].offset, 12);
}

#[test]
fn a_longer_producer_name_pushes_the_records_out() {
    let data = [b"#\x07EVA9VAe".to_vec(), record(b'V', 2, b"\x01\x01")].concat();
    let data = [data, vec![TAG_END, 0x00]].concat();
    let stream = parse(&data).expect("parses");
    assert_eq!(stream.header.size, 7);
    assert_eq!(stream.header.first_record_offset(), 9);
    assert_eq!(stream.records()[0].offset, 9);
}

#[test]
fn missing_magic_is_an_error() {
    let error = parse(b"@ABCDEFGH\xff\x00").expect_err("bad magic");
    assert_eq!(error, Error::BadMagic(b'@'));
    assert!(!error.is_truncation());
}

#[test]
fn magic_that_is_not_eva_is_an_error() {
    let error = parse(b"#\x03PNG\xff\x00").expect_err("not EVA");
    assert!(matches!(error, Error::NotEva { .. }), "{error}");
    assert!(!error.is_truncation());
}

// --- LengthTest -------------------------------------------------------------

#[test]
fn explicit_length_entries() {
    // tag, total record size: LENGTH + the two head bytes.
    for (tag, expected) in [
        (b'F', 4),
        (b'G', 4),
        (b'U', 4),
        (b'P', 3),
        (b'R', 7),
        (b'X', 13),
    ] {
        assert_eq!(size_of(tag, 6), expected, "tag {}", tag as char);
    }
}

#[test]
fn v_and_i_take_their_length_from_the_attribute() {
    // Writers use attr 2 for 'V' and 4 for 'I'; the plug-in has no fixed entry for
    // either, so a longer attribute is carried, not truncated.
    assert_eq!(size_of(b'V', 2), 4);
    assert_eq!(size_of(b'I', 4), 6);
    assert_eq!(size_of(b'V', 6), 8);
}

#[test]
fn vector_length_is_points_times_four_plus_two() {
    for points in [0u8, 1, 4, 20] {
        let data = file_of(&[record(b'L', points, &vec![0; usize::from(points) * 4 + 2])]);
        let rec = first(&data);
        assert_eq!(rec.size(), usize::from(points) * 4 + 4);
        assert_eq!(rec.body.len(), usize::from(points) * 4 + 2);
    }
}

#[test]
fn uppercase_default_is_the_attribute() {
    let data = file_of(&[record(b'K', 8, &[0x11; 8])]);
    let rec = first(&data);
    assert_eq!(rec.size(), 10);
    assert_eq!(rec.body, &[0x11; 8]);
}

#[test]
fn lowercase_tags_carry_no_payload() {
    for &tag in b"tqryzadeofcijg" {
        let data = file_of(&[record(tag, 0x40, b"junk")]);
        let rec = first(&data);
        assert_eq!(rec.size(), 2, "tag {}", tag as char);
        assert_eq!(rec.attr, 0x40);
        assert!(rec.body.is_empty());
    }
}

#[test]
fn unknown_uppercase_tag_uses_the_attribute() {
    let data = file_of(&[record(b'M', 3, b"abc")]);
    let rec = first(&data);
    assert_eq!(rec.size(), 5);
    assert_eq!(rec.body, b"abc");
}

// --- EmbeddedResourceTest ---------------------------------------------------

#[test]
fn the_inline_length_wins_over_the_attribute() {
    let blob = [
        b"\xff\xffN\x00".to_vec(),
        5u32.to_be_bytes().to_vec(),
        b"hello".to_vec(),
    ]
    .concat();
    let data = file_of(&[record(b'b', 4, &blob), record(b'w', 0x30, b"")]);
    let stream = parse(&data).expect("parses");
    let (first, second) = (&stream.records()[0], &stream.records()[1]);
    assert_eq!(first.tag, b'b');
    assert_eq!(first.body, blob.as_slice());
    assert_eq!(first.size(), 10 + 5);
    assert_eq!(second.tag, b'w');
    assert_eq!(second.offset, 12 + 15);
}

#[test]
fn a_bad_inline_magic_is_an_error() {
    let blob = [
        b"\xff\xffX\x00".to_vec(),
        1u32.to_be_bytes().to_vec(),
        b"a".to_vec(),
    ]
    .concat();
    let error = parse(&file_of(&[record(b'b', 1, &blob)])).expect_err("bad magic");
    assert!(
        matches!(error, Error::BadEmbeddedMagic { offset: 12 }),
        "{error}"
    );
}

#[test]
fn a_truncated_inline_blob_is_an_error() {
    let blob = [
        b"\xff\xffN\x00".to_vec(),
        99u32.to_be_bytes().to_vec(),
        b"a".to_vec(),
    ]
    .concat();
    let error = parse(&file_of(&[record(b'b', 1, &blob)])).expect_err("truncated");
    assert!(matches!(error, Error::EmbeddedTruncated { .. }), "{error}");
    assert!(error.is_truncation());
}

// --- FramingEdgeTest --------------------------------------------------------

#[test]
fn zero_bytes_resync_one_byte_at_a_time() {
    let data = file_of(&[vec![0x00, 0x00], record(b'V', 2, b"\x01\x01")]);
    let stream = parse(&data).expect("parses");
    assert_eq!(stream.resyncs(), &[12, 13]);
    assert_eq!(stream.records()[0].tag, b'V');
    assert_eq!(stream.records()[0].offset, 14);
}

#[test]
fn ff_ends_the_stream_and_consumes_its_attribute_byte() {
    let data = file_of(&[record(b'P', 0, b"\x64")]);
    let stream = parse(&data).expect("parses");
    assert_eq!(stream.status(), Status::End);
    assert_eq!(stream.status().as_str(), "end");
    assert_eq!(stream.end(), data.len());
    assert_eq!(stream.trailing(data.len()), 0);
}

#[test]
fn no_terminator_is_a_truncation() {
    let data = [b"#\x0aEVA-Sharp ".to_vec(), record(b'V', 2, b"\x01\x01")].concat();
    let error = parse(&data).expect_err("unterminated");
    assert!(matches!(error, Error::TagTruncated { .. }), "{error}");
    assert!(error.is_truncation());
}

#[test]
fn a_short_payload_is_a_truncation() {
    let data = [b"#\x0aEVA-Sharp ".to_vec(), record(b'X', 0xFF, &[0; 4])].concat();
    let error = parse(&data).expect_err("short payload");
    assert!(
        matches!(
            error,
            Error::PayloadTruncated {
                offset: 12,
                tag: b'X'
            }
        ),
        "{error}"
    );
}

#[test]
fn version_follows_the_v_record() {
    let data = file_of(&[record(b'V', 2, b"\x01\x10")]);
    let stream = parse(&data).expect("parses");
    assert_eq!(stream.level(), Some(Level(0x0110)));
}

#[test]
fn version_is_absent_without_a_v_record() {
    // The Python oracle returns the sentinel 0 here; a Level(0) would claim the
    // stream declared level zero, so this crate says "none" instead.
    let data = file_of(&[record(b'w', 16, b"")]);
    let stream = parse(&data).expect("parses");
    assert_eq!(stream.level(), None);
}

// --- RecordAccessorsTest ----------------------------------------------------

fn sample() -> Record<'static> {
    static BODY: [u8; 5] = [0x12, 0x34, 0x80, 0x01, 0xff];
    Record {
        offset: 0x10,
        tag: b'L',
        attr: 2,
        body: &BODY,
    }
}

#[test]
fn big_endian_reads() {
    let rec = sample();
    assert_eq!(rec.u16(0), Some(0x1234));
    assert_eq!(rec.s16(2), Some(-32767));
    assert_eq!(rec.u8(4), Some(0xff));
    assert_eq!(rec.s32(0), Some(0x1234_8001u32 as i32));
}

#[test]
fn cstr_stops_at_the_nul() {
    static BODY: [u8; 8] = *b"\x00abc\0def";
    let rec = Record {
        offset: 0,
        tag: b'J',
        attr: 5,
        body: &BODY,
    };
    assert_eq!(rec.cstr(1), b"abc");
    assert_eq!(rec.cstr(5), b"def");
}

#[test]
fn out_of_range_is_none() {
    assert_eq!(sample().u16(4), None);
    assert_eq!(sample().u8(9), None);
    assert_eq!(sample().u32(2), None);
    assert!(sample().cstr(9).is_empty());
}

#[test]
fn size_and_end() {
    let rec = sample();
    assert_eq!(rec.size(), 7);
    assert_eq!(rec.end(), 0x17);
    // The record is re-serialisable from its own parts, which is what a
    // byte-exact writer rests on.
    assert_eq!(rec.encoded(), vec![b'L', 2, 0x12, 0x34, 0x80, 0x01, 0xff]);
}

#[test]
fn find_by_tag() {
    let data = file_of(&[
        record(b'X', 0xFF, &[0; 11]),
        record(b'w', 48, b""),
        record(b't', 2, b""),
    ]);
    let stream = parse(&data).expect("parses");
    let offsets: Vec<usize> = stream.find(b'w').map(|r| r.offset).collect();
    assert_eq!(offsets, vec![0x19]);
    assert_eq!(stream.find(b'T').count(), 0);
}

// --- beyond the Python port -------------------------------------------------

#[test]
fn records_start_after_the_header_and_end_at_the_terminator() {
    // `iter_records` alone, which is how a nested `.eva` inside a `'b'` record gets
    // read: the caller already knows where the sub-stream begins.
    let data = file_of(&[record(b'V', 2, b"\x01\x01"), record(b'P', 1, b"\x64")]);
    let walk = iter_records(&data, 12).expect("walks");
    assert_eq!(walk.records.len(), 2);
    assert_eq!(walk.status, Status::End);
    assert_eq!(walk.end, data.len());
    assert!(walk.resyncs.is_empty());
}

#[test]
fn every_record_repeats_its_own_bytes() {
    // read -> write is byte-exact for the framing layer alone: tag, attr, body.
    let parts = [
        record(b'V', 2, b"\x01\x01"),
        record(b'L', 1, b"abcdef"), // LENGTH = 1 * 4 + 2
        record(b'b', 4, &[0xff, 0xff, 0x4e, 0x00, 0, 0, 0, 2, b'h', b'i']),
        record(b't', 3, b""),
    ];
    let data = file_of(&parts);
    let stream = parse(&data).expect("parses");
    let mut rebuilt = b"#\x0aEVA-Sharp ".to_vec();
    for rec in stream.records() {
        rebuilt.extend_from_slice(&rec.encoded());
    }
    rebuilt.extend_from_slice(&[TAG_END, 0x00]);
    assert_eq!(rebuilt, data);
}
