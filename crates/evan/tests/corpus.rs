// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! Checks the walk against the Python oracle's fingerprints, and against reality.
//!
//! `crates/evan/tests/golden/framing.tsv` is generated from `src/eva/reader.py` by
//! `python tools/framing_golden.py`, so this test is the differential check between
//! the two implementations rather than the same code asserting about itself twice.
//!
//! The real `.eva` files are not in git - they are other people's artwork - so a
//! row whose sample is absent is skipped, and the four synthetic `difc-*.eva` files
//! that *are* committed guarantee that some real bytes are always exercised. A file
//! found on disk without a row fails the test, because that is what a stale golden
//! looks like.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use evan_format::{parse, Status};

const GOLDEN: &str = include_str!("golden/framing.tsv");

/// The corpus, which `research/samples/README.md` explains how to rebuild.
fn samples_dir() -> PathBuf {
    // `..` in a path is fine for the filesystem, and `Path::normalize` is unstable.
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research/samples")
}

/// One row of the golden table.
#[derive(Debug, PartialEq, Eq)]
struct Expected {
    name: String,
    size: usize,
    header: Vec<u8>,
    status: Status,
    records: usize,
    resyncs: usize,
    consumed: usize,
    tags: BTreeMap<u8, usize>,
}

fn rows() -> Vec<Expected> {
    GOLDEN
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter(|line| !line.starts_with("name\t"))
        .map(|line| {
            let mut fields = line.split('\t');
            let name = fields.next().expect("name").to_owned();
            let size = fields.next().expect("size").parse().expect("size");
            let header = decode_hex(fields.next().expect("header"));
            let status = match fields.next().expect("status") {
                "end" => Status::End,
                "unterminated" => Status::Unterminated,
                other => panic!("unknown status {other:?} in the golden table"),
            };
            let records = fields.next().expect("records").parse().expect("records");
            let resyncs = fields.next().expect("resyncs").parse().expect("resyncs");
            let consumed = fields.next().expect("consumed").parse().expect("consumed");
            let tags = fields
                .next()
                .expect("tags")
                .split(',')
                .map(|pair| {
                    let (tag, count) = pair.split_once(':').expect("tag:count");
                    (
                        u8::from_str_radix(tag, 16).expect("tag byte"),
                        count.parse().expect("count"),
                    )
                })
                .collect();
            Expected {
                name,
                size,
                header,
                status,
                records,
                resyncs,
                consumed,
                tags,
            }
        })
        .collect()
}

fn decode_hex(text: &str) -> Vec<u8> {
    assert!(text.len() % 2 == 0, "odd hex string {text:?}");
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).expect("ascii"), 16).expect("hex byte")
        })
        .collect()
}

/// Every `.eva` in the corpus directory, sorted so a failure reads the same twice.
fn present() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = match fs::read_dir(samples_dir()) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "eva"))
            .collect(),
        Err(_) => Vec::new(),
    };
    paths.sort();
    paths
}

fn histogram(stream: &evan_format::Stream<'_>) -> BTreeMap<u8, usize> {
    let mut counts = BTreeMap::new();
    for record in stream.records() {
        *counts.entry(record.tag).or_insert(0) += 1;
    }
    counts
}

#[test]
fn corpus_matches_the_python_oracle() {
    let expected = rows();
    let found = present();
    let mut checked = 0;
    let mut absent = Vec::new();

    for want in &expected {
        let hit = found
            .iter()
            .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(want.name.as_str()));
        let Some(path) = hit else {
            absent.push(want.name.clone());
            continue;
        };
        let data = fs::read(path).expect("readable");
        let what = want.name.clone();
        let stream = parse(&data).unwrap_or_else(|error| panic!("{what}: {error}"));
        assert_eq!(stream.header.name, want.header.as_slice(), "{what}: header");
        assert_eq!(stream.header.size, want.header.len(), "{what}: header size");
        assert_eq!(data.len(), want.size, "{what}: file size");
        assert_eq!(stream.status(), want.status, "{what}: status");
        assert_eq!(stream.records().len(), want.records, "{what}: record count");
        assert_eq!(stream.resyncs().len(), want.resyncs, "{what}: resync count");
        assert_eq!(stream.end(), want.consumed, "{what}: consumed");
        assert_eq!(histogram(&stream), want.tags, "{what}: tag histogram");
        checked += 1;
    }

    let known: Vec<&str> = expected.iter().map(|row| row.name.as_str()).collect();
    let unrecorded: Vec<String> = found
        .iter()
        .filter(|p| {
            !p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| known.contains(&name))
        })
        .map(|p| p.file_name().expect("name").to_string_lossy().into_owned())
        .collect();
    assert!(
        unrecorded.is_empty(),
        "samples with no golden row: {unrecorded:?}\n\
         run `python tools/framing_golden.py`"
    );

    println!(
        "{checked} of {} sample(s) checked against the goldens, {} not on this machine",
        expected.len(),
        absent.len()
    );
    assert!(
        checked > 0,
        "no sample to check: the goldens name none that exists"
    );
}

#[test]
fn records_tile_the_file_with_no_gap_or_overlap() {
    // The plug-in never seeks: one record starts exactly where the previous read
    // ended (`driver:52`, `dispatcher:110`). The one exception is the
    // resynchronisation path, which skips a 0x00 byte - so the walk is checked by
    // rebuilding the file from its parts, gaps and all.
    let mut checked = 0;
    for path in present() {
        let data = fs::read(&path).expect("readable");
        let what = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        let stream = parse(&data).unwrap_or_else(|error| panic!("{what}: {error}"));
        let records = stream.records();
        assert!(!records.is_empty(), "{what}: no records");
        assert_eq!(
            records[0].offset,
            stream.header.first_record_offset(),
            "{what}: the first record"
        );
        for offset in stream.resyncs() {
            assert_eq!(data[*offset], 0, "{what}: a resync byte that is not 0x00");
        }
        for pair in records.windows(2) {
            assert!(
                pair[0].end() <= pair[1].offset,
                "{what}: {} at 0x{:x} overlaps the next record",
                pair[0].tag as char,
                pair[0].offset
            );
            for skipped in &data[pair[0].end()..pair[1].offset] {
                assert_eq!(*skipped, 0, "{what}: a gap that is not a resync");
            }
        }
        assert_eq!(stream.status(), Status::End, "{what}: terminator");

        // Rebuild the whole file from what the walk produced, byte for byte.
        let mut rebuilt = data[..stream.header.first_record_offset()].to_vec();
        let mut cursor = stream.header.first_record_offset();
        for record in records {
            rebuilt.extend_from_slice(&data[cursor..record.end()]);
            cursor = record.end();
        }
        rebuilt.extend_from_slice(&data[cursor..stream.end()]);
        rebuilt.extend_from_slice(&data[stream.end()..]);
        assert_eq!(rebuilt, data, "{what}: framing is not byte-exact");
        checked += 1;
    }
    println!("{checked} sample(s) tiled and re-serialised byte-exactly");
    assert!(checked > 0, "no sample on disk to tile");
}
