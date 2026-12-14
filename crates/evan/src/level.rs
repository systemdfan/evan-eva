// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The format level carried by the `'V'` record.
//!
//! A great deal of this format is the same bytes with different meanings: which
//! list a record fills, how an angle is scaled, whether a style byte is
//! re-packed. All of it is gated on one `i16` at `doc+0x16c`, which the `'V'`
//! record writes verbatim (`functions/0x10006110.c:863-867`).
//!
//! So the level is a type here instead of a `u16` compared in twelve places. Each
//! predicate below is one gate in the plug-in and cites the pseudocode that
//! motivated it, which makes "which behaviour applies to level `0x0101`?" a
//! question answerable from this file.
//!
//! The name is kept for the *stored* value. Samples use `0x0100`, `0x0101` and
//! `0x0110`; the gates are written against the same numbers the binary uses, so
//! the low values (`< 4`) look odd only because no file here is that old.

use core::fmt;

/// The `'V'` record's 16-bit format level, stored at `doc+0x16c`.
///
/// [`Level::is_supported`] applies the plug-in's own acceptance test; nothing else
/// here rejects a level, because rejecting a level the plug-in accepts would be a
/// worse bug than accepting one it does not understand.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Level(pub u16);

impl Level {
    /// Level 0 (`0x0100`), the oldest spelling seen in a real file.
    pub const ORIGIN: Self = Self(0x0100);
    /// `0x0101`, the level of the 1990s production files in the corpus.
    pub const ONE_ZERO_ONE: Self = Self(0x0101);
    /// `0x0110`, the level 9VAe writes.
    pub const NINE_VAE: Self = Self(0x0110);

    /// Whether this level could be loaded at all.
    ///
    /// `'V'` stores the value first and then rejects it when the high byte
    /// exceeds `0x100`, returning `-6` (`functions/0x10006110.c:863-867`). The
    /// check is `>` and not `>=`, so `0x0110` passes.
    #[must_use]
    pub fn is_supported(self) -> bool {
        self.0 & 0xff00 <= 0x0100
    }

    /// Whether `'t'` re-packs its bits instead of storing them.
    ///
    /// Below `0x90` the low bits of the attribute are moved into `struct+4`
    /// (bits 2, 3, 4 kept) and `0xe0` is forced when bit 0 or bit 4 is clear;
    /// from `0x90` the byte is stored as given
    /// (`functions/0x10006110.c:1002-1030`).
    #[must_use]
    pub fn repacks_line_style(self) -> bool {
        self.0 < 0x90
    }

    /// Integer angle units in a full turn.
    ///
    /// `FUN_100043f0` multiplies the stored `i32` by `2.1305288720024957e-06`
    /// below `0x91` and by `4.363323129861111e-06` from `0x91`
    /// (`functions/0x100043f0.c:17-21`). Those constants are radians: the first is
    /// `(pi / 180) / 8192`, so the unit is 1/8192 **of a degree** and a turn is
    /// `360 * 8192 = 2 949 120`; the second is `2 pi / 1 440 000`, so a turn is
    /// `1 440 000` - the `difc` note's "0.00025 degree".
    ///
    /// Kept as units per turn, so a backend converts with one division and the
    /// core never sees a float.
    #[must_use]
    pub fn angle_units_per_turn(self) -> u32 {
        if self.0 >= 0x91 {
            1_440_000
        } else {
            2_949_120
        }
    }

    /// Whether `'X'` overwrites the second colour's alpha with the first's.
    ///
    /// `FUN_100044d0` compares the level with `0x101` and below it copies byte 3
    /// over byte 7, and treats kind 3's byte 11 differently
    /// (`functions/0x100044d0.c:44`). This is the patch a byte-exact writer must
    /// *not* undo.
    #[must_use]
    pub fn patches_fill_alpha(self) -> bool {
        self.0 < 0x101
    }

    /// Whether the `'D'` command codes need the legacy remap before dispatch.
    ///
    /// Below level 1 `FUN_10008170` rewrites `8`, `9`, `10`, `11`, `12`, `13`,
    /// `14`, `16`, `17`, `18`, `20` into other codes
    /// (`functions/0x10008170.c:46-63`).
    #[must_use]
    pub fn remaps_command_codes(self) -> bool {
        self.0 < 1
    }

    /// Whether the `'D'` rectangle carries a `u16` at `payload[11]`.
    ///
    /// Above `0x8f` the codes `0x01`, `0x02`, `0x1f`, `0x23` read `p[11]` into
    /// `+0x21` (`functions/0x10008170.c:66-106`).
    #[must_use]
    pub fn reads_command_rect_u16(self) -> bool {
        self.0 > 0x8f
    }

    /// Whether `'R'` reads its two index fields in the modern order.
    ///
    /// The plug-in swaps them at level 2 (`functions/0x10006110.c:773-790`): from
    /// level 2 the attribute is the position the new object splices into the list
    /// and `p[0]` is the source object, below level 2 the two are reversed.
    ///
    /// The direction matters, and only one way round survives the corpus: with the
    /// source as `p[0]`, the 1101 `'R'` records of 1148 that carry `attr = 0` mean
    /// "splice at the head". With the source as the attribute, `FUN_100040d0` gets
    /// `param_3 = 0`, resolves no object and returns -1, so most of the corpus would
    /// build nothing at all. `difc` documents the reversed order.
    #[must_use]
    pub fn swaps_record_indices(self) -> bool {
        self.0 >= 2
    }

    /// Whether a `'v'` record is an old spelling of `'V'` rather than a page byte.
    ///
    /// Below level 2 `'v'` assigns the level itself; from level 2 it writes
    /// `page+0x55` (`functions/0x10006110.c:1050-1057`).
    #[must_use]
    pub fn old_level_record_sets_level(self) -> bool {
        self.0 < 2
    }

    /// Whether the per-frame legacy pass runs.
    ///
    /// The frame walker is gated on `level < 4` and walks chains that newer files
    /// leave empty (`functions/0x10011cd0.c:67`).
    #[must_use]
    pub fn runs_legacy_frame_pass(self) -> bool {
        self.0 < 4
    }

    /// Whether a newly created object gets the legacy flag in `H+0x24`.
    ///
    /// The allocator writes `level < 3` into every object it makes, so on an old file
    /// the byte is not something a record decided - `'z`' can still set it later, but
    /// nothing can clear it again (`functions/0x10003b50.c:40`).
    #[must_use]
    pub fn marks_objects_legacy(self) -> bool {
        self.0 < 3
    }

    /// Whether `'T'`'s text box fields mean what the modern spelling means.
    ///
    /// From level 3 the plug-in reads the box differently
    /// (`functions/0x10006110.c:607-615` region; see `docs/STATUS.md` item 5,
    /// which flags the surrounding registers as unresolved).
    #[must_use]
    pub fn text_box_is_modern(self) -> bool {
        self.0 > 3
    }

    /// Whether an `'A'` cast's four corners are computed from its three angles.
    ///
    /// Only below `0x92`: the whole `fcos`/`fsin` block is inside one
    /// `level < 0x92` test (`functions/0x10004670.c:80-110`). From `0x92` the
    /// plug-in leaves the corners alone and a caller that wants them has to
    /// supply them, which is what [`crate::scene::Object::cast_corners`] and
    /// [`crate::scene::Needs::CastCorners`] are for - and the arithmetic is in
    /// `long double`, so this crate does not reproduce it either way.
    ///
    /// Every corpus file is at `0x100` or above, so on the files that exist today
    /// this is `false` and no cast has computed corners.
    #[must_use]
    pub fn computes_cast_corners(self) -> bool {
        self.0 < 0x92
    }
}

impl fmt::Display for Level {
    /// Written in hex, because the format only ever speaks of it in hex.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:04x}", self.0)
    }
}

impl fmt::Debug for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Level(0x{:04x})", self.0)
    }
}

impl From<u16> for Level {
    fn from(value: u16) -> Self {
        Self(value)
    }
}
