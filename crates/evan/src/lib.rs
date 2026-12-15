// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! `evan` reads, explains, writes and evaluates **EVA** - Extended Vector
//! Animation, the vector animation format Sharp shipped with its Zaurus PDAs in
//! the late 1990s.
//!
//! > EVA / Extended Vector Animation is a format introduced by Sharp; this
//! > project is an independent implementation and is not affiliated with or
//! > endorsed with Sharp.
//!
//! The format was reconstructed from `npeva32.dll` Ver. 2.81, the 32-bit NPAPI
//! plug-in that played `.eva` files; the repository's `docs/` holds the
//! reconstruction and every claim in this crate cites the line of Ghidra
//! pseudocode it came from. The rules themselves live in [`framing`] and [`level`].
//!
//! ## What this crate is
//!
//! Six pure functions, in this order of maturity:
//!
//! | | | |
//! |---|---|---|
//! | [`parse`] | `&[u8] -> Stream` | framing: the `LENGTH` table, the `0x00` resync, the `0xff` terminator, `'b'` inline resources |
//! | [`Builder::finish`] | `Stream -> Scene` | typed records, the six object lists, style inheritance |
//! | [`plan::frame_at`] | `(&Scene, i32) -> FramePlan` | a display list for one moment, plus the [`plan::PlayerEvent`]s a host must act on |
//! | `write` | `&Scene -> Vec<u8>` | byte-exact re-serialisation |
//! | [`apply`] | `(&[u8], &[Change]) -> Vec<u8>` | the same file with records spliced in, over, or out, checked by walking the result |
//! | [`invert`] | `(&[u8], &[Change]) -> Vec<Change>` | the patch that takes that file back, in the offsets the changed file counts |
//!
//! [`plan::frame_at`]: plan::frame_at
//! [`PlayerEvent`]: plan::PlayerEvent
//! [`apply`]: edit::apply
//! [`invert`]: edit::invert
//! [`Change`]: edit::Change
//!
//! The point of the split is that nothing here has an effect. A record that makes
//! the plug-in jump pages, play a sound through MCI or change the zoom becomes a
//! value in a list, so the parts of the format whose *meaning* was never confirmed
//! by a rendered frame are still testable as data.
//!
//! ## Deliberate constraints
//!
//! * **`no_std` + `alloc`.** No files, no clock, no threads, no paths. The crate
//!   builds for `wasm32-unknown-unknown` with no dependencies at all.
//! * **Integers only.** Coordinates are `i32` sixteenths of a pixel, angles are
//!   integers whose unit depends on [`Level`], durations are centiseconds. The
//!   plug-in interpolated with `(a + 1 + b) / 2`, which rounds half *up*; float
//!   would silently disagree with the original, so `f32` belongs to a render
//!   backend and never to the core.
//! * **Shift-JIS stays bytes.** Text records hand out `&[u8]`. Decoding cp932 is
//!   the renderer's business - and a byte-exact writer must not lose the original
//!   bytes either.
//! * **Unknown is preserved, not dropped.** Anything the model does not know is
//!   carried as raw bytes, which is what makes round-tripping possible at all.
//!
//! ## Reading order
//!
//! [`Error`] lists what can go wrong, [`framing`] explains the byte layout,
//! [`Stream`] is where a file arrives, and [`Body`] is what the bytes inside a
//! record mean. [`edit`] is the way back out that does not rewrite the file, and
//! [`edit::spec`] is the same patch as text. The corpus check in `tests/corpus.rs`,
//! the typed round-trip in `tests/typed.rs` and the three sweeps in `tests/edit.rs`
//! are the executable summary of what "correct" means here.

#![no_std]

extern crate alloc;

pub mod body;
pub mod builder;
pub mod edit;
pub mod error;
pub mod framing;
pub mod level;
pub mod plan;
pub mod scene;
pub mod write;

pub use body::Body;
pub use builder::Builder;
pub use edit::{apply, invert, record_at, Change, EditError, UndoError};
pub use error::Error;
pub use framing::{
    fixed_payload_length, iter_records, parse, parse_header, payload_length, Header, Record,
    Status, Stream, Walk, EMBEDDED_MAGIC, LOWERCASE, MAGIC, TAG_BINARY, TAG_END, TAG_RESYNC,
    TAG_VERSION,
};
pub use level::Level;
pub use scene::{
    Defaults, Kind, List, Needs, Object, Page, PageSize, Policy, Resource, Scene, COORD_LIMIT,
};
pub use write::{encode_stream, Writer, TERMINATOR};
