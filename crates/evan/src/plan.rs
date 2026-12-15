// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The frame layer: a scene at one moment, as data a host can draw.
//!
//! This is the third of the core's four pure functions, `(&Scene, moment) ->
//! FramePlan`, and like the other three it has no effect. What the plug-in does
//! to a device becomes an [`Item`] list, and what it does to the *host* becomes a
//! [`PlayerEvent`].
//!
//! # A frame is a container node
//!
//! The show - the struct the reader was handed - owns a chain of nodes, forward-linked
//! at `+4` with a back-pointer at `+8`, and each call reads its records into that
//! chain's **tail**: [`crate::scene::Page`] explains how a page becomes a call, and
//! `functions/0x1000eaf0.c:18-28` is the walk that finds the tail. The dispatcher
//! attaches every object a record creates to that node, so the node is both the
//! container the records write and the thing the draw path walks. A node *is* a frame.
//!
//! The nodes are made by `'P`', in a sequence with one exception that decides what a
//! whole file means (`functions/0x10004d50.c:141-161`):
//!
//! ```text
//! if (container->number == 0)  node = container;                  // re-used
//! else                         node = alloc();  splice after the container
//! node->duration = doc.duration_of_the_'P'_just_read;             // +0x1c
//! node->number   = container->number + 1;                         // +0x18
//! ```
//!
//! The host's own node starts at number 0, so the file's very first `'P'` stamps its
//! duration onto *that* node instead of allocating a second one - and the next call's
//! container is still the same tail, so page 1's objects land on it too. Every `'P'`
//! from the second one on allocates. With pages numbered as [`crate::scene::Scene`]
//! numbers them, that gives
//!
//! ```text
//! frame j  =  the objects page j + 1 created, plus page 0's on frame 0
//! hold j   =  the duration page j carried, which is the 'P that made this node
//! frames   =  the number of 'P records  =  pages - 1
//! ```
//!
//! so each node carries the duration of the page that filled its predecessor and the
//! drawings of the page that followed it. The corpus fits: `tools/page_stats.py` shows
//! no sample creates an object on its first page, and the trailing page - which no
//! `'P`' closes, and which the plug-in still reads - is where 9VAe puts its second
//! frame's drawings.
//!
//! The last frame is not special. Below level 4 the evaluator zeroes the last node's
//! duration (`functions/0x100050a0.c:69-72`, where `FUN_1000f210` is just `node->next`
//! at `functions/0x1000f210.c:21-23`), but no file in the corpus is below level 4 -
//! all fourteen are `0x0100`, `0x0101` or `0x0110` - so a file's last page really is
//! held for its own duration.
//!
//! # What is on a frame, and in what order
//!
//! A node has two lists: `+0x0c`, the draw list, and `+0x10`, the side list. The
//! evaluator moves kinds 7, 9, `0x0c` and `0x0f` out of the draw list at *every* level
//! (`functions/0x100050a0.c:798-831`), and both lists are appended to in creation
//! order, so each keeps the order the file wrote, which is the draw order. A
//! placeholder (kind 5) changes lists according to the kind its key-frame pair
//! resolved to, not its own (`functions/0x100050a0.c:802-805`), which is why
//! [`plan_with`] resolves the pair before it classifies anything.
//!
//! The draw path walks the draw list and then, only in animated mode, the side list
//! (`functions/0x100162b0.c:55-114` and `:116-165`), stepping through both on the same
//! `H+0x14` link. Animated mode means the draw mode's low byte is 6: everywhere else
//! the object is drawn exactly as stored, with a pair block faked up around it
//! (`functions/0x100162b0.c:69-77`), no key-frame walk and no visibility test. This
//! layer models the animated case, because that is the case a player is in; a still
//! render is the same list with [`Weights::first`] and `later` ignored.
//!
//! # Why some objects are not drawn at all
//!
//! In animated mode the walk skips an object whose header byte `H+0x24` is non-zero
//! (`functions/0x100162b0.c:59`, and the same test on the side list at `:118`). Three
//! things write that byte:
//!
//! * the allocator stores `level < 3` into every new object
//!   (`functions/0x10003b50.c:40`), which is 0 for every level a real file uses;
//! * `'z`' sets it for the current object (`functions/0x10006110.c:1058-1061`);
//! * and below level 4 the evaluator *overwrites* it for every object of every node:
//!   it becomes 1 exactly when the object has a key-frame partner on the previous
//!   frame and none on the next, and 0 in both of the other cases
//!   (`functions/0x100050a0.c:77-89`, with the two partner tests at
//!   `functions/0x1000ebe0.c:21-38` and `functions/0x1000ec30.c:21-38`).
//!
//! That last rule is the interesting one: the object it hides is the *last* key frame
//! of a chain, which exists only to be blended toward - the object before it is drawn,
//! interpolated toward the hidden one. Recomputed here rather than read from the scene,
//! because the byte a file could have set is not what the draw path sees on an old
//! file. On the corpus neither rule fires: no file is below level 4 and none carries a
//! `'z`' record (`python tools/tag_stats.py` lists no `0x7a` in the corpus), so every object
//! of every sample is drawn.
//!
//! # How far into a frame the picture is
//!
//! One integer separates a [`FramePlan`] from a still render: how far the playhead is
//! into the frame it is drawing. The plug-in takes it as an argument - `FUN_100162b0`'s
//! `param_5`, which it both seeds into the pair block (`block[3] = param_5`,
//! `block[4] = 256 - param_5` at `functions/0x100162b0.c:50-51`: `local_60` and
//! `local_5c` are the block's third and fourth words, the block starting three words
//! earlier at `local_6c`) and hands to the pair walk as its addend (`:60`). That is the
//! whole of the clock's involvement, and everything the number is *used* for is
//! recovered:
//!
//! * [`Weights::between`] is the pair formula at `functions/0x100101c0.c:100-108`. Its
//!   first term looks like pointer arithmetic - `earlier_node * 0xffffff` - but the
//!   nodes' first word is not a link: `FUN_1000fac0` stamps each node's start time there
//!   (`functions/0x1000fac0.c:80`), so the expression is arithmetic on centiseconds, and
//!   because `0xffffff` is `2^24 - 1` and the product is taken in a 32-bit `int`, the
//!   term is congruent to `-256 * earlier_start` once the `* 0x100` lands. The formula is
//!   therefore `(named_start + offset - earlier_start) * 256 / (later_start -
//!   earlier_start)`, which is what [`Weights::linear`] computes with both start times at
//!   zero. [`Weights::between`] keeps the plug-in's own wrapping form anyway, because two
//!   of its consequences are not the obvious ones: nothing clamps the numerator, and the
//!   division reads the *wrapped* numerator as unsigned. An offset that puts it below zero
//!   therefore does not give a negative weight but a quotient out of a number near 2^32,
//!   and it is the reinterpreted bits of that quotient the clamp sees - 256 for a frame
//!   spanning more than two centiseconds, 0 when the quotient's top bit happens to be set.
//! * [`Weights::blend`] is `FUN_1000b300` line for line, including the truncating
//!   `/ 256` - the plug-in's frame blend falls back to the drawn side at an exact
//!   midpoint, which is the opposite of the round-half-up `(a + 1 + b) / 2` the
//!   builder uses for a derived point - and the clamp to +/-32000
//!   (`functions/0x1000b300.c:33-63`).
//!   Its first point argument is `block[1]`'s and its second `block[2]`'s
//!   (`functions/0x100124e0.c:38-39`, `:68`), and the first is multiplied by `block[4]`
//!   (`functions/0x1000b300.c:40`) - which is why `[3]` is "the later weight" here.
//! * A `'Q`' motion graph can overwrite the weight before it is used, by a table lookup
//!   ([`Weights::remapped`]).
//! * The kind-`0x0e` renderer reads the weight itself, as the fraction of a frame the
//!   cast has slid through (`functions/0x10011cd0.c:200-208`).
//!
//! What is *not* recovered is where the number comes from: the `SetTimer` interval that
//! drives the playhead is a stub in the dump and the speed factor at `doc+0x12ae` has no
//! readable reader (`docs/STATUS.md`, open question 2). So [`plan_with`] takes it. Note
//! that a caller passing zero is not "half way" but "at the earlier key frame", and that
//! the seed itself cannot matter for any object that is not a real pair: every flag but
//! [`PairFlag::Pair`] puts the *same* object in both slots, and blending an object with
//! itself returns it unchanged whatever the weights (`functions/0x1000b300.c:36-38`).
//!
//! # The pair block
//!
//! [`FUN_100101c0`] is the whole of the plug-in's interpolation state, and it is worth
//! reading as a table because everything else in this module follows from it:
//!
//! | slot | written | holds |
//! |---|---|---|
//! | `[0]` | `:139` | the object the walk named |
//! | `[1]` | `:39`, `:87-95`, `:105` | the object the switch draws, weighted by `[4]` |
//! | `[2]` | `:38`, `:87-94`, `:107` | the object blended toward, weighted by `[3]` |
//! | `[3]` | `:90`, `:108`, `:135`, `:150` | the later weight, clamped to `0..=256` |
//! | `[4]` | `:151` | `256 - [3]` |
//!
//! It walks the key-frame chain backwards through `H+0x0c` expecting one frame per
//! step and forwards through `H+0x08` expecting one frame per step
//! (`:50-75`), stepping *through* placeholders in both directions, and it returns the
//! flag byte [`PairFlag`] holds: 1 for "earlier only", 2 for "later only", 3 for a real
//! pair with a computed weight, and 0 only for a placeholder whose chain ran out - which
//! is the one case that leaves the caller's seeded weight alone, and also the one case
//! whose object no [`Role`] draws. Two sides of different kinds are not a pair: the
//! plug-in falls back to the earlier one (`:99`).
//!
//! A `'Q`' graph can replace the weight with one read out of a 257-entry table. The
//! table is built at read time from each node's own `'Q`' objects
//! (`functions/0x1000fac0.c:139-155` calling `FUN_1000d130`, which resamples the graph's
//! point list with every point forced to a curve point and keys the result on the
//! object's motion record, `functions/0x1000d130.c:26-51`), and looked up by matching
//! that record against the drawn object's (`functions/0x1000e760.c:64-92`, reached from
//! the draw path because the draw path passes `param_4 = 1`). Which objects share a
//! record is decided by `H+0x25`: the first object of the file with a number there claims
//! one, and every later object of the same number joins it and loses its byte
//! (`functions/0x100050a0.c:742-778`) - plus, below level 4 only, a per-node counter that
//! hands each `'Q`' graph's record to the objects whose `H+0x22` matches it
//! (`functions/0x100050a0.c:593-601`). The private `record_groups` replays both selectors,
//! [`FramePlan::graphs`] is the answer, and [`Item::needs`] reports
//! [`Needs::MotionTable`] for an object whose weight a table would rewrite; the sampler
//! itself, whose own output buffer Ghidra leaves ambiguous
//! (`functions/0x1000d130.c:48-50`), is not reimplemented here.

use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use crate::body::{Colour, Point, Rect};
use crate::scene::{Needs, Object, Scene, KIND_PLACEHOLDER};

/// The divisor every blend weight is scaled by: the pair always adds up to 256
/// (`functions/0x100101c0.c:150-151`, `functions/0x100162b0.c:50-51`).
pub const WEIGHT_SCALE: i32 = 256;

/// How far the blend of two coordinates is clamped, both ways
/// (`functions/0x1000b300.c:43-45`, `:54-62`).
pub const BLEND_LIMIT: i16 = 32_000;

/// The duration a node that no `'P`' ever stamped keeps, which is what the plug-in's
/// node allocator leaves in `node+0x1c` (`functions/0x1000eba0.c:18-22`). A file with
/// no `'P`' record at all has exactly one frame, and this is how long it is held.
pub const DEFAULT_HOLD_CS: i32 = 100;

/// The two weights one moment applies to a key-frame pair.
///
/// The plug-in never stores a fraction: it keeps two integers that add up to
/// [`WEIGHT_SCALE`], in the two slots after the objects in its pair block - `[3]`
/// weighing the object blended toward and `[4]` the one drawn. That is what the
/// blend's own arithmetic says: it multiplies its first point by the block's `[4]`
/// and its second by the block's `[3]` (`functions/0x1000b300.c:40`), and its
/// callers pass `block[1]`'s struct as the first point and `block[2]`'s as the
/// second (`functions/0x100124e0.c:38-39`, `:68`). This keeps one and derives the
/// other, because the plug-in always writes both from the same subtraction
/// (`functions/0x100101c0.c:150-151`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Weights {
    toward: i32,
}

impl Weights {
    /// Weights from the second object's share, clamped to `0 ..= 256` the way the
    /// pair-block builder clamps it (`functions/0x100101c0.c:140-149`).
    #[must_use]
    pub const fn new(toward: i32) -> Self {
        Self {
            toward: if toward < 0 {
                0
            } else if toward > WEIGHT_SCALE {
                WEIGHT_SCALE
            } else {
                toward
            },
        }
    }

    /// Weights that ask for the drawn object alone, which is what the pair block holds
    /// whenever it found no real pair (`functions/0x100101c0.c:89-96`).
    #[must_use]
    pub const fn first() -> Self {
        Self { toward: 0 }
    }

    /// Weights that ask for the second object alone.
    #[must_use]
    pub const fn last() -> Self {
        Self {
            toward: WEIGHT_SCALE,
        }
    }

    /// The weight `FUN_100101c0` computes for a key-frame pair, kept in the plug-in's own
    /// 32-bit wrapping form (`functions/0x100101c0.c:100-108`):
    ///
    /// ```text
    /// span = later_start - earlier_start;  if (span < 1) span = 1;     // :101-104
    /// block[3] = (uint)((earlier_start * 0xffffff + named_start + offset) * 0x100) / span
    /// ```
    ///
    /// The three start times are nodes' first words - the running clock `FUN_1000fac0`
    /// stamps at `functions/0x1000fac0.c:80` - in centiseconds, `offset` is the caller's
    /// own count inside the frame (the same `param_5` that seeds the block,
    /// `functions/0x100162b0.c:60`), and `named_start` is the current frame's. See the
    /// module header for why the `* 0x00ffffff` term is really a subtraction.
    ///
    /// Two details of the line are load-bearing. The divisor is clamped to at least 1 but
    /// the numerator is not clamped at all, and the division is *unsigned* on the wrapped
    /// product - so a numerator below zero, which is an offset earlier than the earlier key
    /// frame, divides a number near 2^32 rather than a negative one. [`Weights::new`] then
    /// does the clamping the function's own tail does, on the bits the quotient came back
    /// in.
    #[must_use]
    pub fn between(earlier_start: i32, named_start: i32, offset: i32, span: i32) -> Self {
        // :101-104 clamps the divisor; nothing else clamps.
        Self::divided(earlier_start, named_start, offset, span.max(1)).unwrap_or(Self::first())
    }

    /// The same numerator over a divisor nothing has clamped, which is what the kind-`0x0e`
    /// branch of the pair builder uses (`functions/0x100101c0.c:120-135`). `None` marks a
    /// divisor of exactly 0: the plug-in's division at `:135` is unconditional, so that case
    /// is a fault rather than a value, and the caller keeps the weight the flag wrote. A
    /// *negative* divisor is not a fault: `:135` casts it to `unsigned int`, which turns it
    /// into a huge divisor and the weight into 0, and that is what this reproduces.
    fn divided(weighted_start: i32, named_start: i32, offset: i32, divisor: i32) -> Option<Self> {
        if divisor == 0 {
            return None;
        }
        let product = weighted_start
            .wrapping_mul(0x00ff_ffff)
            .wrapping_add(named_start)
            .wrapping_add(offset)
            .wrapping_mul(WEIGHT_SCALE);
        // :108 and :135, including the unsigned reading of both the wrapped product and the
        // divisor. A quotient that does not fit an `i32` reappears as a negative one,
        // exactly as the store to the block's `int` slot does, and `new` turns that into 0.
        Some(Self::new((product as u32).div_euclid(divisor as u32) as i32))
    }

    /// The straight-line weight for `offset` inside a span of `span`: [`Weights::between`]
    /// with both start times at zero, so the offset is already measured from the earlier
    /// key frame. This is what a caller that owns a clock but not a scene wants, and it is
    /// the arithmetic the plug-in itself writes for its offset accumulator
    /// (`functions/0x10015e10.c:79-84`).
    #[must_use]
    pub fn linear(offset: i32, span: i32) -> Self {
        Self::between(0, 0, offset, span)
    }

    /// The share of the object blended toward: the pair block's `[3]`.
    #[must_use]
    pub const fn toward(self) -> i32 {
        self.toward
    }

    /// The share of the object drawn: the pair block's `[4]`, always
    /// `256 - `[`Weights::toward`] (`functions/0x100101c0.c:151`).
    #[must_use]
    pub const fn drawn(self) -> i32 {
        WEIGHT_SCALE - self.toward
    }

    /// The weight a motion graph's table holds for this weight, which is what
    /// `FUN_1000e760` does with the pair block's third word once it has found a table to
    /// ask: it clamps the old weight, indexes the table, and rewrites both slots
    /// (`functions/0x1000e760.c:80-92`).
    ///
    /// A table is 257 entries, index 0 to 256 inclusive (`:81-88` reads `table[0]` for a
    /// weight below 1 and `table[weight]` otherwise). A caller with no table keeps the
    /// weights it came with, which is also what the plug-in does when the lookup finds
    /// nothing (`:71-73`, `:96`) - and what it hands back in that case is the *pair block
    /// itself* rather than the scratch copy, so the blend's two weight reads at `ctx+0x0c`
    /// and `ctx+0x10` are the block's `[3]` and `[4]` (`functions/0x1000b300.c:40`,
    /// `functions/0x100162b0.c:50-51`): outside a motion graph a caller's seeded weight is
    /// the weight that draws.
    #[must_use]
    pub fn remapped(self, table: &[i16]) -> Self {
        match table.get(usize::try_from(self.toward).unwrap_or(usize::MAX)) {
            Some(shared) => Self::new(i32::from(*shared)),
            None => self,
        }
    }

    /// Blends two stored coordinates, which is `functions/0x1000b300.c:33-63` line for
    /// line:
    ///
    /// ```text
    /// if (drawn == toward) return drawn;                // :36-38, and no clamp at all
    /// r = block[4] * drawn + block[3] * toward;         // :40
    /// r = (r + (r >> 31 & 0xff)) >> 8;                  // :41
    /// clamp to -32000 ..= 32000                         // :43-45, :54-62
    /// ```
    ///
    /// The `>> 31 & 0xff` is worth reading twice, because it is not a rounding
    /// convenience and it does not do what it looks like. It adds 255 to a *negative*
    /// product before an arithmetic shift, which pulls it back towards zero, so the
    /// expression as a whole is Rust's truncating `product / 256`: a product of 128 - a
    /// midpoint at half weight - gives 0, and so does -128. That is the opposite of the
    /// round-half-up `(a + 1 + b) / 2` `builder::mean` uses when it derives a point, so a
    /// backend that halves instead of truncating disagrees with the plug-in on half of all
    /// frames, and on the *drawn* side rather than evenly.
    #[must_use]
    pub fn blend(self, drawn: i16, toward: i16) -> i16 {
        if drawn == toward {
            return drawn;
        }
        let product = self.drawn() * i32::from(drawn) + self.toward() * i32::from(toward);
        // :41. The shift is arithmetic, so `>> 31` is -1 for a negative product and the
        // mask turns that into the 255 the plug-in adds.
        let rounded = (product + (product >> 31 & 0xff)) >> 8;
        rounded.clamp(-i32::from(BLEND_LIMIT), i32::from(BLEND_LIMIT)) as i16
    }

    /// Blends a point.
    ///
    /// The point's flag byte is not blended: when both sides exist the plug-in keeps the
    /// *drawn* one's (`functions/0x1000b300.c:98-100`) and [`Item::point_flag`] reads it
    /// back; when one side is missing it copies the other's whole record, flag included
    /// (`:23-32`).
    #[must_use]
    pub fn blend_point(self, drawn: Point, toward: Point) -> Point {
        Point {
            x: self.blend(drawn.x, toward.x),
            y: self.blend(drawn.y, toward.y),
        }
    }

    /// Blends a colour reference, four bytes as the file has them.
    ///
    /// `FUN_1000afe0` is called once per colour reference - four times over the style
    /// merge, on the pairs at `S+0x1a`, `+0x1e`, `+0x22` and `+0x26`
    /// (`functions/0x100132e0.c:92`, `:97`, `:100`, `:103`) - and it has exactly two byte
    /// lanes: it reads byte 0 of each argument (`functions/0x1000afe0.c:25`, `:39`, `:48`)
    /// and byte 3 (`:60`, `:72`, `:79`), and never reads bytes 1 or 2 at all. So the two
    /// middle bytes of a colour reference come from the drawn group untouched, which is
    /// what this returns. A blended byte below 1 becomes 0 and one at or above `0xff`
    /// becomes 255 (`:34-36`, `:46-57`), which is a byte range, not the ±32000 clamp
    /// [`Weights::blend`] applies to a coordinate.
    ///
    /// The fourth byte is the one this is weakest on: the function returns one `char`, the
    /// byte-3 computation is left in Ghidra's unmapped variable
    /// (`functions/0x1000afe0.c:13`), and the one call site that was followed keeps only
    /// the returned byte as a text colour index (`functions/0x10016960.c:123-:126`). That
    /// alpha really interpolates is therefore inferred from the code in front of the
    /// truncation, not confirmed by a rendered frame.
    #[must_use]
    pub fn blend_colour(self, drawn: Colour, toward: Colour) -> Colour {
        let channel = |first: u8, second: u8| -> u8 {
            if first == second {
                return first;
            }
            let product = self.drawn() * i32::from(first) + self.toward() * i32::from(second);
            let rounded = (product + (product >> 31 & 0xff)) >> 8;
            // :34-36 and :46-57 are written as `< 1` and `< 0xff`, not as a clamp to a
            // byte range, and 254 survives while 255 and above saturate.
            if rounded < 1 {
                0
            } else if rounded >= 0xff {
                0xff
            } else {
                rounded as u8
            }
        };
        Colour {
            r: channel(drawn.r, toward.r),
            g: drawn.g,
            b: drawn.b,
            a: channel(drawn.a, toward.a),
        }
    }
}

/// The answer `FUN_100101c0` gave about one object's key-frame pair, which is the flag
/// byte it returns and its pair block's shape.
///
/// The two bits are independent in the builder and the four combinations are all
/// reachable, so they are worth naming: they decide whether the weights mean anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairFlag {
    /// Neither side walked to a drawable object. Only a placeholder reaches it - the
    /// first thing the backward walk does for any other kind is to declare *itself* the
    /// drawn side (`functions/0x100101c0.c:58-61`). The pair block is left as
    /// `[obj, obj]` with the caller's seeded weights, and no [`Role`] draws kind 5.
    Unresolved = 0,
    /// The drawn side only - the block's other slot is a copy of it, and the weight is
    /// forced to 0 (`functions/0x100101c0.c:85-91`), so the object is drawn where it is.
    Drawn = 1,
    /// The later object only - both slots point at it, weight 0
    /// (`functions/0x100101c0.c:93-96`), so an object whose chain partner is on the next
    /// frame but which has nothing behind it is drawn at the *partner's* coordinates.
    Toward = 2,
    /// A real pair, with the weight computed from the two nodes
    /// (`functions/0x100101c0.c:98-109`). This is the only case where the caller's
    /// weights are supposed to be replaced.
    Pair = 3,
}

/// One moment inside one frame: which frame, how far into it, and how long it is held.
///
/// This is the player's clock reduced to what the plug-in's own draw call takes. A caller
/// with a clock of its own builds it directly; [`Timeline::locate`] builds it from
/// centiseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Located {
    /// Which frame, 0-based.
    pub frame: usize,
    /// Centiseconds since that frame began, which is the `offset` handed to
    /// [`Weights::between`] - the plug-in's `param_5`, in the units the node start times
    /// are kept in.
    pub elapsed_cs: i32,
    /// How long that frame is held. It is not the span a blend is divided by - that comes
    /// from the two key frames' own nodes, which is why
    /// [`Item::weights`] is per item and [`FramePlan`] has no weights of its own.
    pub hold_cs: i32,
}

/// One frame: the node the plug-in draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame<'a> {
    /// Which frame this is, 0-based.
    ///
    /// Two deliberate divergences from the plug-in, both of which only a show with a
    /// very long timeline could tell:
    ///
    /// * The plug-in's number is one higher. Its renumbering pass starts at 1
    ///   (`functions/0x100050a0.c:54`, `:794-795`) and the driver stamps
    ///   `container + 1` (`functions/0x10004d50.c:158-160`), which is why every `±1`
    ///   test in the pair walk works whichever base it is read with.
    /// * The plug-in stores it as a *signed 16-bit* field at `node+0x18` and reads it
    ///   back as one (`functions/0x100101c0.c:50`, `:57`, `functions/0x1000f0d0.c:22`),
    ///   so its own frame numbers wrap at 32 768 frames - and a wrapped number still
    ///   passes the pair walk's `±1` test, silently disabling interpolation for
    ///   whatever it lands on. This is a `usize`, so a plan is correct past that point
    ///   and a backend that wanted to reproduce the plug-in byte for byte would have to
    ///   wrap on purpose. Nothing in the corpus is close: the most pages any sample has
    ///   is 86 (`python tools/page_stats.py`, whose "N page(s)" lines are frames + 1),
    ///   so 85 frames.
    pub index: usize,
    /// The range of [`Scene::objects`] this frame draws.
    pub objects: Range<usize>,
    /// The file pages whose objects and container bytes this node holds - two of them on
    /// frame 0, one on every later frame.
    pub pages: Range<usize>,
    /// The duration stamped on this node, in centiseconds
    /// (`functions/0x10004d50.c:159`, reading `doc+0x12a4`, which is where `'P`' put the
    /// value the page carried: see [`crate::builder`] and
    /// [`Policy::frames_in`](crate::scene::Policy::frames_in) for the frame rate).
    pub hold_cs: i32,
    /// `node+0x00`: where this frame starts on the file's own clock, as centiseconds
    /// since the first frame. It is not a running total the plug-in keeps for drawing -
    /// it is what `FUN_1000fac0` stamps at `functions/0x1000fac0.c:80` and `:163`, and it
    /// skips frames whose [`Frame::gate`] is non-zero, which is what makes a gated frame
    /// share the clock with the one after it.
    pub start_cs: i32,
    /// `node+0x1b`: what `'D`' codes `0x0f`, `0x10` and `0x11` left here
    /// (`functions/0x10008170.c:244-267`). Three places read it, and all three read it as
    /// "this frame is not a normal one": it adds nothing to the clock
    /// (`functions/0x1000fac0.c:162`), it stops the `'A`' cast renderer from sliding its cast
    /// through the frame at all (`functions/0x10011cd0.c:201-206`, `:216-218`), and a value of
    /// 1 instead of 0 makes the frame contribute a [`Frame::word`] to the frames after it.
    /// Which `'D`' code means which of the three is `docs/STATUS.md`.
    pub gate: u8,
    /// `node+0x22`: the gate carry, after the pass that computes it. `FUN_1000fac0` runs this
    /// once per file, so an ungated frame's stored word is overwritten by the carry
    /// (`functions/0x1000fac0.c:163-164`) and only a gate-1 frame's own word survives, as the
    /// value the run of gated frames carries
    /// (`functions/0x1000fac0.c:166-169`, seeded by `'D`' code `0x10` at
    /// `functions/0x10008170.c:248-254`). Value and meaning unknown.
    pub word: u16,
    /// The page's `'S`' label, Shift-JIS bytes as the file has them. See
    /// [`Frame::gate`] for why one frame owns two pages' container fields.
    pub comment: Option<&'a [u8]>,
}

impl Frame<'_> {
    /// Whether this frame moves the file's clock, which a gated frame does not
    /// (`functions/0x1000fac0.c:162-165`).
    #[must_use]
    pub fn time_advances(&self) -> bool {
        self.gate == 0
    }

    /// The frame's duration as a blend span: a hold below 1 is used as 1, which is what
    /// every divisor in the plug-in does (`functions/0x10015e10.c:80-81`).
    #[must_use]
    pub fn span_cs(&self) -> i32 {
        self.hold_cs.max(1)
    }
}

/// The whole file's timing, ready to be asked what is showing at a moment.
///
/// It borrows the scene's pages and builds one [`Frame`] per node, so a player makes it
/// once per file and keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timeline<'a> {
    /// The frames, in the plug-in's chain order.
    pub frames: Vec<Frame<'a>>,
    /// The file's length in centiseconds: the running total `FUN_1000fac0` ends with, so
    /// gated frames contribute nothing (`functions/0x1000fac0.c:162-165`).
    pub total_cs: i32,
}

impl<'a> Timeline<'a> {
    /// Rebuilds the plug-in's node chain from a scene's pages.
    ///
    /// Page 0's objects are already on the host's node, and a file with no `'P`' at all
    /// gets exactly that one node - unstamped, so held for [`DEFAULT_HOLD_CS`]. Every
    /// other page's `'P`' made a node, and the page *after* it filled it; see the module
    /// header for the arithmetic.
    #[must_use]
    pub fn new(scene: &Scene<'a>) -> Self {
        let mut frames: Vec<Frame<'a>> = Vec::with_capacity(scene.pages.len());
        let Some((last, holders)) = scene.pages.split_last() else {
            return Self {
                frames,
                total_cs: 0,
            };
        };
        if holders.is_empty() {
            // No `'P`' ever ran, so nothing was stamped: the file is the host's own node,
            // holding the one page's objects for the allocator's default duration.
            frames.push(Frame {
                index: 0,
                objects: last.objects.clone(),
                pages: 0..1,
                hold_cs: DEFAULT_HOLD_CS,
                start_cs: 0,
                gate: last.container_mode,
                word: last.container_word,
                comment: last.comment,
            });
        }
        for (holder_index, holder) in holders.iter().enumerate() {
            // `holder` is closed by the `'P`' that made this node, so it supplies the
            // duration; `filler` is the page read into the node that `'P`' made.
            let filler = &scene.pages[holder_index + 1];
            let objects = if holder_index == 0 {
                // The host's node was the container for both pages, and page 0 wrote to
                // it before page 1 did.
                holders[0].objects.start..filler.objects.end
            } else {
                filler.objects.clone()
            };
            let mut frame = Frame {
                index: holder_index,
                objects,
                pages: if holder_index == 0 {
                    0..2
                } else {
                    holder_index + 1..holder_index + 2
                },
                hold_cs: holder.duration_cs,
                start_cs: 0,
                gate: filler.container_mode,
                word: filler.container_word,
                comment: filler.comment,
            };
            if holder_index == 0 {
                // Both pages wrote the same three slots; a page that stored nothing left
                // the earlier write in place, and "stored nothing" is indistinguishable
                // from "stored zero" in the scene, so zero falls back rather than erases.
                if frame.gate == 0 {
                    frame.gate = holder.container_mode;
                }
                if frame.word == 0 {
                    frame.word = holder.container_word;
                }
                if frame.comment.is_none() {
                    frame.comment = holder.comment;
                }
            }
            frames.push(frame);
        }
        // `FUN_1000fac0` stamps each node with the clock so far and only then adds the
        // duration, and it skips gated frames when adding (`functions/0x1000fac0.c:80`,
        // `:162-165`). The same pass rewrites `node+0x22` as it goes: an ungated frame
        // overwrites its own word with the running carry, a frame gated by code `0x10`
        // supplies its stored word as the carry for the frames that follow, and any other
        // gate clears it (`functions/0x1000fac0.c:163-169`, seeded to 0 at `:78`).
        let mut clock = 0;
        let mut carry = 0;
        for frame in &mut frames {
            frame.start_cs = clock;
            if frame.time_advances() {
                clock += frame.hold_cs;
                frame.word = carry;
            } else if frame.gate == 1 {
                carry = frame.word;
            } else {
                carry = 0;
            }
        }
        Self {
            frames,
            total_cs: clock,
        }
    }

    /// The frame a moment lands on, or `None` before the start and after the end.
    ///
    /// What happens at the end is the `SetTimer` callback's business, and that callback
    /// is the one function Ghidra never recovered (`docs/STATUS.md`, open question 2), so
    /// whether a file stops, loops or holds its last frame is the caller's choice and the
    /// core says nothing - see [`Timeline::locate_held`] for one of the answers.
    ///
    /// A frame held for zero centiseconds contains no moment, and a frame whose
    /// [`Frame::gate`] is non-zero advances no clock, so neither is ever returned: they
    /// exist to be blended toward, or they are a file the samples do not contain.
    #[must_use]
    pub fn locate(&self, time_cs: i32) -> Option<Located> {
        if time_cs < 0 {
            return None;
        }
        for frame in self.frames.iter().filter(|frame| frame.time_advances()) {
            let hold = frame.hold_cs.max(0);
            if time_cs < frame.start_cs + hold {
                return Some(Located {
                    frame: frame.index,
                    elapsed_cs: time_cs - frame.start_cs,
                    hold_cs: frame.hold_cs,
                });
            }
        }
        None
    }

    /// The frame holding `time_cs`, or the last frame filled out if the file has run out
    /// - for a caller that decided to hold the last frame rather than stop.
    #[must_use]
    pub fn locate_held(&self, time_cs: i32) -> Option<Located> {
        self.locate(time_cs).or_else(|| {
            let last = self.frames.last()?;
            Some(Located {
                frame: last.index,
                elapsed_cs: last.hold_cs.max(0),
                hold_cs: last.hold_cs,
            })
        })
    }

    /// Which frame each object belongs to, keyed by object index.
    ///
    /// The `±1` tests of `functions/0x1000ebe0.c:31-33` and
    /// `functions/0x1000ec30.c:31-33` need it for two objects at a time, and building it
    /// once keeps a plan linear in the number of objects. Objects no frame claims - which
    /// cannot happen for a scene the builder made - map to nothing.
    #[must_use]
    pub fn object_frames(&self) -> Vec<usize> {
        let mut table: Vec<usize> = Vec::new();
        for frame in &self.frames {
            for object in frame.objects.clone() {
                if table.len() <= object {
                    table.resize(object + 1, usize::MAX);
                }
                table[object] = frame.index;
            }
        }
        table
    }
}

/// What the draw path does with an object, decided by a kind byte.
///
/// The byte decides twice: the evaluator decides whether the object stays in the frame's
/// draw list at all (`functions/0x100050a0.c:806-827`) and the draw path's switch decides
/// which function receives it (`functions/0x100162b0.c:79-111`). A `Role` is those two
/// decisions in one place, so a backend matches on it instead of reading the byte the
/// same way twice.
///
/// The kind `Role` is read from is the *pair block's*, not the object's: the switch keys
/// on `[1] + 0x18` (`functions/0x100162b0.c:61,79`), which is the object the walk
/// resolved to rather than the one the list named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Kind 2: a polyline, or a curve when its shape byte says so - `FUN_10017040`
    /// (`functions/0x100162b0.c:80-82`).
    Shape,
    /// Kind 3: a string in a box - `FUN_10016960` (`functions/0x100162b0.c:83-85`).
    Text,
    /// Kind 6: the rectangle a `'D`' code filled - `FUN_10016d80`
    /// (`functions/0x100162b0.c:86-88`). It is also the only kind whose motion table is
    /// looked up in the *draw* list instead of the side list
    /// (`functions/0x1000e760.c:35-45`), and this project never finds one there.
    Rect,
    /// Kind 9: a `'D`' code's gradient or text effect. The evaluator moves it to the side
    /// list (`functions/0x100050a0.c:816`), and the draw path reaches it only when it
    /// walks that list, after the draw list, and only in animated mode - and then only if
    /// the object carries the attribute record that says which effect
    /// (`functions/0x100162b0.c:116-165`).
    Effect,
    /// Kind `0x0e`: an `'A`' cast - `FUN_10011cd0`, with a scale fetched first by
    /// `FUN_1000b790` (`functions/0x100162b0.c:89-95`).
    Cast,
    /// Kind `0x13`: the draw path copies 14 bytes from `doc+0xe5a` into a block and calls
    /// through a pointer taken from the draw mode itself
    /// (`functions/0x100162b0.c:96-110`), which Ghidra could not resolve. Modelled as an
    /// item, drawn by nobody yet.
    Overlay,
    /// Kind 7: a `'Q`' graph. Moved to the side list and never drawn; it becomes the
    /// table behind [`Weights::remapped`] (`functions/0x100050a0.c:593-610`,
    /// `functions/0x1000fac0.c:139-155`).
    Graph,
    /// Kind `0x0c`: a `'D`' code's two points. Side list, never drawn
    /// (`functions/0x100050a0.c:817`).
    Points,
    /// Kind `0x0f`: a `'@`' member. Side list, never drawn (`functions/0x100050a0.c:818`).
    Member,
    /// Kind 5: the placeholder `'G`' makes. It has no case in the switch, so it draws
    /// nothing by itself - but the pair walk steps *through* it, which is how it carries
    /// an earlier drawing into a later frame (`functions/0x100101c0.c:40-48`, `:58-62`).
    Placeholder,
    /// A kind byte the switch has no case for, which is how a `'D`' code that stores an
    /// arbitrary byte stays harmless (`functions/0x10008170.c:294-301`,
    /// `functions/0x100162b0.c:111`).
    Unmodelled,
}

impl Role {
    /// The role of a kind byte.
    #[must_use]
    pub const fn of(kind: u8) -> Self {
        match kind {
            2 => Self::Shape,
            3 => Self::Text,
            6 => Self::Rect,
            9 => Self::Effect,
            0x0e => Self::Cast,
            0x13 => Self::Overlay,
            7 => Self::Graph,
            0x0c => Self::Points,
            0x0f => Self::Member,
            KIND_PLACEHOLDER => Self::Placeholder,
            _ => Self::Unmodelled,
        }
    }

    /// Whether the evaluator takes this kind out of the draw list and onto the side list
    /// (`functions/0x100050a0.c:806-827`). Kind 7 cuts its key-frame chain on the way
    /// out, in both passes (`functions/0x100050a0.c:602-609`, `:807-815`).
    #[must_use]
    pub const fn is_side_list(self) -> bool {
        matches!(
            self,
            Self::Graph | Self::Effect | Self::Points | Self::Member
        )
    }

    /// Whether the draw path has a case that reaches a device for this kind. Kind 9 is
    /// drawn from the side list only, and only with its attribute record.
    #[must_use]
    pub const fn is_drawn(self) -> bool {
        matches!(
            self,
            Self::Shape | Self::Text | Self::Rect | Self::Effect | Self::Cast | Self::Overlay
        )
    }
}

/// One thing to draw: the object the frame's list named, the pair block it resolved to,
/// and how far between them the moment is.
///
/// This is [`FUN_100101c0`]'s pair block, which is the whole of the plug-in's
/// interpolation state; the field names are the block's own words `[0]`, `[1]` and `[2]`.
#[derive(Debug, Clone, Copy)]
pub struct Item<'a> {
    /// `[0]`: the object the frame's list named. It is not necessarily the object drawn:
    /// a placeholder is walked *through*, and a chain partner one frame away is walked
    /// *to*.
    pub named: &'a Object<'a>,
    /// `[1]`: the object the switch draws, weighted by [`Weights::drawn`]. It is always
    /// something, because the walk's first step for any drawable kind is to name the
    /// object itself (`functions/0x100101c0.c:39`, `:58-61`).
    pub drawn: &'a Object<'a>,
    /// `[2]`: the object blended toward, weighted by [`Weights::toward`]. No flag ever
    /// leaves it empty: [`PairFlag::Drawn`] and [`PairFlag::Toward`] copy one object into
    /// *both* slots (`functions/0x100101c0.c:87-96`), which is how the plug-in says "draw
    /// this one unchanged" - blending a point with itself takes the branch that returns it
    /// as it is (`functions/0x1000b300.c:36-38`), so the weight cannot move it either way.
    /// Only [`PairFlag::Pair`] holds a second object, and [`PairFlag::Unresolved`] holds
    /// the object the list named (`functions/0x100101c0.c:38-39`).
    pub toward: &'a Object<'a>,
    /// The pair block's two weights. Only [`PairFlag::Pair`] computes them, from the two
    /// key frames' own nodes and the caller's offset ([`Weights::between`]); the other
    /// three flags leave 0 in `[3]`, which asks for the drawn object alone - and in
    /// [`PairFlag::Unresolved`] the caller's seed survives
    /// (`functions/0x100101c0.c:89-96`, `:138-151`). Since every non-`Pair` flag also puts
    /// the same object in both slots, the value cannot change the picture for them, except
    /// for kind `0x0e`, whose weight the pair builder recomputes with a different divisor
    /// (`functions/0x100101c0.c:111-136`) and which the cast renderer then reads as the
    /// fraction of a frame the cast has slid through (`functions/0x10011cd0.c:200-208`).
    pub weights: Weights,
    /// What the pair walk returned.
    pub pair: PairFlag,
    /// The `'Q`' graph whose table replaces those weights, `None` when the object keeps
    /// them. Found exactly as the plug-in finds it: the object's motion record, matched
    /// against the graphs of the *drawn* object's own frame
    /// (`functions/0x1000e760.c:64-73`).
    pub graph: Option<&'a Object<'a>>,
    /// What the draw path would do with it, read from [`Item::drawn`].
    pub role: Role,
}

impl Item<'_> {
    /// The point at an index of the blended view.
    ///
    /// A side with no point there is the plug-in's own case: `FUN_1000b300` copies the
    /// record of whichever side it has (`functions/0x1000b300.c:23-32`), so a pair whose
    /// second object has fewer points keeps drawing the first one's tail unchanged.
    #[must_use]
    pub fn point(&self, index: usize) -> Option<Point> {
        match (self.drawn.point(index), self.toward.point(index)) {
            (Some(a), Some(b)) => Some(self.weights.blend_point(a, b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    /// The point's flag byte at an index, which is never blended: the plug-in keeps the
    /// drawn side's (`functions/0x1000b300.c:98-100`) and copies the whole record when
    /// only one side has the point (`:23-32`).
    #[must_use]
    pub fn point_flag(&self, index: usize) -> Option<u8> {
        match self.drawn.point_flag(index) {
            Some(flag) => Some(flag),
            None => self.toward.point_flag(index),
        }
    }

    /// Every point of the blended view.
    ///
    /// The count is the *drawn* object's, which is what the plug-in's loop is driven by:
    /// it walks one side's points and asks for the other's each time
    /// (`functions/0x100137d0.c:56-80`). A second object with *more* points is therefore
    /// never asked for the extra ones.
    #[must_use]
    pub fn points(&self) -> Vec<Point> {
        (0..self.drawn.point_count())
            .filter_map(|index| self.point(index))
            .collect()
    }

    /// The blended colour references - fill, second fill, pen - or `None` for a kind with
    /// no colour block ([`Object::colours`]).
    ///
    /// Blending is done with the same weights the points get, which for a pair whose flag is
    /// not [`PairFlag::Pair`] means an object with itself and so returns the drawn colours
    /// unchanged, byte for byte (`functions/0x1000afe0.c:25-27`).
    #[must_use]
    pub fn colours(&self) -> Option<(Colour, Colour, Colour)> {
        let here = self.drawn.colours()?;
        match self.toward.colours() {
            Some(those) => Some((
                self.weights.blend_colour(here.0, those.0),
                self.weights.blend_colour(here.1, those.1),
                self.weights.blend_colour(here.2, those.2),
            )),
            None => Some(here),
        }
    }

    /// The box around the blended points.
    ///
    /// Nothing in the plug-in keeps [`Object::bounds`] up to date for a blend: only `'L`'
    /// writes it, for one object's own points, so a backend that needs a box around a
    /// mid-frame shape has to derive it. This derives it the way `'L`' does - min and max
    /// of each axis (`functions/0x1000c890.c:29-45`) - over the blended view.
    #[must_use]
    pub fn bounds(&self) -> Option<Rect> {
        let points = self.points();
        if points.is_empty() {
            return None;
        }
        let mut box_rect = Rect {
            left: i16::MAX,
            top: i16::MAX,
            right: i16::MIN,
            bottom: i16::MIN,
        };
        for point in &points {
            box_rect.left = box_rect.left.min(point.x);
            box_rect.right = box_rect.right.max(point.x);
            box_rect.top = box_rect.top.min(point.y);
            box_rect.bottom = box_rect.bottom.max(point.y);
        }
        Some(box_rect)
    }

    /// What this item cannot do without the caller: the drawn object's own gap, or else
    /// the graph table this item's weights were supposed to come from.
    ///
    /// The graph case is reported whatever the pair flag says, because the lookup does
    /// not care: `FUN_1000e760` asks for a table as soon as the object the block will
    /// draw carries a record and a container (`functions/0x1000e760.c:23-34`). It is only
    /// ever *visible* on a real pair, though: every other flag holds one object in both
    /// slots, and blending an object with itself is the identity whatever the weight
    /// (`functions/0x1000b300.c:36-38`) - with the one exception of kind `0x0e`, which
    /// multiplies the weight by a frame duration
    /// (`functions/0x10011cd0.c:200-208`).
    #[must_use]
    pub fn needs(&self) -> Option<Needs> {
        if self.drawn.needs().is_some() {
            return self.drawn.needs();
        }
        if self.graph.is_some() {
            return Some(Needs::MotionTable);
        }
        None
    }
}

/// Something the frame asks the host to *do*, as opposed to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerEvent<'a> {
    /// The frame began, and how long it is held. A host that owns a clock needs this to
    /// know when to ask again; the core has no clock of its own.
    FrameShown {
        /// Which frame began.
        frame: usize,
        /// How long it is held, in centiseconds.
        hold_cs: i32,
    },
    /// The frame's label, from a `'S`' record. An event rather than an item because a host
    /// shows it somewhere the drawing does not go - a title, a chapter list.
    Labelled {
        /// The label, Shift-JIS bytes as the file has them.
        text: &'a [u8],
    },
    /// A `'D`' record's command. The code, its argument and its rectangle are on the
    /// object; what they *do* is [`Needs::CommandMeaning`], which is why this is an event
    /// and not something the core acts on (`docs/STATUS.md`).
    Command {
        /// The object the record created, so a host can find its rectangle.
        object: usize,
        /// The code, after the pre-level-1 remap
        /// ([`Level::remaps_command_codes`](crate::level::Level::remaps_command_codes)).
        code: u8,
        /// The b16 that follows the code, when the payload carried one.
        argument: Option<u16>,
    },
    /// A resource this frame's page declared. `'O`' can ask for a sound or a nested
    /// animation and `'b`' carries the bytes; the meaning is unresolved
    /// (`docs/STATUS.md`), so the core only says that it is here.
    Resource {
        /// The index into [`Scene::resources`].
        resource: usize,
        /// `'O`'s selector byte: 0 midi or png, 1 bmp, 2 wav, 4 eva.
        kind: u8,
        /// The name, Shift-JIS bytes as the file has them.
        name: &'a [u8],
    },
}

/// A frame at one moment: the two lists the plug-in walks, and what it hands the host.
#[derive(Debug, Clone)]
pub struct FramePlan<'a> {
    /// Which frame this is.
    pub frame: usize,
    /// The caller's own count inside the frame, in the units the node start times are kept
    /// in - the plug-in's `param_5`. Zero means the start of the frame, not the middle.
    pub elapsed_cs: i32,
    /// The frame's duration, `node+0x1c`. It is what a *frame* is held for; the span a
    /// blend is divided by is the pair's, folded into each [`Item::weights`]
    /// (`functions/0x100101c0.c:101-108`).
    pub hold_cs: i32,
    /// Where the frame starts on the file's clock.
    pub start_cs: i32,
    /// The draw list, in the order the frame's list holds it, with the objects the
    /// visibility test hid left out.
    pub items: Vec<Item<'a>>,
    /// The side list: the graphs the evaluator moved out of the draw list, and the kind-9
    /// effects, in creation order. The plug-in walks it *after* [`FramePlan::items`], and
    /// only in animated mode (`functions/0x100162b0.c:116-165`).
    pub side: Vec<Item<'a>>,
    /// What the host has to act on.
    pub events: Vec<PlayerEvent<'a>>,
    /// Objects the visibility test hid: see the module header. A player that drew them
    /// too would double-draw every key-frame chain.
    pub hidden: usize,
    /// Key-frame links the evaluator cuts while preparing every frame, because the object
    /// on the other end was not on the next frame (`functions/0x100050a0.c:737-741`). The
    /// plug-in really does clear them; a plan ignores them anyway, so the number is here
    /// for a tool that wants to know how much of a file's chaining is decorative.
    pub cut_links: usize,
}

impl<'a> FramePlan<'a> {
    /// Every item the draw path touches, draw list first and then side list, which is the
    /// order it walks them (`functions/0x100162b0.c:55-117`).
    pub fn walked(&self) -> impl Iterator<Item = &Item<'a>> {
        self.items.iter().chain(self.side.iter())
    }

    /// The `'Q`' graphs of this frame, in the order the side list holds them.
    pub fn graphs(&self) -> impl Iterator<Item = &'a Object<'a>> + '_ {
        self.side
            .iter()
            .filter(|item| item.role == Role::Graph)
            .map(|item| item.drawn)
    }

    /// The frame's own [`Frame`], from the timeline that named it.
    #[must_use]
    pub fn frame_of<'t>(&self, timeline: &'t Timeline<'a>) -> Option<&'t Frame<'a>> {
        timeline.frames.get(self.frame)
    }

    /// A plan with nothing on it, for a frame number the file does not have.
    fn empty(frame: usize, elapsed_cs: i32) -> Self {
        Self {
            frame,
            elapsed_cs,
            hold_cs: 0,
            start_cs: 0,
            items: Vec::new(),
            side: Vec::new(),
            events: Vec::new(),
            hidden: 0,
            cut_links: 0,
        }
    }
}

/// The plan for `time_cs` centiseconds into `scene`.
///
/// This is the four-function pipeline's third function, spelled the way `lib.rs`
/// advertises it. `None` means the clock ran past the end of the file, which is not an
/// error - see [`Timeline::locate`].
#[must_use]
pub fn frame_at<'a>(scene: &'a Scene<'_>, time_cs: i32) -> Option<FramePlan<'a>> {
    let timeline = Timeline::new(scene);
    let at = timeline.locate(time_cs)?;
    Some(plan_impl(scene, &timeline, at.frame, at.elapsed_cs))
}

/// The plan for one located moment of `scene`.
#[must_use]
pub fn plan_at<'a>(scene: &'a Scene<'_>, at: &Located) -> FramePlan<'a> {
    plan_impl(scene, &Timeline::new(scene), at.frame, at.elapsed_cs)
}

/// The plan for frame `frame` of `scene`, `offset` into it.
///
/// The offset is an argument rather than a derivation on purpose: where the playhead is
/// inside a frame comes from the plug-in's `SetTimer` interval and its `doc+0x12ae` speed
/// factor, and neither is recovered (`docs/STATUS.md`, open question 2). Everything the
/// offset is then *used* for is recovered and is this function's own work: which key frames
/// the object pairs with, what their nodes' start times are, and the arithmetic of
/// [`Weights::between`]. A caller with centiseconds wants [`plan_at`], which turns a clock
/// into a frame and an offset; a caller that drives the frames itself - a tool exporting one
/// picture per frame - uses this with `offset` from 0 to [`Frame::hold_cs`].
#[must_use]
pub fn plan_with<'a>(scene: &'a Scene<'_>, frame: usize, offset: i32) -> FramePlan<'a> {
    plan_impl(scene, &Timeline::new(scene), frame, offset)
}

/// The frame's two lists, with the evaluator's three passes replayed in its order: the
/// list split every level does, the visibility byte the legacy pass recomputes, and the
/// record grouping the trailing sweep does.
///
/// `timeline` has to be a timeline *of this scene* rather than any timeline: its frames
/// carry the page's label bytes, which [`events`] hands out under `'a`.
fn plan_impl<'a>(
    scene: &'a Scene<'_>,
    timeline: &Timeline<'a>,
    frame: usize,
    offset: i32,
) -> FramePlan<'a> {
    let Some(node) = timeline.frames.get(frame) else {
        return FramePlan::empty(frame, offset);
    };
    let frames = timeline.object_frames();
    // One pair resolution per object, for the whole file rather than for this frame: the
    // list split needs a placeholder's resolved kind
    // (`functions/0x100050a0.c:802-805`) and the record sweep walks every node, so the
    // work is shared instead of redone.
    let pairs: Vec<Pair<'a>> = scene
        .objects
        .iter()
        .map(|object| pair_of(scene, &frames, object))
        .collect();
    let moves_side: Vec<bool> = scene
        .objects
        .iter()
        .zip(&pairs)
        .map(|(object, pair)| Role::of(pair.list_kind(object)).is_side_list())
        .collect();
    let records = record_groups(scene, timeline, &moves_side);
    let mut plan = FramePlan {
        frame,
        elapsed_cs: offset,
        hold_cs: node.hold_cs,
        start_cs: node.start_cs,
        items: Vec::new(),
        side: Vec::new(),
        events: Vec::new(),
        hidden: 0,
        cut_links: 0,
    };
    // The draw list first and then the side list, each in creation order, which is what
    // the evaluator's split leaves behind and what the walk consumes
    // (`functions/0x100050a0.c:798-831`, `functions/0x100162b0.c:55-117`).
    for to_side in [false, true] {
        for object in &scene.objects[node.objects.clone()] {
            if moves_side[object.index] != to_side {
                continue;
            }
            if is_hidden(scene, &frames, object) {
                plan.hidden += 1;
                continue;
            }
            if object.chain_next.is_some() && partner(scene, &frames, object, 1).is_none() {
                // The sweep cuts a link whose neighbour is not on the next frame
                // (`functions/0x100050a0.c:737-741`).
                plan.cut_links += 1;
            }
            let pair = &pairs[object.index];
            let drawn = pair.drawn;
            let item = Item {
                named: object,
                drawn,
                toward: pair.later.unwrap_or(drawn),
                weights: pair_weight(timeline, &frames, object, pair, offset),
                pair: pair.flag,
                graph: graph_of(scene, &records, drawn),
                role: Role::of(drawn.kind_byte()),
            };
            if to_side {
                plan.side.push(item);
            } else {
                plan.items.push(item);
            }
        }
    }
    plan.events = events(scene, timeline, frame);
    plan
}

/// One object's key-frame pair, as `FUN_100101c0` filled its block.
struct Pair<'a> {
    /// `[1]`: the object to draw.
    drawn: &'a Object<'a>,
    /// `[2]`: the object to blend toward, or `None` when the walk found no *second* object
    /// and the block therefore holds the drawn one twice (`functions/0x100101c0.c:87-96`).
    later: Option<&'a Object<'a>>,
    /// The flag byte the function returns.
    flag: PairFlag,
    /// The last placeholder the backward walk stepped through - `local_8`, which only the
    /// kind-`0x0e` branch reads (`functions/0x100101c0.c:62`, `:115-117`, `:128`).
    before: Option<&'a Object<'a>>,
    /// The last placeholder the forward walk stepped through - `local_4`
    /// (`functions/0x100101c0.c:74`, `:112-114`).
    after: Option<&'a Object<'a>>,
}

impl Pair<'_> {
    /// The kind byte the evaluator uses to choose the object's list: its own, except for a
    /// placeholder, where it resolves the pair and reads the drawn object's
    /// (`functions/0x100050a0.c:802-805`, which calls `FUN_100101c0` for `'\x05'` and then
    /// reads `local_1c + 0x18` - the block's `[1]`).
    fn list_kind(&self, object: &Object<'_>) -> u8 {
        if object.kind_byte() == KIND_PLACEHOLDER {
            self.drawn.kind_byte()
        } else {
            object.kind_byte()
        }
    }
}

/// Walks a frame's key-frame chain both ways, which is `functions/0x100101c0.c:36-83`.
///
/// Four rules, all of them visible in the plug-in's own pruning:
///
/// * a step is `H+0x0c` backwards and `H+0x08` forwards, and each side must be on a node
///   exactly one earlier or one later (`:50-75`, and the same `±1` arithmetic in
///   `functions/0x1000ebe0.c:31-33` and `functions/0x1000ec30.c:31-33`);
/// * a step that lands anywhere else *stops* the walk rather than skipping the link - and
///   the sweep in the same evaluator call cuts the link it refused
///   (`functions/0x100050a0.c:737-741`);
/// * a placeholder is walked *through*, which is how a `'G`' between two key frames
///   carries the earlier drawing into the later one (`:58-62`, `:72`);
/// * the first thing the backward walk does to a non-placeholder is to declare it the
///   drawn object, so `drawn` is never missing (`:39`, `:58-61`).
///
/// Two sides of different kinds are not a pair: the plug-in falls back to the drawn one
/// alone (`:99`).
///
/// One divergence, in this crate's favour: the pseudocode reads a chain neighbour's node
/// without checking the pointer, so an object that was never attached to a container
/// makes the plug-in read address `0x18`. Here such a neighbour simply ends the walk.
fn pair_of<'a>(scene: &'a Scene<'_>, frames: &[usize], object: &'a Object<'a>) -> Pair<'a> {
    let here = match frames.get(object.index) {
        Some(frame) => *frame,
        None => {
            return Pair {
                drawn: object,
                later: None,
                flag: PairFlag::Drawn,
                before: None,
                after: None,
            }
        }
    };
    // The backward walk: `iVar5` is the node number the candidate must be on, `iVar7` the
    // candidate. Both start at the object itself, so the first iteration cannot fail the
    // frame test and only has to decide whether the object is drawable
    // (`functions/0x100101c0.c:50-66`).
    let mut drawn: Option<&'a Object<'a>> = None;
    let mut before = None;
    let mut candidate = Some(object);
    let mut wanted = here;
    while let Some(at) = candidate {
        if !on_frame(frames, at, wanted) {
            break;
        }
        if at.kind_byte() != KIND_PLACEHOLDER {
            drawn = Some(at);
            break;
        }
        before = Some(at);
        let Some(previous) = wanted.checked_sub(1) else {
            break;
        };
        wanted = previous;
        candidate = scene.objects.get(at.chain_prev.unwrap_or(usize::MAX));
    }
    // The forward walk starts from the object's own link even when the backward one walked
    // through placeholders, which is what the pseudocode's single `iVar5` does (`:67`).
    let mut later: Option<&'a Object<'a>> = None;
    let mut after = None;
    let mut candidate = scene.objects.get(object.chain_next.unwrap_or(usize::MAX));
    let mut wanted = here;
    while let Some(at) = candidate {
        wanted += 1;
        if !on_frame(frames, at, wanted) {
            break;
        }
        if at.kind_byte() != KIND_PLACEHOLDER {
            later = Some(at);
            break;
        }
        after = Some(at);
        candidate = scene.objects.get(at.chain_next.unwrap_or(usize::MAX));
    }
    // And now the flag byte, in the same order of preference the function uses (`:84-110`).
    match (drawn, later) {
        (Some(earlier), Some(next)) if earlier.kind_byte() == next.kind_byte() => Pair {
            drawn: earlier,
            later: Some(next),
            flag: PairFlag::Pair,
            before,
            after,
        },
        // Two sides of different kinds are not a pair, and an object with nothing behind it
        // is its own drawn half; both leave the block holding one object twice, weighted 0
        // (`functions/0x100101c0.c:85-91`, `:99`).
        (Some(earlier), Some(_) | None) => Pair {
            drawn: earlier,
            later: None,
            flag: PairFlag::Drawn,
            before,
            after,
        },
        (None, Some(next)) => Pair {
            drawn: next,
            later: Some(next),
            flag: PairFlag::Toward,
            before,
            after,
        },
        (None, None) => Pair {
            drawn: object,
            later: None,
            flag: PairFlag::Unresolved,
            before,
            after,
        },
    }
}

/// The weight pair the block ends up holding for one object: `FUN_100101c0`'s arithmetic on
/// the nodes its pair was found on, with the caller's offset as its addend.
///
/// Three cases, and the third belongs to one kind:
///
/// * a real [`PairFlag::Pair`] computes the weight from the two key frames' start times
///   ([`Weights::between`], `functions/0x100101c0.c:100-108`);
/// * [`PairFlag::Drawn`] and [`PairFlag::Toward`] write 0 into the weight slot, which asks
///   for the drawn object alone (`:89-96`), and [`PairFlag::Unresolved`] leaves the
///   caller's own number in place (`:138`);
/// * and when the object the block will draw is an `'A`' cast, `:111-136` computes the
///   weight *again*, with a frame duration added to the divisor in place of the pair's span,
///   measured from whichever placeholder the walk stopped on rather than from the other key
///   frame. It only fires for the two single-object flags - `:118` and `:127` test for
///   exactly those - so it replaces a 0 with something the cast renderer then multiplies a
///   frame duration by (`functions/0x10011cd0.c:200-208`), which is why the value survives
///   even though both block slots hold the same object.
fn pair_weight(
    timeline: &Timeline<'_>,
    frames: &[usize],
    named: &Object<'_>,
    pair: &Pair<'_>,
    offset: i32,
) -> Weights {
    // The clock reading of the node an object sits on: `node+0x00`
    // (`functions/0x1000fac0.c:80`), or 0 for an object no frame claims, which the walks
    // above refuse to reach anyway.
    let start = |object: &Object<'_>| {
        frames
            .get(object.index)
            .and_then(|frame| timeline.frames.get(*frame))
            .map_or(0, |frame| frame.start_cs)
    };
    // `node+0x1c`, which the cast branch reads as a short and adds to a start-time
    // difference (`functions/0x100101c0.c:124`, `:132`, `:135`).
    let hold = |object: &Object<'_>| {
        frames
            .get(object.index)
            .and_then(|frame| timeline.frames.get(*frame))
            .map_or(0, |frame| frame.hold_cs)
    };
    let base = match pair.flag {
        PairFlag::Unresolved => return Weights::new(offset),
        PairFlag::Drawn | PairFlag::Toward => Weights::first(),
        PairFlag::Pair => {
            let earlier = start(pair.drawn);
            let later = pair.later.map_or(earlier, start);
            Weights::between(earlier, start(named), offset, later - earlier)
        }
    };
    if Role::of(pair.drawn.kind_byte()) != Role::Cast {
        return base;
    }
    // :111-136, for the two flags that hold one object in both slots. `local_4` - the last
    // placeholder the *forward* walk stepped through - drives flag 1 and `local_8` - the
    // backward walk's - drives flag 2, and each defaults to the named object when its walk
    // never stepped through one (`:112-117`). The divisor becomes the drawn object's own
    // frame duration plus that placeholder's distance from it; the multiplicand follows the
    // pseudocode's asymmetry, being the drawn object for flag 1 (`:123`) and the placeholder
    // for flag 2 (`:133`).
    let (multiplicand, delta) = match pair.flag {
        PairFlag::Drawn => {
            let pivot = pair.after.unwrap_or(named);
            (pair.drawn, start(pivot) - start(pair.drawn))
        }
        PairFlag::Toward => {
            let pivot = pair.before.unwrap_or(named);
            (pivot, start(pair.drawn) - start(pivot))
        }
        _ => return base,
    };
    // The difference is clamped to at least 1 (`:120-122`, `:129-131`) and the duration is
    // not clamped at all, so the sum can still reach 0 - `divided`'s `None`, which is where
    // the plug-in divides by zero.
    Weights::divided(
        start(multiplicand),
        start(named),
        offset,
        hold(pair.drawn) + delta.max(1),
    )
    .unwrap_or(base)
}

/// Whether `object` sits on frame `wanted`, and is attached to a container at all.
///
/// The container half is what `functions/0x1000ebe0.c:21-29` and
/// `functions/0x1000ec30.c:21-29` test before they look at a neighbour's frame number, and
/// the frame number half is their `±1` comparison at `:31-33`.
fn on_frame(frames: &[usize], object: &Object<'_>, wanted: usize) -> bool {
    object.attached && frames.get(object.index) == Some(&wanted)
}

/// The object one step along this object's key-frame chain in direction `step`, when that
/// object is attached and sits exactly `step` frames away.
///
/// `step` is -1 for the previous frame, which is `H+0x0c`/[`Object::chain_prev`], and +1
/// for the next, which is `H+0x08`/[`Object::chain_next`]. These are the two partner tests
/// the evaluator uses, uncombined: `functions/0x1000ec30.c:21-38` and
/// `functions/0x1000ebe0.c:21-38`. Unlike [`pair_of`] this follows exactly one link, which
/// is what the evaluator's visibility byte and its link-cutting are keyed on.
fn partner<'a>(
    scene: &'a Scene<'_>,
    frames: &[usize],
    object: &Object<'_>,
    step: i64,
) -> Option<&'a Object<'a>> {
    let here = *frames.get(object.index)?;
    let wanted = i64::try_from(here).ok()? + step;
    let link = match step {
        -1 => object.chain_prev,
        1 => object.chain_next,
        _ => return None,
    };
    let other = scene.objects.get(link?)?;
    on_frame(frames, other, usize::try_from(wanted).ok()?).then_some(other)
}

/// Whether the draw path leaves this object unseen.
///
/// Below level 4 the byte is recomputed for every object of every frame from the two
/// partner tests (`functions/0x100050a0.c:77-89`), so nothing a file said survives the
/// first evaluation: an object with a partner on the previous frame and none on the next
/// becomes invisible, and every other case becomes visible. At or above level 4 the byte is
/// whatever the allocator and `'z`' left (`functions/0x10003b50.c:40`,
/// `functions/0x10006110.c:1058-1061`), which the scene already carries as
/// [`Flags::not_drawn`](crate::scene::Flags::not_drawn).
fn is_hidden(scene: &Scene<'_>, frames: &[usize], object: &Object<'_>) -> bool {
    if scene.level.runs_legacy_frame_pass() {
        return partner(scene, frames, object, 1).is_none()
            && partner(scene, frames, object, -1).is_some();
    }
    object.flags.not_drawn
}

/// Which `'Q`' graph's table each object's weights would be looked up in, by object index.
///
/// Two selectors pick the motion record an object carries, and one of them is a level test
/// rather than a fact about the file.
///
/// * Below level 4, the per-frame pass walks each node's list and, for every `'Q`' graph it
///   meets, allocates a record, keeps it for the graph itself and hands the same one to every
///   other object *of that node* whose `H+0x22` equals a counter the node started at 0 and
///   that the pass raises per graph (`functions/0x100050a0.c:593-601`, counter reset per node
///   at `:74`). Since `'q`' clamps `H+0x22` to 7, a node's eighth graph and beyond donate to
///   nothing.
/// * Then, at every level, the sweep after the chain runs the other way: the first object
///   with no record, a non-zero `H+0x25` and a kind that is not 0 allocates one, and every
///   object the rest of the walk reaches that still has no record and carries the same byte
///   joins it and loses its byte (`:742-778`). The walk is node by node, draw list then side
///   list (`:712-717`, `:782-789`), so a group can straddle frames.
///
/// A shared record is only *useful* when the object that owns it is a kind-7 graph: that is
/// what makes the table (`functions/0x1000d130.c:26`, `:51`) and it is keyed per node
/// (`functions/0x1000fac0.c:119`), so the last loop matches each record against the tables
/// of the frame it would be looked up on, first table wins (`functions/0x1000e760.c:66-73`).
/// A group with no graph in it therefore reports nothing.
fn record_groups(
    scene: &Scene<'_>,
    timeline: &Timeline<'_>,
    moves_side: &[bool],
) -> Vec<Option<usize>> {
    let count = scene.objects.len();
    // Each object's record, identified by the object the allocation belongs to: two objects
    // share a record exactly when this says the same about both.
    let mut record: Vec<Option<usize>> = vec![None; count];
    if scene.level.runs_legacy_frame_pass() {
        for node in &timeline.frames {
            let mut counter = 0usize;
            for graph in &scene.objects[node.objects.clone()] {
                if Role::of(graph.kind_byte()) != Role::Graph {
                    continue;
                }
                record[graph.index] = Some(graph.index);
                for object in &scene.objects[node.objects.clone()] {
                    if usize::from(object.flags.graph_select) == counter {
                        record[object.index] = Some(graph.index);
                    }
                }
                counter += 1;
            }
        }
    }
    let order = sweep_order(scene, timeline, moves_side);
    for position in 0..order.len() {
        let index = order[position];
        let number = scene.objects[index].flags.time_number;
        // :742-743: no record yet, a number to group by, and not kind 0.
        if record[index].is_some() || number == 0 || scene.objects[index].kind_byte() == 0 {
            continue;
        }
        record[index] = Some(index);
        // :748-776. The pseudocode restarts the current node's list, so it revisits the
        // objects before the claimant too; those had their chance to claim and either took it
        // - so they have a record now and the join test at :757 refuses them - or were not
        // eligible, which the same test refuses. The later slice is therefore equivalent.
        for other in order[position + 1..].iter().copied() {
            if record[other].is_some() || scene.objects[other].kind_byte() == 0 {
                continue;
            }
            if scene.objects[other].flags.time_number == number {
                record[other] = Some(index);
            }
        }
    }
    let mut owner: Vec<Option<usize>> = vec![None; count];
    for node in &timeline.frames {
        let tables: Vec<usize> = scene.objects[node.objects.clone()]
            .iter()
            .filter(|object| {
                moves_side[object.index]
                    && Role::of(object.kind_byte()) == Role::Graph
                    && record[object.index].is_some()
            })
            .map(|object| object.index)
            .collect();
        for object in &scene.objects[node.objects.clone()] {
            let mine = record[object.index];
            owner[object.index] = mine.and_then(|mine| {
                tables
                    .iter()
                    .copied()
                    .find(|table| record[*table] == Some(mine))
            });
        }
    }
    owner
}

/// The order the evaluator's trailing sweep walks: frame by frame, draw list then side list.
///
/// The two lists keep creation order, so within a frame this is the scene's own object
/// order, partitioned by `moves_side` - which is what the evaluator's own split left behind
/// (`functions/0x100050a0.c:798-831`, walked at `:712-717` and `:782-789`). Objects no frame
/// claims are on no list and are never reached.
fn sweep_order(scene: &Scene<'_>, timeline: &Timeline<'_>, moves_side: &[bool]) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::with_capacity(scene.objects.len());
    for node in &timeline.frames {
        for to_side in [false, true] {
            for object in &scene.objects[node.objects.clone()] {
                if moves_side[object.index] == to_side {
                    order.push(object.index);
                }
            }
        }
    }
    order
}

/// The `'Q`' graph whose table an object's weights would be remapped through.
///
/// [`record_groups`] has already decided which graph a record belongs to and on which frame
/// it is stamped; this is the lookup's last step, refusing anything that is not a graph,
/// which `FUN_1000d130` also refuses before it builds a table
/// (`functions/0x1000d130.c:26`). No match is the plug-in's own "keep the weights" answer
/// (`functions/0x1000e760.c:71-73`, `:96`).
#[must_use]
fn graph_of<'a>(
    scene: &'a Scene<'_>,
    records: &[Option<usize>],
    object: &Object<'_>,
) -> Option<&'a Object<'a>> {
    let owner = records.get(object.index).copied().flatten()?;
    let graph = scene.objects.get(owner)?;
    (Role::of(graph.kind_byte()) == Role::Graph).then_some(graph)
}

/// The events this frame hands the host, in the order the plug-in reaches them: the frame
/// itself, then its label, then what its objects and its page declared.
fn events<'a>(scene: &'a Scene<'_>, timeline: &Timeline<'a>, frame: usize) -> Vec<PlayerEvent<'a>> {
    let mut events = Vec::new();
    let Some(node) = timeline.frames.get(frame) else {
        return events;
    };
    events.push(PlayerEvent::FrameShown {
        frame: node.index,
        hold_cs: node.hold_cs,
    });
    if let Some(text) = node.comment {
        events.push(PlayerEvent::Labelled { text });
    }
    for index in node.objects.clone() {
        let Some(object) = scene.objects.get(index) else {
            continue;
        };
        if let Some(command) = object.command {
            events.push(PlayerEvent::Command {
                object: index,
                code: command.code_for(scene.level),
                argument: command.para(),
            });
        }
    }
    for page in node.pages.clone() {
        let Some(page) = scene.pages.get(page) else {
            continue;
        };
        for resource in &page.resources {
            let Some(declared) = scene.resources.get(*resource) else {
                continue;
            };
            events.push(PlayerEvent::Resource {
                resource: *resource,
                kind: declared.kind,
                name: declared.name,
            });
        }
    }
    events
}
