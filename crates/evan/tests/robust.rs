// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! A hostile byte stream must never panic the core.
//!
//! `cargo fuzz` is the right tool for this and works on a nightly toolchain; this
//! test exists so the same property is checked by plain `cargo test` on stable, in
//! the same run as everything else, with no registry to fetch. It mutates real
//! bytes deterministically - a fixed-seed xorshift, so a failure reproduces - and
//! asserts three things on every mutant:
//!
//! * parsing returns `Ok` or `Err`, never a panic;
//! * when it returns `Ok`, the records still tile without gaps, and each record's
//!   `body` is a slice of the buffer it came from;
//! * `iter_records` survives being entered at an arbitrary offset, which is what a
//!   nested `.eva` inside a `'b'` record does.

use std::fs;
use std::path::{Path, PathBuf};

use evan_format::{iter_records, parse};

/// Deterministic, dependency-free, and enough: the property under test is
/// "no panic", not "no bug", and a fixed seed makes any failure reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, limit: usize) -> usize {
        if limit == 0 {
            return 0;
        }
        usize::try_from(self.next() % u64::try_from(limit).expect("limit fits")).unwrap_or(0)
    }
}

fn samples() -> Vec<Vec<u8>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research/samples");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|e| e == "eva"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let mut data: Vec<Vec<u8>> = files
        .iter()
        .filter(|path| fs::metadata(path).is_ok_and(|m| m.len() < 8192))
        .filter_map(|path| fs::read(path).ok())
        .collect();
    // A file of our own, so a fresh clone without the corpus still mutates
    // something that exercises the length table rather than nothing.
    data.push(synthetic());
    data
}

fn synthetic() -> Vec<u8> {
    let mut out = b"#\x0aEVA-Sharp ".to_vec();
    out.extend_from_slice(&[b'V', 2, 0x01, 0x10]);
    out.extend_from_slice(&[b'X', 11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&[b'L', 1, 0, 0, 0x40, 0, 0x20, 0, 0]);
    out.extend_from_slice(&[
        b'b', 0, 0xff, 0xff, b'N', 0, 0, 0, 0, 4, b'p', b'n', b'g', 0,
    ]);
    out.extend_from_slice(&[b'P', 1, 100]);
    out.extend_from_slice(&[0x00, 0x00]);
    out.extend_from_slice(&[0xff, 0x00]);
    out
}

fn mutate(data: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut out = data.to_vec();
    if out.is_empty() {
        return out;
    }
    match rng.below(5) {
        0 => {
            let at = rng.below(out.len());
            out[at] = rng.below(256) as u8;
        }
        1 => {
            // Truncation: the single most common real defect in the archive's
            // samples, and the case `-2` exists for.
            out.truncate(rng.below(out.len()));
        }
        2 => {
            let at = rng.below(out.len());
            out.insert(at, rng.below(256) as u8);
        }
        3 => {
            // Padding and zero runs, which is what the resynchronisation path was
            // written for.
            let at = rng.below(out.len());
            out.splice(at..at, [0x00u8; 4]);
        }
        _ if out.len() >= 4 => {
            // A gigantic embedded length: an allocator trap, not a format question.
            // The plug-in would ask ReadFile for 4 GiB; a reader must refuse first.
            let at = rng.below(out.len() - 4);
            out[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        }
        _ => out[0] = 0,
    }
    out
}

#[test]
fn no_mutation_of_a_real_file_panics() {
    let mut rng = Rng(0x5eed_2026_1214);
    let files = samples();
    let mut ok = 0;
    let mut err = 0;
    for original in &files {
        for _ in 0..2_000 {
            let data = mutate(original, &mut rng);
            let outcome = std::panic::catch_unwind(|| match parse(&data) {
                Ok(stream) => {
                    // Whatever it accepted has to be internally consistent, or a
                    // later stage would trust a slice the buffer does not contain.
                    for record in stream.records() {
                        assert!(record.offset + 2 + record.body.len() <= data.len());
                    }
                    for pair in stream.records().windows(2) {
                        // The only legitimate gap is the resynchronisation path:
                        // `dispatcher:77-88` drops a 0x00 byte and realigns, so a
                        // gap may only contain bytes the walk reported as dropped.
                        assert!(pair[0].end() <= pair[1].offset, "records overlap");
                        for offset in &data[pair[0].end()..pair[1].offset] {
                            assert_eq!(*offset, 0, "gap without a 0x00 to skip");
                        }
                    }
                    "ok"
                }
                Err(error) => {
                    // The message must describe a file, not leak a panic.
                    assert!(!error.to_string().is_empty());
                    "err"
                }
            });
            match outcome.unwrap_or_else(|_| panic!("parse panicked on {} bytes", data.len())) {
                "ok" => ok += 1,
                _ => err += 1,
            }
        }
    }
    println!("{ok} mutants parsed, {err} rejected, none panicked");
    assert!(ok > 0, "nothing was accepted, so nothing was really tested");
    assert!(
        err > 0,
        "nothing was rejected, so the error paths are untested"
    );
}

#[test]
fn entering_the_walk_at_any_offset_never_panics() {
    let mut rng = Rng(0x1234_5678);
    for original in samples() {
        for _ in 0..200 {
            let data = original.clone();
            let offset = rng.below(data.len() + 8);
            if std::panic::catch_unwind(|| {
                let _ = iter_records(&data, offset);
            })
            .is_err()
            {
                panic!("iter_records panicked at offset 0x{offset:x}");
            }
        }
    }
}
