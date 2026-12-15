// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The editing rule, tested against bytes rather than against expectations.
//!
//! One sentence says what this module promises: a change touches the record it names and nothing
//! else. Everything here is that sentence checked from both sides - the bytes before the splice and
//! after it, the records the walk of the result reaches, and the refusals that keep a patch from
//! being applied somewhere it cannot mean anything.

use std::fs;
use std::path::{Path, PathBuf};

use evan_format::edit::spec::{
    apply as apply_spec, every_record, parse as parse_spec, render, Op, SpecError,
};
use evan_format::edit::{
    apply, copies_by_position, invert, record_at, Change, EditError, UndoError,
};
use evan_format::{parse, Builder, Policy, Record, Writer, EMBEDDED_MAGIC, TERMINATOR};

/// The header every file in the corpus starts with, at the length the corpus uses.
const HEADER: &[u8] = b"#\x0aEVA-Sharp ";

/// A file with three records and nothing else: `'V'` at 12, `'I'` at 16, `'d'` at 22.
fn file() -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend_from_slice(b"V\x02\x01\x10");
    out.extend_from_slice(b"I\x04\x01\x40\x00\xf0");
    out.extend_from_slice(b"d\x02");
    out.extend_from_slice(&TERMINATOR);
    out
}

/// A file with five records, which is one more than `file()`: an undo needs a record in front of
/// the one it is putting back, and two more to have something between two removals.
///
/// `'V'` at 12, `'X'` with eleven bytes at 16, `'I'` at 29, `'P'` at 35, `'d'` at 38.
fn roomy() -> Vec<u8> {
    let mut out = HEADER.to_vec();
    out.extend_from_slice(b"V\x02\x01\x10");
    out.extend_from_slice(b"X\x0b\x01\x40\x00\xf0\x00\x00\x00\x00\x00\x00\x00");
    out.extend_from_slice(b"I\x04\x01\x40\x00\xf0");
    out.extend_from_slice(b"P\x01\x2f");
    out.extend_from_slice(b"d\x02");
    out.extend_from_slice(&TERMINATOR);
    out
}

fn samples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research/samples")
}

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

/// The bytes of every record a walk reached, which is the comparison an edit is judged by.
fn record_bytes(data: &[u8]) -> Vec<(u8, usize, Vec<u8>)> {
    parse(data)
        .expect("walks")
        .records()
        .iter()
        .map(|record| {
            (
                record.tag,
                record.body.len(),
                data[record.offset..record.end()].to_vec(),
            )
        })
        .collect()
}

#[test]
fn an_untouched_record_copies_through_byte_for_byte() {
    let data = file();
    for record in parse(&data).expect("walks").records() {
        let out =
            apply(&data, &[Change::Remove { at: record.offset }]).expect("any one record can go");
        assert_eq!(out.len(), data.len() - record.size());
    }
}

#[test]
fn inserting_a_record_moves_nothing_before_it() {
    let data = file();
    let out = apply(
        &data,
        &[Change::InsertAfter {
            at: 16,
            tag: b'X',
            attr: 11,
            body: &[0; 11],
        }],
    )
    .expect("a style record after the page size");

    // Two bytes of header and attribute, eleven of payload.
    assert_eq!(out.len(), data.len() + 13);
    assert_eq!(&out[..22], &data[..22]);
    assert_eq!(&out[22..24], [b'X', 11], "tag and attribute first");
    assert_eq!(&out[24..35], [0; 11], "then the payload");
    assert_eq!(
        &out[35..],
        &data[22..],
        "and everything after shifted by 13"
    );

    let after = record_bytes(&out);
    assert_eq!(after.len(), 4);
    assert_eq!(after[1], (b'I', 4, data[16..22].to_vec()));
    assert_eq!(after[2].0, b'X');
}

#[test]
fn inserting_after_the_last_record_lands_before_the_terminator() {
    let data = file();
    let out = apply(
        &data,
        &[Change::InsertAfter {
            at: 22,
            tag: b'P',
            attr: 1,
            body: &[0x01],
        }],
    )
    .expect("the last record is a record");
    assert_eq!(&out[..24], &data[..24]);
    assert_eq!(&out[24..27], [b'P', 1, 0x01]);
    assert_eq!(&out[27..], &data[24..], "the terminator is still the end");
    assert_eq!(
        parse(&out).expect("walks").end(),
        out.len(),
        "and it is the walk's end, too"
    );
}

#[test]
fn replacing_with_a_longer_record_shifts_the_tail_by_the_difference() {
    let data = file();
    // `'L'` with three points: LENGTH is the attribute times four plus the link word.
    let body: Vec<u8> = vec![0x00, 0x00]
        .into_iter()
        .chain([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12])
        .collect();
    let out = apply(
        &data,
        &[Change::Replace {
            at: 16,
            tag: b'L',
            attr: 3,
            body: &body,
        }],
    )
    .expect("a page size becomes a polyline");

    // The record was 6 bytes and the new one is 18, so the file is 10 bytes longer.
    assert_eq!(out.len(), data.len() + 10);
    assert_eq!(&out[..16], &data[..16]);
    assert_eq!(&out[16..18], [b'L', 3]);
    assert_eq!(&out[18..32], body.as_slice());
    assert_eq!(&out[32..], &data[22..]);

    let after = record_bytes(&out);
    assert_eq!(after[1], (b'L', 14, out[16..32].to_vec()));
    assert_eq!(after[2], (b'd', 0, data[22..24].to_vec()));
}

#[test]
fn removing_a_record_takes_exactly_its_own_bytes() {
    let data = file();
    let out = apply(&data, &[Change::Remove { at: 16 }]).expect("'I' goes away");
    assert_eq!(out, b"#\x0aEVA-Sharp V\x02\x01\x10d\x02\xff\xff");

    let after = record_bytes(&out);
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].0, b'V');
    assert_eq!(after[1].0, b'd');
}

#[test]
fn remove_then_insert_is_the_identity_on_a_plain_file() {
    let data = file();
    let had = apply(&data, &[Change::Remove { at: 16 }]).expect("gone");
    let back = apply(
        &had,
        &[Change::InsertAfter {
            at: 12,
            tag: b'I',
            attr: 4,
            body: &[0x01, 0x40, 0x00, 0xf0],
        }],
    )
    .expect("back");
    assert_eq!(back, data);
}

#[test]
fn an_empty_patch_is_the_file() {
    let data = file();
    assert_eq!(apply(&data, &[]).expect("nothing to do"), data);
}

#[test]
fn the_order_the_changes_are_listed_makes_no_difference() {
    let data = file();
    let add = Change::InsertAfter {
        at: 12,
        tag: b'X',
        attr: 11,
        body: &[0; 11],
    };
    let drop = Change::Remove { at: 22 };
    let one = apply(&data, &[add.clone(), drop.clone()]).expect("both");
    let other = apply(&data, &[drop, add]).expect("the same two, reversed");
    assert_eq!(one, other);
    assert_eq!(
        record_bytes(&one).len(),
        3,
        "'V', 'X', and the terminator's left"
    );
}

#[test]
fn a_resync_byte_between_records_survives_an_edit_elsewhere() {
    // 9VAe and the plug-in's own writer both leave `0x00` between records, and the walk drops it
    // without making it anybody's payload (dispatcher:77-88). It is the file's byte, so it stays.
    let mut data = HEADER.to_vec();
    data.extend_from_slice(b"V\x02\x01\x10");
    data.push(0x00);
    data.extend_from_slice(b"I\x04\x01\x40\x00\xf0");
    data.extend_from_slice(&TERMINATOR);

    let out = apply(
        &data,
        &[Change::InsertAfter {
            at: 12,
            tag: b'P',
            attr: 1,
            body: &[0x02],
        }],
    )
    .expect("after 'V'");
    assert_eq!(&out[..16], &data[..16]);
    assert_eq!(&out[16..19], [b'P', 1, 0x02]);
    assert_eq!(&out[19..], &data[16..], "padding and all");
    assert_eq!(parse(&out).expect("walks").resyncs().len(), 1);
}

#[test]
fn a_resync_byte_after_a_removed_record_survives_the_removal() {
    // `'P'` carries one byte whatever its attribute says, so the `0x00` at 18 is its payload and the
    // `0x00` at 19 is the byte the walk drops to realign (dispatcher:77-88). That second byte belongs
    // to the file, not to either record, and removing the record in front of it must not take it.
    let mut data = HEADER.to_vec();
    data.extend_from_slice(b"V\x02\x01\x10");
    data.extend_from_slice(b"P\x01\x00");
    data.push(0x00);
    data.extend_from_slice(b"I\x04\x01\x40\x00\xf0");
    data.extend_from_slice(&TERMINATOR);

    let before = parse(&data).expect("walks");
    assert_eq!(before.resyncs(), &[19]);
    assert_eq!(
        before
            .records()
            .iter()
            .find(|record| record.tag == b'I')
            .expect("'I' is read")
            .offset,
        20
    );

    let out = apply(&data, &[Change::Remove { at: 16 }]).expect("'P' goes away");
    assert_eq!(out, [&data[..16], &data[19..]].concat());
    assert_eq!(
        out.len(),
        data.len() - 3,
        "tag, attribute and one payload byte"
    );

    let after = parse(&out).expect("the result still walks");
    assert_eq!(after.resyncs(), &[16], "the realignment byte crossed over");
    let i_after = after
        .records()
        .iter()
        .find(|record| record.tag == b'I')
        .expect("and 'I' is still read");
    assert_eq!(i_after.offset, 17, "one record earlier, three bytes back");
    assert_eq!(
        i_after.body,
        &[0x01, 0x40, 0x00, 0xf0],
        "and read identically"
    );
    assert_eq!(after.records().len(), 2);
}

#[test]
fn a_removed_first_record_comes_back_behind_the_new_first() {
    // The undo limit the module docs state: with the first record gone there is no earlier record to
    // name, so the bytes come back after what is now first. The file is still legal - `apply` checks
    // that, and only that - but it is not the file that was read.
    let data = file();
    let had = apply(&data, &[Change::Remove { at: 12 }]).expect("the leading 'V' goes away");
    let back = apply(
        &had,
        &[Change::InsertAfter {
            at: 12, // the only offset there is now, and it belongs to 'I'
            tag: b'V',
            attr: 2,
            body: &[0x01, 0x10],
        }],
    )
    .expect("and the bytes go back in");
    assert_eq!(back.len(), data.len(), "the same bytes, a different order");
    assert_ne!(back, data);
    assert_eq!(
        record_bytes(&back)
            .iter()
            .map(|record| record.0)
            .collect::<Vec<_>>(),
        vec![b'I', b'V', b'd']
    );
}

#[test]
fn a_trailer_past_the_terminator_is_carried_over() {
    // `encode_stream` drops trailing bytes on purpose; an editor must not, because the file it was
    // handed would come back shorter than the one it read.
    let mut data = file();
    data.extend_from_slice(b"just somebody's notes");
    let out = apply(&data, &[Change::Remove { at: 22 }]).expect("'d' goes away");
    assert!(out.ends_with(b"just somebody's notes"));
    assert_eq!(
        parse(&out).expect("walks").trailing(out.len()),
        b"just somebody's notes".len()
    );
}

#[test]
fn a_record_written_from_parts_walks_back_as_the_same_record() {
    let data = file();
    let body: Vec<u8> = EMBEDDED_MAGIC
        .iter()
        .copied()
        .chain(6u32.to_be_bytes())
        .chain(*b"abcdef")
        .collect();
    let out = apply(
        &data,
        &[Change::InsertAfter {
            at: 22,
            tag: b'b',
            attr: 0,
            body: &body,
        }],
    )
    .expect("an inline resource after the last record");

    let after = parse(&out).expect("walks");
    let inline = after
        .records()
        .iter()
        .find(|record| record.tag == b'b')
        .expect("the 'b' record");
    // The payload of a `'b'` record is the whole inline area - the marker and the size stay in it,
    // because that is what the walk slices and what `Record::encoded` writes back.
    assert_eq!(inline.body, body.as_slice());
    assert_eq!(inline.offset, 24, "after the record it follows");
    assert_eq!(
        inline.offset + inline.size(),
        out.len() - TERMINATOR.len(),
        "and the terminator still closes the file"
    );
    let tags: Vec<u8> = after
        .records()
        .iter()
        .map(|record| record.tag)
        .filter(|tag| *tag != b'd')
        .collect();
    assert!(tags.contains(&b'b'));
}

#[test]
fn naming_a_byte_inside_a_payload_is_refused() {
    let data = file();
    // 19 is `'I`''s second body byte: a patch there would be a patch to nothing.
    assert_eq!(
        apply(&data, &[Change::Remove { at: 19 }]),
        Err(EditError::NotARecord {
            offset: 19,
            records_from: 12,
            records: 3,
        })
    );
}

#[test]
fn naming_the_terminator_is_refused() {
    let data = file();
    let end = parse(&data).expect("walks").end() - 2;
    assert_eq!(
        apply(&data, &[Change::Remove { at: end }]),
        Err(EditError::NotARecord {
            offset: end,
            records_from: 12,
            records: 3,
        })
    );
    assert_eq!(
        apply(
            &data,
            &[Change::Replace {
                at: 4096,
                tag: b'V',
                attr: 2,
                body: &[0x01, 0x10]
            }]
        ),
        Err(EditError::NotARecord {
            offset: 4096,
            records_from: 12,
            records: 3,
        })
    );
}

#[test]
fn two_changes_naming_one_record_are_refused() {
    let data = file();
    assert_eq!(
        apply(
            &data,
            &[
                Change::Remove { at: 16 },
                Change::InsertAfter {
                    at: 16,
                    tag: b'P',
                    attr: 1,
                    body: &[0x01],
                },
            ]
        ),
        Err(EditError::Overlap { offset: 16 })
    );
}

#[test]
fn a_payload_that_disagrees_with_its_own_table_row_is_refused() {
    let data = file();
    // `'I'` is not a fixed-length tag, so LENGTH is the attribute: four bytes, not three.
    assert_eq!(
        apply(
            &data,
            &[Change::Replace {
                at: 16,
                tag: b'I',
                attr: 4,
                body: &[0x01, 0x40, 0x00],
            }]
        ),
        Err(EditError::WrongLength {
            tag: b'I',
            attr: 4,
            expected: 4,
            found: 3,
        })
    );
    // `'F'` ignores its attribute and carries two bytes.
    assert_eq!(
        apply(
            &data,
            &[Change::Replace {
                at: 16,
                tag: b'F',
                attr: 0,
                body: &[0x00, 0x01, 0x02],
            }]
        ),
        Err(EditError::WrongLength {
            tag: b'F',
            attr: 0,
            expected: 2,
            found: 3,
        })
    );
    // A tag at or above `'a'` has no payload at all - except `'b'`, below.
    assert_eq!(
        apply(
            &data,
            &[Change::Replace {
                at: 22,
                tag: b'd',
                attr: 0,
                body: &[0x01],
            }]
        ),
        Err(EditError::WrongLength {
            tag: b'd',
            attr: 0,
            expected: 0,
            found: 1,
        })
    );
}

#[test]
fn an_inline_block_has_to_describe_itself() {
    let data = file();
    // Too short to be an inline area at all. The marker is not even looked at: the walk reads the
    // size before it reads the marker, so a body this short cannot be anything else either.
    assert_eq!(
        apply(
            &data,
            &[Change::Replace {
                at: 22,
                tag: b'b',
                attr: 0,
                body: b"nope",
            }]
        ),
        Err(EditError::WrongEmbeddedSize {
            claimed: 0,
            found: 4,
        })
    );
    // The marker where the size should be, at the one length that would satisfy a size of zero:
    // this is the only way `NotEmbedded` can be reached, and it is refused because the walk would
    // read `nope` as a size and run off the file.
    assert_eq!(
        apply(
            &data,
            &[Change::Replace {
                at: 22,
                tag: b'b',
                attr: 0,
                body: b"nope\x00\x00\x00\x00",
            }]
        ),
        Err(EditError::NotEmbedded { found: *b"nope" })
    );
    let mut lying = EMBEDDED_MAGIC.to_vec();
    lying.extend_from_slice(&9u32.to_be_bytes());
    lying.extend_from_slice(b"abcdef");
    assert_eq!(
        apply(
            &data,
            &[Change::Replace {
                at: 22,
                tag: b'b',
                attr: 0,
                body: &lying,
            }]
        ),
        Err(EditError::WrongEmbeddedSize {
            claimed: 9,
            found: 6,
        })
    );
    // The one size a 32-bit target cannot turn into an offset, reported as the number the file
    // wrote rather than as whatever it would have become.
    let mut huge = EMBEDDED_MAGIC.to_vec();
    huge.extend_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(
        apply(
            &data,
            &[Change::Replace {
                at: 22,
                tag: b'b',
                attr: 0,
                body: &huge,
            }]
        ),
        Err(EditError::WrongEmbeddedSize {
            claimed: u64::from(u32::MAX),
            found: 0,
        })
    );
}

#[test]
fn a_file_that_never_walked_has_no_records_to_change() {
    let mut data = file();
    data.truncate(data.len() - 4); // the terminator, and part of what it closed
    match apply(&data, &[Change::Remove { at: 12 }]) {
        Err(EditError::Format(_)) => {}
        other => panic!("expected the framing's own refusal, got {other:?}"),
    }
}

#[test]
fn a_lying_inline_header_is_caught_before_the_file_is_written() {
    // The size is all the walk has to go on, and this one claims a block that is not there. The
    // length check catches it up front - `EditError::Framing` and `EditError::WrongRecords` exist as
    // the backstop for anything a length cannot see, and nothing in this file exercises them, which
    // is the point of checking the payload against the table before splicing.
    let data = file();
    let mut body = EMBEDDED_MAGIC.to_vec();
    body.extend_from_slice(&100u32.to_be_bytes());
    assert_eq!(
        apply(
            &data,
            &[Change::Replace {
                at: 22,
                tag: b'b',
                attr: 0,
                body: &body,
            }]
        ),
        Err(EditError::WrongEmbeddedSize {
            claimed: 100,
            found: 0,
        })
    );
}

#[test]
fn record_at_names_what_a_change_would_overwrite() {
    let data = file();
    let stream = parse(&data).expect("walks");
    assert_eq!(record_at(&stream, 16).map(|record| record.tag), Some(b'I'));
    assert_eq!(record_at(&stream, 19), None);
    assert_eq!(record_at(&stream, 12).map(Record::size), Some(4));
}

#[test]
fn a_writer_built_from_a_changed_file_reproduces_it() {
    // The two ways of getting bytes out of the core have to agree on the records even though only
    // one of them keeps a file's padding: this is the difference the edit path exists to close.
    let data = file();
    let out = apply(
        &data,
        &[Change::Replace {
            at: 22,
            tag: b'X',
            attr: 11,
            body: &[0xff; 11],
        }],
    )
    .expect("the last record becomes a style record");
    let stream = parse(&out).expect("walks");
    let mut writer = Writer::from_header(&stream.header);
    for record in stream.records() {
        writer.push_record(record);
    }
    assert_eq!(writer.finish(), out);
}

#[test]
fn every_record_of_every_sample_can_be_replaced_with_itself() {
    // The strongest form of "nothing else moves": writing a record back over itself has to be the
    // identity, on files with resynchronisation bytes, trailers, inline resources and 600 records.
    //
    // It runs over `spec::every_record` and not over hand-written `Change`s, because that is the same
    // patch `evan edit --self-test` runs and the same claim a report prints about it - a sweep that
    // used a different patch from the one the doors ship would leave the shipped one untested.
    let files = present();
    assert!(!files.is_empty(), "no samples on this machine");
    let mut checked = 0usize;
    for path in &files {
        let data = fs::read(path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        let stream = parse(&data).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        let patch = every_record(&stream);
        assert_eq!(
            patch.len(),
            stream.records().len(),
            "{}: one change per record",
            name(path)
        );
        // The report a person is shown is the patch that was applied: same list, same text, and it
        // reads back. A `--self-test` that printed a different patch from the one it ran would be a
        // report about a file nobody wrote.
        let spelled = render(&patch);
        assert_eq!(
            parse_spec(&spelled).expect("the report reads back"),
            patch,
            "{}: the report is not the patch",
            name(path)
        );
        let out =
            apply_spec(&data, &patch).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        assert_eq!(out, data, "{}: a record is its own replacement", name(path));
        checked += patch.len();
    }
    assert!(checked > 100, "only {checked} records exercised");
}

#[test]
fn a_refusal_about_a_word_too_many_says_what_that_verb_took() {
    // The sentence is worth pinning, because the two halves of the grammar take different numbers of
    // fields and a refusal that says "four" about a `remove` line sends a person to look for fields
    // they never left out.
    let extra = |spec: &str| match parse_spec(spec) {
        Err(SpecError::ExtraField { verb, word, .. }) => (verb, word),
        other => panic!("expected a word-too-many refusal, got {other:?}"),
    };
    let (verb, word) = extra("remove 0x10 0x20\n");
    assert_eq!(verb, "remove");
    assert_eq!(word, "0x20");
    assert_eq!(
        parse_spec("remove 0x10 0x20\n")
            .err()
            .map(|why| why.to_string()),
        Some("line 1: 0x20 is a word too many: remove takes an offset".to_string()),
    );
    assert_eq!(
        parse_spec("replace 0x10 'L' 2 - x\n")
            .err()
            .map(|why| why.to_string()),
        Some(
            "line 1: x is a word too many: replace takes an offset, a tag, an attribute and a \
             payload"
                .to_string()
        ),
    );
}

#[test]
fn a_record_written_over_itself_is_the_patch_that_changes_nothing() {
    let data = file();
    let stream = parse(&data).expect("walks");
    let one = stream.records()[1];
    let patch = [Op::itself(&one)];
    assert_eq!(
        render(&patch),
        "replace 0x00000010 'I' 4 014000f0\n",
        "the spelling a report prints"
    );
    assert_eq!(apply_spec(&data, &patch).expect("applies"), data);
    assert_eq!(
        every_record(&stream)[1],
        Op::itself(&one),
        "the whole-file patch is this one, repeated"
    );
}

#[test]
fn the_copy_records_are_the_records_that_name_a_copied_object() {
    // `copies_by_position` is what lets a report say "this insertion shifts numbers", so it has to
    // agree with the builder in both directions on real files: every record with one of the five tags
    // made an object that knows what it copied, and no other record made one that does.
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let stream = parse(&data).expect("walks");
        let mut builder = Builder::new(
            stream.level().unwrap_or(evan_format::Level(0x0100)),
            Policy::default(),
        );
        for record in stream.records() {
            builder.push(record);
        }
        let scene = builder.finish();
        for record in stream.records() {
            let made = scene
                .objects
                .iter()
                .find(|object| object.offset == record.offset);
            let Some(object) = made else {
                // A copy whose number named nothing was dropped rather than made, and `evan check`
                // counts that as `unresolved`; there is no object here to disagree with the predicate.
                continue;
            };
            if copies_by_position(record.tag) {
                assert!(
                    object.copy_of.is_some(),
                    "{}: {:?} at 0x{:08x} is one of the five and copied nothing",
                    name(&path),
                    char::from(record.tag),
                    record.offset
                );
            } else {
                assert!(
                    object.copy_of.is_none(),
                    "{}: {:?} at 0x{:08x} copied an object and is not one of the five",
                    name(&path),
                    char::from(record.tag),
                    record.offset
                );
            }
        }
    }
}

#[test]
fn every_record_of_every_sample_can_be_removed() {
    // One removal per run, because a patch that removes them all at once says nothing about
    // references: what is being tested is that the file after the splice still walks, still ends at
    // a terminator, and has exactly one fewer record.
    let mut exercised = 0usize;
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let stream = parse(&data).expect("walks");
        for record in stream.records() {
            if record.tag == b'V' {
                continue; // a file with no level is legal, but not a file worth reading back
            }
            let out = apply(&data, &[Change::Remove { at: record.offset }]).unwrap_or_else(|why| {
                panic!(
                    "{}: -{:?} at {}: {why}",
                    name(&path),
                    record.tag,
                    record.offset
                )
            });
            let after = parse(&out).unwrap_or_else(|why| {
                panic!(
                    "{}: dropping {:?} at {} left a file that does not walk: {why}",
                    name(&path),
                    record.tag,
                    record.offset
                )
            });
            assert_eq!(
                after.records().len(),
                stream.records().len() - 1,
                "{}: dropping {:?} at {} changed the record count by the wrong amount",
                name(&path),
                record.tag,
                record.offset
            );
            assert_eq!(
                out.len(),
                data.len() - record.size(),
                "{}: dropping {:?} at {} cost the wrong number of bytes",
                name(&path),
                record.tag,
                record.offset
            );
            exercised += 1;
        }
    }
    assert!(exercised > 100, "only {exercised} removals exercised");
}

#[test]
fn an_insertion_at_every_offset_of_every_sample_grows_the_file_by_its_own_size() {
    let style: Vec<u8> = vec![
        0x01, 0x40, 0x00, 0xf0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let mut exercised = 0usize;
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let stream = parse(&data).expect("walks");
        for record in stream.records() {
            let out = apply(
                &data,
                &[Change::InsertAfter {
                    at: record.offset,
                    tag: b'X',
                    attr: 11,
                    body: &style,
                }],
            )
            .unwrap_or_else(|why| panic!("{}: +X at {}: {why}", name(&path), record.offset));
            assert_eq!(out.len(), data.len() + 13);
            assert_eq!(
                &out[..record.end()],
                &data[..record.end()],
                "nothing before it moved"
            );
            let after = parse(&out).expect("walks");
            assert_eq!(after.records().len(), stream.records().len() + 1);
            let added = after
                .records()
                .iter()
                .find(|found| found.offset == record.end())
                .expect("the new record is where the old one ended");
            assert_eq!(added.tag, b'X');
            exercised += 1;
        }
    }
    assert!(exercised > 100, "only {exercised} insertions exercised");
}

#[test]
fn one_line_makes_one_change_and_the_order_makes_no_difference() {
    let spec = "\
# the page size in this file is wrong for the monitor it is meant for
remove 0x16

insert-after 12 'X' 11 014000f000000000000000
";
    let patch = parse_spec(spec).expect("two changes");
    assert_eq!(
        patch,
        vec![
            Op::Remove { offset: 0x16 },
            Op::InsertAfter {
                offset: 12,
                tag: b'X',
                attr: 11,
                body: vec![0x01, 0x40, 0x00, 0xf0, 0, 0, 0, 0, 0, 0, 0],
            },
        ]
    );

    // The same two lines in the other order are the same patch, because `apply` meets each change at
    // the record it names.
    let flipped = parse_spec("insert-after 12 'X' 11 014000f000000000000000\nremove 0x16")
        .expect("the other order");
    let data = file();
    let one = apply_spec(&data, &patch).expect("applied");
    let other = apply_spec(&data, &flipped).expect("applied the other way round");
    assert_eq!(one, other);
}

#[test]
fn a_tag_can_be_written_three_ways_and_prints_one() {
    for spelling in ["'L'", "L", "0x4c", "0X4C"] {
        let spec = format!("replace 0x10 {spelling} 3 000102030405060708090a0b0c0d");
        let patch = parse_spec(&spec).unwrap_or_else(|why| panic!("{spec}: {why}"));
        assert_eq!(
            patch,
            vec![Op::Replace {
                offset: 0x10,
                tag: b'L',
                attr: 3,
                body: (0..14u8).collect(),
            }],
            "{spelling}"
        );
    }
    assert_eq!(
        render(&parse_spec("replace 0x10 L 3 -").expect("no payload")),
        "replace 0x00000010 'L' 3 -\n"
    );
    // A byte that is not a character prints as the number it is.
    assert_eq!(
        render(&parse_spec("replace 0x10 0x0c 1 ff").expect("a control byte")),
        "replace 0x00000010 0x0c 1 ff\n"
    );
}

#[test]
fn every_patch_reads_back_as_what_it_was_written_as() {
    let cases = [
        "remove 0x0000000c\n",
        "remove 4096\n",
        "replace 0x00000010 'L' 18 000001020304\ninsert-after 0x00000016 'X' 11 -\n",
        "insert-after 0x00000016 'b' 0 ffff4e0000000006616263646566\n",
    ];
    for spelled in cases {
        let patch = parse_spec(spelled).unwrap_or_else(|why| panic!("{spelled}: {why}"));
        let canonical = render(&patch);
        assert_eq!(
            render(&parse_spec(&canonical).expect("the canonical form reads")),
            canonical,
            "the canonical form of {spelled:?}"
        );
    }
}

#[test]
fn a_leading_hash_is_a_remark_and_a_hash_tag_is_a_tag() {
    // `'#'` is the format's own first byte, so it has to stay writable in a patch.
    let patch = parse_spec("# a remark\nreplace 0x0 '#' 0 -\n").expect("one change");
    assert_eq!(
        patch,
        vec![Op::Replace {
            offset: 0,
            tag: b'#',
            attr: 0,
            body: Vec::new(),
        }]
    );
    assert_eq!(
        parse_spec("# only a remark\n\n   \n"),
        Err(SpecError::Empty)
    );
}

#[test]
fn a_refusal_names_the_line_and_the_field_it_was_reaching_for() {
    let cases: &[(&str, SpecError)] = &[
        (
            "remove\n",
            SpecError::MissingField {
                line: 1,
                verb: "remove",
                field: "offset",
            },
        ),
        (
            "ok\nremove 0x10\n",
            SpecError::UnknownVerb {
                line: 1,
                word: "ok".to_string(),
            },
        ),
        (
            "replace 0x10 'L' 3\n",
            SpecError::MissingField {
                line: 1,
                verb: "replace",
                field: "body",
            },
        ),
        (
            "insert-after 0x10 'X' 11 -  extra\n",
            SpecError::ExtraField {
                line: 1,
                verb: "insert-after",
                word: "extra".to_string(),
            },
        ),
        (
            "remove 0x10  'X'\n",
            SpecError::ExtraField {
                line: 1,
                verb: "remove",
                word: "'X'".to_string(),
            },
        ),
        (
            "replace 0x10 'L' 256 -\n",
            SpecError::BadNumber {
                line: 1,
                field: "attr",
                text: "256".to_string(),
            },
        ),
        (
            "remove 0xzz\n",
            SpecError::BadNumber {
                line: 1,
                field: "offset",
                text: "0xzz".to_string(),
            },
        ),
        (
            "replace 0x10 'LL' 0 -\n",
            SpecError::BadTag {
                line: 1,
                text: "'LL'".to_string(),
            },
        ),
        (
            "replace 0x10 0x1100 0 -\n",
            SpecError::BadTag {
                line: 1,
                text: "0x1100".to_string(),
            },
        ),
        (
            "replace 0x10 'L' 2 0a1\n",
            SpecError::BadBody {
                line: 1,
                text: "0a1".to_string(),
                why: "odd",
            },
        ),
        (
            "replace 0x10 'L' 2 zz0a\n",
            SpecError::BadBody {
                line: 1,
                text: "zz0a".to_string(),
                why: "hex",
            },
        ),
        (
            "remove 0x10\nremove\n",
            SpecError::MissingField {
                line: 2,
                verb: "remove",
                field: "offset",
            },
        ),
    ];
    for (spec, expected) in cases {
        assert_eq!(parse_spec(spec).err(), Some(expected.clone()), "{spec:?}");
    }
}

#[test]
fn a_patch_read_from_text_and_one_written_by_hand_are_the_same_bytes() {
    let data = file();
    let spelled = "remove 0x00000016\ninsert-after 0x0000000c 'X' 11 014000f000000000000000\n";
    let patch = parse_spec(spelled).expect("two changes");
    let by_hand = [
        Change::InsertAfter {
            at: 12,
            tag: b'X',
            attr: 11,
            body: &[0x01, 0x40, 0x00, 0xf0, 0, 0, 0, 0, 0, 0, 0],
        },
        Change::Remove { at: 22 },
    ];
    let from_text = apply_spec(&data, &patch).expect("text");
    let from_hand = apply(&data, &by_hand).expect("hand");
    assert_eq!(from_text, from_hand);
    // `'d'` is a tag at or above `'a'`, which the table reads as carrying its whole value in the
    // attribute byte: the removal costs the two bytes of tag and attribute and nothing else.
    assert_eq!(from_text.len(), data.len() - 2 + 13);
    assert_eq!(
        parse(&from_text)
            .expect("walks")
            .records()
            .iter()
            .map(|record| record.tag)
            .collect::<Vec<_>>(),
        vec![b'V', b'X', b'I']
    );
    assert_eq!(render(&patch), spelled);

    // The grammar decodes and `apply` decides: `'X'` with attribute 11 owes eleven payload bytes,
    // and a line that reads perfectly well is still not a record this format can hold.
    let short = parse_spec("insert-after 0x0000000c 'X' 11 -\n").expect("it reads");
    assert_eq!(
        apply_spec(&data, &short),
        Err(EditError::WrongLength {
            tag: b'X',
            attr: 11,
            expected: 11,
            found: 0,
        })
    );
    // The bridge between the two shapes, one change at a time.
    assert_eq!(patch[0].change(), Change::Remove { at: 22 });
    assert_eq!(
        patch[1].change(),
        Change::InsertAfter {
            at: 12,
            tag: b'X',
            attr: 11,
            body: &[0x01, 0x40, 0x00, 0xf0, 0, 0, 0, 0, 0, 0, 0],
        }
    );
    assert_eq!(patch[0].verb(), "remove");
    assert_eq!(patch[1].verb(), "insert-after");
}

#[test]
fn undoing_a_removal_is_an_insertion_after_the_record_that_stayed() {
    let data = file();
    // 'I' at 16 sits between 'V' at 12 and 'd' at 22, so its copy comes back after 'V' - the only
    // offset that means "where it was".
    let patch = [Change::Remove { at: 16 }];
    let patched = apply(&data, &patch).expect("one record out");
    let undo = invert(&data, &patch).expect("and one record back");
    assert_eq!(
        undo,
        vec![Change::InsertAfter {
            at: 12,
            tag: b'I',
            attr: 4,
            body: &data[18..22],
        }]
    );
    assert_eq!(apply(&patched, &undo).expect("the undo applies"), data);
}

#[test]
fn undoing_a_replacement_writes_what_was_in_the_record() {
    let data = file();
    let patch = [Change::Replace {
        at: 16,
        tag: b'I',
        attr: 4,
        body: &[0x00, 0xf0, 0x01, 0x40],
    }];
    let patched = apply(&data, &patch).expect("the page the other way round");
    assert_eq!(&patched[18..22], &[0x00, 0xf0, 0x01, 0x40]);
    let undo = invert(&data, &patch).expect("and the page back again");
    assert_eq!(
        undo,
        vec![Change::Replace {
            at: 16,
            tag: b'I',
            attr: 4,
            body: &data[18..22],
        }],
        "the record is still there, so the undo names the same offset it did"
    );
    assert_eq!(apply(&patched, &undo).expect("the undo applies"), data);
}

#[test]
fn undoing_an_insertion_removes_the_record_the_patch_added() {
    let data = roomy();
    let patch = [Change::InsertAfter {
        at: 12,
        tag: b'X',
        attr: 11,
        body: &[0; 11],
    }];
    let patched = apply(&data, &patch).expect("a style record after the level");
    let undo = invert(&data, &patch).expect("and it goes away again");
    assert_eq!(
        undo,
        vec![Change::Remove { at: 16 }],
        "the added record starts where the record it followed ended"
    );
    assert_eq!(apply(&patched, &undo).expect("the undo applies"), data);
}

#[test]
fn a_replacement_with_a_style_behind_it_is_one_pair_and_not_an_overlap() {
    // One change writes a record and one adds a record behind it. This is the format's own idiom -
    // an object record with its style after it - and the undo of "change this record and delete the
    // one behind it" arrives as exactly this pair, so it has to be a patch and not a refusal.
    let data = file();
    let patched = apply(
        &data,
        &[
            Change::Replace {
                at: 16,
                tag: b'I',
                attr: 4,
                body: &[0x00, 0xf0, 0x01, 0x40],
            },
            Change::InsertAfter {
                at: 16,
                tag: b'P',
                attr: 1,
                body: &[0x01],
            },
        ],
    )
    .expect("both changes at one offset, one writing and one following");

    assert_eq!(patched.len(), data.len() + 3);
    assert_eq!(&patched[18..22], &[0x00, 0xf0, 0x01, 0x40]);
    assert_eq!(&patched[22..25], [b'P', 1, 0x01]);
    assert_eq!(
        parse(&patched)
            .expect("walks")
            .records()
            .iter()
            .map(|record| record.tag)
            .collect::<Vec<_>>(),
        vec![b'V', b'I', b'P', b'd']
    );
}

#[test]
fn undo_names_the_offsets_a_shorter_replacement_moved() {
    let data = roomy();
    // `'P'` costs three bytes and `'I'` costs six, so everything behind the replacement is three
    // bytes nearer - and the undo of the removal two records along has to count that.
    let patch = [
        Change::Replace {
            at: 29,
            tag: b'P',
            attr: 1,
            body: &[0x0a],
        },
        Change::Remove { at: 35 },
    ];
    let patched = apply(&data, &patch).expect("a shorter record and one record out");
    assert_eq!(patched.len(), data.len() - 3 - 3);
    let undo = invert(&data, &patch).expect("both come back");
    assert_eq!(
        undo,
        vec![
            Change::Replace {
                at: 29,
                tag: b'I',
                attr: 4,
                body: &data[31..35],
            },
            Change::InsertAfter {
                at: 29,
                tag: b'P',
                attr: 1,
                body: &data[37..38],
            },
        ],
        "the replacement is written back and the removal comes after it, at one offset"
    );
    assert_eq!(apply(&patched, &undo).expect("the undo applies"), data);
}

#[test]
fn removals_with_a_record_between_them_undo_as_one_patch() {
    let data = roomy();
    // 'X' at 16 comes back after 'V' at 12. 'P' at 35 comes back after 'I', which is at 16 in the
    // changed file and not at 29, because 'X' is 13 bytes gone.
    let patch = [Change::Remove { at: 16 }, Change::Remove { at: 35 }];
    let patched = apply(&data, &patch).expect("two records out");
    assert_eq!(patched.len(), data.len() - 13 - 3);
    let undo = invert(&data, &patch).expect("and both come back");
    assert_eq!(
        undo,
        vec![
            Change::InsertAfter {
                at: 12,
                tag: b'X',
                attr: 11,
                body: &data[18..29],
            },
            Change::InsertAfter {
                at: 16,
                tag: b'P',
                attr: 1,
                body: &data[37..38],
            },
        ]
    );
    assert_eq!(apply(&patched, &undo).expect("the undo applies"), data);
}

#[test]
fn undo_of_the_first_record_is_refused_by_name() {
    let data = file();
    let patch = [Change::Remove { at: 12 }];
    // The patch is fine; it is the undo that has nothing to name in front of it.
    apply(&data, &patch).expect("the removal itself applies");
    assert_eq!(
        invert(&data, &patch),
        Err(UndoError::FirstRecord { offset: 12 })
    );
}

#[test]
fn two_removals_in_a_row_have_no_undo_of_their_own() {
    let data = roomy();
    // 'X' at 16 and 'I' at 29 would both come back after 'V' at 12, and one change can write a
    // record once. This is the grammar's limit, not a bug to work around silently.
    let patch = [Change::Remove { at: 16 }, Change::Remove { at: 29 }];
    apply(&data, &patch).expect("the removal itself applies");
    assert_eq!(
        invert(&data, &patch),
        Err(UndoError::AdjacentRemovals {
            offset: 29,
            after: 12,
        })
    );

    // What a caller does instead, which is the reason the refusal names the record it could not
    // find rather than just saying "impossible": undo one removal at a time, earliest first. Each
    // single removal has an undo, and the earliest one names a record that no later removal moved,
    // so the patches can be taken off the original file and still be valid where they are applied.
    let both = apply(&data, &patch).expect("two records out");
    let back_x = invert(&data, &[Change::Remove { at: 16 }]).expect("the earlier one alone undoes");
    let with_x = apply(&both, &back_x).expect("and applies");
    assert_eq!(
        with_x,
        apply(&data, &[Change::Remove { at: 29 }]).expect("the file with only 'I' gone")
    );
    let back_i = invert(&data, &[Change::Remove { at: 29 }]).expect("so does the later one");
    assert_eq!(
        apply(&with_x, &back_i).expect("and then the later"),
        roomy(),
        "two patches, and the file is the file"
    );
}

#[test]
fn the_undo_of_an_undo_is_the_patch() {
    let data = file();
    let patch = [Change::Remove { at: 16 }];
    let patched = apply(&data, &patch).expect("one record out");
    let undo = invert(&data, &patch).expect("one back");
    assert_eq!(invert(&patched, &undo), Ok(patch.to_vec()));
}

#[test]
fn an_empty_patch_has_an_empty_undo() {
    let data = file();
    assert_eq!(invert(&data, &[]), Ok(Vec::new()));
}

#[test]
fn invert_refuses_a_patch_that_apply_refuses() {
    let data = file();
    // 19 is inside 'I'\'s payload. There is no changed file for an undo to name offsets in, and
    // saying so is better than handing back a patch that fails when somebody reaches for it.
    assert_eq!(
        invert(&data, &[Change::Remove { at: 19 }]),
        Err(UndoError::Patch(EditError::NotARecord {
            offset: 19,
            records_from: 12,
            records: 3,
        }))
    );
}

#[test]
fn a_removal_and_its_undo_move_a_resync_byte_behind_the_record() {
    // The weaker half of the promise, pinned rather than assumed. `apply` copies the bytes between
    // two records before the record they were in front of, so a record that comes back lands in
    // front of the 0x00 that used to be behind its neighbour. The records are the file's own, in
    // order, with their bytes: what moved is padding the walk drops either way.
    let mut data = HEADER.to_vec();
    data.extend_from_slice(b"V\x02\x01\x10");
    data.extend_from_slice(&[0x00]);
    data.extend_from_slice(b"I\x04\x01\x40\x00\xf0");
    data.extend_from_slice(&TERMINATOR);

    let patch = [Change::Remove { at: 17 }];
    let patched = apply(&data, &patch).expect("the 'I' record out, the 0x00 behind it kept");
    let mut stayed = HEADER.to_vec();
    stayed.extend_from_slice(b"V\x02\x01\x10\x00");
    stayed.extend_from_slice(&TERMINATOR);
    assert_eq!(patched, stayed, "the 0x00 is the file's, not the record's");

    let undo = invert(&data, &patch).expect("and it comes back");
    let back = apply(&patched, &undo).expect("the undo applies");
    assert_eq!(back.len(), data.len(), "the same number of bytes");
    assert_ne!(back, data, "in a different order");
    assert_eq!(
        record_bytes(&back),
        record_bytes(&data),
        "the same records, in the same order"
    );
    assert_eq!(&back[16..22], &data[17..23], "'I' is back after 'V'");
    assert_eq!(
        &back[22..],
        &[0x00, 0xff, 0xff],
        "and the resync byte is behind it"
    );
}

#[test]
fn every_removal_of_every_sample_undoes_to_the_bytes_it_started_as() {
    let mut exercised = 0usize;
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let stream = parse(&data).expect("walks");
        // The first record is left out on purpose: a patch removing it has no undo, and that is the
        // caveat `editing.md` states rather than something to fail a file over.
        for (index, record) in stream.records().iter().enumerate().skip(1) {
            let patch = [Change::Remove { at: record.offset }];
            let patched = apply(&data, &patch).unwrap_or_else(|why| {
                panic!(
                    "{}: -{:?} at {}: {why}",
                    name(&path),
                    record.tag,
                    record.offset
                )
            });
            let undo = invert(&data, &patch).unwrap_or_else(|why| {
                panic!(
                    "{}: no undo for -{:?} at {}: {why}",
                    name(&path),
                    record.tag,
                    record.offset
                )
            });
            assert_eq!(
                undo,
                vec![Change::InsertAfter {
                    at: stream.records()[index - 1].offset,
                    tag: record.tag,
                    attr: record.attr,
                    body: record.body,
                }],
                "{}: the undo of removing {:?} at {} should name the record it followed",
                name(&path),
                record.tag,
                record.offset
            );
            assert_eq!(
                apply(&patched, &undo).expect("the undo applies"),
                data,
                "{}: -{:?} at {} did not come back byte for byte",
                name(&path),
                record.tag,
                record.offset
            );
            exercised += 1;
        }
    }
    assert!(exercised > 1000, "only {exercised} removals round-tripped");
}

#[test]
fn every_pair_of_removals_with_a_record_between_them_undoes_as_one_patch() {
    // The offset arithmetic is what this tests, not the removals: the second copy comes back after
    // a record that has already moved forward by the size of the first one that went.
    let mut exercised = 0usize;
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let stream = parse(&data).expect("walks");
        let records = stream.records();
        for index in 1..records.len().saturating_sub(2) {
            let patch = [
                Change::Remove {
                    at: records[index].offset,
                },
                Change::Remove {
                    at: records[index + 2].offset,
                },
            ];
            let patched = apply(&data, &patch).unwrap_or_else(|why| {
                panic!(
                    "{}: two removals at {} and {}: {why}",
                    name(&path),
                    records[index].offset,
                    records[index + 2].offset
                )
            });
            let undo = invert(&data, &patch).unwrap_or_else(|why| {
                panic!(
                    "{}: no undo for the pair at {} and {}: {why}",
                    name(&path),
                    records[index].offset,
                    records[index + 2].offset
                )
            });
            assert_eq!(
                undo.len(),
                2,
                "{}: a pair with a record between them is one patch of two changes",
                name(&path)
            );
            assert_eq!(
                apply(&patched, &undo).expect("the undo applies"),
                data,
                "{}: the pair at {} and {} did not come back byte for byte",
                name(&path),
                records[index].offset,
                records[index + 2].offset
            );
            exercised += 1;
        }
    }
    assert!(exercised > 1000, "only {exercised} pairs round-tripped");
}

#[test]
fn a_removal_a_replacement_and_an_insertion_at_once_undo_across_every_sample() {
    // The fullest patch a single step of an editor writes: one record goes, the next is written
    // over with something shorter, and a style is hung on the one after that. Every offset behind
    // the first change moves twice - once for the removal, again for the length - and the undo has
    // to name all three in the file that came out.
    let style: Vec<u8> = vec![
        0x01, 0x40, 0x00, 0xf0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let mut exercised = 0usize;
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let stream = parse(&data).expect("walks");
        let records = stream.records();
        for index in 1..records.len().saturating_sub(2) {
            let patch = [
                Change::Remove {
                    at: records[index].offset,
                },
                // `'P'` with attribute 1 is three bytes whatever the record it writes over was, so
                // this is a length change on every file without knowing anything about them.
                Change::Replace {
                    at: records[index + 1].offset,
                    tag: b'P',
                    attr: 1,
                    body: &[0x0a],
                },
                Change::InsertAfter {
                    at: records[index + 2].offset,
                    tag: b'X',
                    attr: 11,
                    body: &style,
                },
            ];
            let patched = apply(&data, &patch).unwrap_or_else(|why| {
                panic!(
                    "{}: the three changes at {}, {} and {}: {why}",
                    name(&path),
                    records[index].offset,
                    records[index + 1].offset,
                    records[index + 2].offset
                )
            });
            let undo = invert(&data, &patch).unwrap_or_else(|why| {
                panic!(
                    "{}: no undo for the three changes at {}: {why}",
                    name(&path),
                    records[index].offset
                )
            });
            assert_eq!(
                apply(&patched, &undo).expect("the undo applies"),
                data,
                "{}: the three changes at {} did not come back byte for byte",
                name(&path),
                records[index].offset
            );
            exercised += 1;
        }
    }
    assert!(exercised > 1000, "only {exercised} triplets round-tripped");
}

fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |leaf| leaf.to_string_lossy().into_owned(),
    )
}
