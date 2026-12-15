// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The frame plan: which frame a moment lands on, what the pair walk made of the objects
//! on it, and what the frame hands the host to act on.
//!
//! Like `tests/scene.rs` this file has no Python oracle - `src/eva` never resolves a
//! key-frame pair - so every expectation here is a transcription of the plug-in with the
//! pseudocode line it came from, and the corpus tests at the end run the whole pipeline
//! over the real files and assert what must hold however the details come out. The
//! arithmetic under test is `FUN_100101c0`'s pair block, `FUN_1000b300`'s blend and
//! `FUN_1000fac0`'s clock; together they are why a plan, and not the scene, is where
//! interpolation lives.
//!
//! Three things are deliberately not asserted: what a `'Q`' motion graph's table does to a
//! weight ([`Needs::MotionTable`](evan_format::scene::Needs)), what a `'K`' gradient draws,
//! and what unit a frame's duration ticks in - open question 2 of `docs/STATUS.md`. None of
//! them changes the arithmetic of a plan once its offset is given, which is what these
//! tests pin down.

use std::path::PathBuf;

use evan_format::body::{Colour, Point, Rect};
use evan_format::plan::{
    frame_at, plan_at, plan_with, FramePlan, Item, PairFlag, PlayerEvent, Role, Timeline, Weights,
    BLEND_LIMIT, DEFAULT_HOLD_CS, WEIGHT_SCALE,
};
use evan_format::{Builder, Level, Policy, Record, Scene};

// ---- the fixtures --------------------------------------------------------------

/// A record that owns its body, so a fixture can be built as one `Vec`.
fn owned(tag: u8, attr: u8, body: &[u8]) -> Record<'static> {
    Record {
        offset: 0,
        tag,
        attr,
        body: Box::leak(body.to_vec().into_boxed_slice()),
    }
}

/// A b16 as the file holds it: big-endian.
fn b16(value: i16) -> [u8; 2] {
    value.to_be_bytes()
}

/// A record list you read as a file: `.line(0, &[(0, 0)]).page(10)`.
trait File {
    /// `'L`': a line on the vectors list, spliced at `position`.
    fn line(self, position: i16, points: &[(i16, i16)]) -> Self;
    /// `'Q`': a motion graph, spliced at `position`.
    fn graph(self, position: i16, points: &[(i16, i16)]) -> Self;
    /// `'T`': a string in a box.
    fn string(self, text: &[u8]) -> Self;
    /// `'G`': a placeholder standing for `kind` on that kind's list.
    fn placeholder(self, kind: u8, position: i16) -> Self;
    /// `'S`': the page's label.
    fn label(self, text: &[u8]) -> Self;
    /// `'D`': a command with the b16 argument the jump codes read.
    fn command(self, code: u8, argument: i16) -> Self;
    /// `'P`': the end of a page, held for `low` centiseconds.
    fn page(self, low: u8) -> Self;
}

impl File for Vec<Record<'static>> {
    fn line(mut self, position: i16, points: &[(i16, i16)]) -> Self {
        self.push(owned(b'L', points.len() as u8, &spliced(position, points)));
        self
    }

    fn graph(mut self, position: i16, points: &[(i16, i16)]) -> Self {
        // `'Q`' is `'L`' with a different LENGTH rule and a kind of its own
        // (`dispatcher:758-772`). Its attribute is the payload's length, of which the
        // builder makes `(attr - 2) / 4` stored points
        // (`functions/0x10007d30.c:42-45`), so it carries the link word's two bytes too.
        let attr = 2 + 4 * points.len();
        self.push(owned(b'Q', attr as u8, &spliced(position, points)));
        self
    }

    fn string(mut self, text: &[u8]) -> Self {
        // `'T`' is the link word, four words of box, and then the bytes
        // (`dispatcher:832-846`).
        let mut body = b16(0).to_vec();
        for edge in [0i16, 0, 100, 20] {
            body.extend_from_slice(&b16(edge));
        }
        body.extend_from_slice(text);
        self.push(owned(b'T', text.len() as u8, &body));
        self
    }

    fn placeholder(mut self, kind: u8, position: i16) -> Self {
        // `'G`' takes its list from the attribute and its splice position from the first
        // word; the kind byte never reaches the payload (`dispatcher:359-408`).
        self.push(owned(b'G', kind, &b16(position)));
        self
    }

    fn label(mut self, text: &[u8]) -> Self {
        self.push(owned(b'S', text.len() as u8, text));
        self
    }

    fn command(mut self, code: u8, argument: i16) -> Self {
        // The link word, the four words of rectangle, the code, and the code's own b16
        // (`functions/0x10008170.c:40-44`, `body.rs`'s `Command::para`).
        let mut body = Vec::new();
        for word in [0i16, 0, 0, 0, 0] {
            body.extend_from_slice(&b16(word));
        }
        body.push(code);
        body.extend_from_slice(&b16(argument));
        let len = body.len();
        self.push(owned(b'D', len as u8, &body));
        self
    }

    fn page(mut self, low: u8) -> Self {
        self.push(owned(b'P', 0, &[low]));
        self
    }
}

/// A `'L`'/`'Q`' payload: the splice position, then the points.
fn spliced(position: i16, points: &[(i16, i16)]) -> Vec<u8> {
    let mut body = b16(position).to_vec();
    for (x, y) in points {
        body.extend_from_slice(&b16(*x));
        body.extend_from_slice(&b16(*y));
    }
    body
}

/// The level every fixture declares, which is what nine of the thirteen corpus files do.
const AT: Level = Level(0x100);

fn build(records: Vec<Record<'static>>) -> Scene<'static> {
    // `'static` is how a test says the scene borrows nothing: every body here is copied
    // into the objects it makes.
    let mut builder = Builder::new(AT, Policy::default());
    for record in records {
        assert!(
            builder.push(&record),
            "the walk stopped at {:?}",
            record.tag as char
        );
    }
    builder.finish()
}

fn pt(x: i16, y: i16) -> Point {
    Point { x, y }
}

/// A line on each of three pages, chained, the pages held for 10 and 20 centiseconds: the
/// smallest file with a real key-frame pair in it. Frame 0 holds the first two pages, so
/// the first two lines share a frame and the third line is alone on frame 1.
fn chained() -> Scene<'static> {
    build(
        Vec::new()
            .line(0, &[(0, 0)])
            .page(10)
            .line(1, &[(256, 0)])
            .page(20)
            .line(1, &[(512, 0)]),
    )
}

/// The one item of a frame whose list named exactly one object.
fn only<'a>(plan: &'a FramePlan<'a>) -> &'a Item<'a> {
    assert_eq!(
        plan.items.len(),
        1,
        "expected one item, got {:?}",
        plan.items.len()
    );
    &plan.items[0]
}

// ---- the weights ---------------------------------------------------------------

#[test]
fn a_weight_always_splits_256_and_clamps_at_both_ends() {
    // `functions/0x100101c0.c:140-151`: the pair block's two weights are one number and
    // its complement, and the tail clamps before the store.
    assert_eq!(Weights::new(0).toward(), 0);
    assert_eq!(Weights::new(0).drawn(), WEIGHT_SCALE);
    assert_eq!(Weights::new(-1).toward(), 0, "below zero is zero");
    assert_eq!(Weights::new(257).toward(), 256, "and above 256 is 256");
    for toward in -300..=300 {
        let weights = Weights::new(toward);
        assert_eq!(weights.drawn() + weights.toward(), WEIGHT_SCALE);
    }
}

#[test]
fn a_midpoint_falls_on_the_drawn_side_because_the_plug_in_truncates() {
    // `functions/0x1000b300.c:40-41`: `(r + (r >> 31 & 0xff)) >> 8` is a divide by 256
    // that rounds towards zero, so an exact midpoint keeps the drawn value. A backend that
    // rounds to nearest is a unit away on half of all frames.
    let half = Weights::new(128);
    assert_eq!(half.blend(0, 1), 0, "the midpoint of 0 and 1 stays 0");
    assert_eq!(half.blend(1, 0), 0, "and so does the midpoint of 1 and 0");
    assert_eq!(half.blend(-1, 0), 0, "towards zero from below too");
    assert_eq!(half.blend(0, -1), 0);
    assert_eq!(half.blend(0, 3), 1, "1.5 truncates to 1");
    assert_eq!(Weights::new(129).blend(0, 3), 1);
    assert_eq!(Weights::new(86).blend(0, 3), 1, "1.008 truncates to 1");
    assert_eq!(Weights::new(85).blend(0, 3), 0, "0.996 truncates to 0");
    // Equal sides take the branch that skips the arithmetic, and the clamp with it.
    assert_eq!(half.blend(32_767, 32_767), 32_767);
}

#[test]
fn a_blend_clamps_at_32000_only_when_it_actually_blended() {
    // `functions/0x1000b300.c:36-38` returns the shared value before any clamp; `:43-45`
    // and `:54-62` clamp the blended one. Two stored coordinates can only exceed the limit
    // between `32000` and `32767`, so the clamp bites near the top of the range and the
    // weight that lands there is the plug-in's, not a rounding choice.
    assert_eq!(Weights::new(128).blend(32_767, 32_767), 32_767);
    assert_eq!(Weights::new(250).blend(32_767, 32_767), 32_767);
    assert_eq!(
        Weights::new(128).blend(32_767, 0),
        16_383,
        "half of it truncates"
    );
    assert_eq!(
        Weights::new(1).blend(32_767, 0),
        BLEND_LIMIT,
        "32639 clamps"
    );
    assert_eq!(Weights::new(1).blend(-32_768, 0), -BLEND_LIMIT);
    assert_eq!(
        Weights::new(255).blend(32_767, 0),
        127,
        "the far side's weight is a share"
    );
    assert_eq!(
        Weights::new(0).blend(32_767, 0),
        BLEND_LIMIT,
        "even alone it is clamped"
    );
}

#[test]
fn a_colour_blends_the_first_and_last_bytes_and_copies_the_middle_two() {
    // `functions/0x100132e0.c:90-104` with `FUN_1000afe0`: the byte blend floors at 0 and
    // saturates at 255 instead of clamping at 32000, and the middle two bytes come from the
    // drawn colour untouched.
    let drawn = Colour {
        r: 0,
        g: 200,
        b: 10,
        a: 0,
    };
    let toward = Colour {
        r: 255,
        g: 0,
        b: 250,
        a: 255,
    };
    let mixed = Weights::new(128).blend_colour(drawn, toward);
    assert_eq!(mixed.g, 200, "green is the drawn one's");
    assert_eq!(mixed.b, 10, "blue is the drawn one's");
    assert_eq!(mixed.r, 127, "127.5 truncates");
    assert_eq!(mixed.a, 127);
    // The byte form has no clamp to 32000, so 254 comes back as 254 - and the `== 255`
    // saturating branch is only reachable from the copy-the-drawn-byte branch, because a
    // blend of two bytes that differ cannot reach 255.
    let white = Colour {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    assert_eq!(Weights::new(1).blend_colour(white, drawn).r, 254);
    assert_eq!(Weights::new(1).blend_colour(white, white).r, 255, "copied");
    assert_eq!(
        Weights::new(255).blend_colour(white, drawn).r,
        0,
        "1 truncates to 0, which the `< 1` branch then floors at 0"
    );
}

#[test]
fn a_table_only_rewrites_a_weight_that_has_an_entry() {
    // `functions/0x1000e760.c:80-92`: 257 entries, index 0 to 256 inclusive, and a lookup
    // that misses leaves the pair block alone.
    let table: Vec<i16> = (0..=256).map(|i| (256 - i) as i16).collect();
    assert_eq!(Weights::new(0).remapped(&table).toward(), 256);
    assert_eq!(Weights::new(256).remapped(&table).toward(), 0);
    assert_eq!(Weights::new(128).remapped(&table).toward(), 128);
    assert_eq!(
        Weights::new(128).remapped(&table[..128]).toward(),
        128,
        "no entry, no change"
    );
}

#[test]
fn an_offset_off_the_front_of_the_frame_divides_an_unsigned_number() {
    // `functions/0x100101c0.c:108` divides the wrapped product as an `unsigned int`. An
    // offset before the earlier key frame makes that product negative, which to this
    // division is a number near 2^32, so what comes back depends on the divisor's size
    // rather than on the sign: a wide span jumps to the far key frame, a one-unit span
    // comes back above `i32::MAX` and the tail clamps it to 0.
    assert_eq!(Weights::between(0, 0, -1, 256).toward(), 256);
    assert_eq!(Weights::between(0, 0, -1, 1).toward(), 0);
    // The divisor's own clamp to 1 (`:101-104`) is what a zero span becomes.
    assert_eq!(Weights::between(0, 0, 1, 0).toward(), 256);
    assert_eq!(Weights::linear(0, 10).toward(), 0);
    assert_eq!(Weights::linear(5, 10).toward(), 128);
    assert_eq!(Weights::linear(10, 10).toward(), 256);
    // The `* 0x00ffffff` term is a subtraction in disguise, so the weight says how far
    // `named + offset` is past the earlier key frame: two frames of 10 give 256.
    assert_eq!(Weights::between(0, 20, 0, 10).toward(), 256);
    assert_eq!(Weights::between(10, 20, 5, 20).toward(), (15 * 256) / 20);
}

// ---- the timeline --------------------------------------------------------------

#[test]
fn every_page_but_the_last_ends_a_frame_and_the_first_frame_holds_two_pages() {
    let scene = chained();
    let timeline = Timeline::new(&scene);
    assert_eq!(scene.pages.len(), 3, "'P' twice and one page left open");
    assert_eq!(timeline.frames.len(), 2, "one frame per 'P'");
    assert_eq!(timeline.frames[0].pages, 0..2, "node 0 holds pages 0 and 1");
    assert_eq!(timeline.frames[1].pages, 2..3);
    // The duration is the 'P' that closed the page the node was made for.
    assert_eq!(timeline.frames[0].hold_cs, 10);
    assert_eq!(timeline.frames[1].hold_cs, 20);
    assert_eq!(timeline.frames[0].start_cs, 0);
    assert_eq!(
        timeline.frames[1].start_cs, 10,
        "the clock `FUN_1000fac0` carries"
    );
    assert_eq!(timeline.total_cs, 30);
    // And the objects: the clock was stamped into node 0 before page 1 was read, so page 1's
    // objects are on node 0 and node 1 gets page 2's (`functions/0x1000fac0.c:79-84`).
    assert_eq!(timeline.frames[0].objects, 0..2);
    assert_eq!(timeline.frames[1].objects, 2..3);
}

#[test]
fn a_file_that_never_wrote_a_page_record_is_one_frame_held_for_a_hundred() {
    let scene = build(Vec::new().line(0, &[(7, 7)]));
    let timeline = Timeline::new(&scene);
    assert_eq!(timeline.frames.len(), 1);
    // `functions/0x1000eba0.c:18-22`: the node keeps the duration its allocator left,
    // because no `'P`' ever stamped it.
    assert_eq!(timeline.frames[0].hold_cs, DEFAULT_HOLD_CS);
    assert_eq!(timeline.total_cs, DEFAULT_HOLD_CS);
    assert_eq!(frame_at(&scene, 50).map(|plan| plan.frame), Some(0));
    assert!(
        frame_at(&scene, DEFAULT_HOLD_CS).is_none(),
        "and then it is over"
    );
}

#[test]
fn a_moment_lands_on_a_frame_and_knows_how_far_into_it_it_is() {
    let scene = chained();
    let timeline = Timeline::new(&scene);
    for (time, frame, elapsed) in [(0, 0, 0), (9, 0, 9), (10, 1, 0), (29, 1, 19)] {
        let at = timeline.locate(time).expect("inside the file");
        assert_eq!((at.frame, at.elapsed_cs), (frame, elapsed), "at {time}");
        assert_eq!(at.hold_cs, if frame == 0 { 10 } else { 20 });
    }
    assert_eq!(timeline.locate(-1), None);
    assert_eq!(
        timeline.locate(30),
        None,
        "past the end is the caller's choice"
    );
    let held = timeline.locate_held(1000).expect("the last frame, held");
    assert_eq!(
        (held.frame, held.elapsed_cs),
        (1, 20),
        "filled out, not wrapped"
    );
}

#[test]
fn a_page_a_command_gated_adds_nothing_to_the_clock() {
    // `functions/0x1000fac0.c:162-165`: only a node whose `+0x1b` is 0 advances the clock,
    // and `+0x1b` is what code `0x10` stores in it (`docs/format/records.md`).
    let gated = build(
        Vec::new()
            .line(0, &[(0, 0)])
            .command(0x10, 0x20)
            .page(10)
            .line(1, &[(10, 0)])
            .page(20)
            .line(1, &[(20, 0)]),
    );
    let plain = build(
        Vec::new()
            .line(0, &[(0, 0)])
            .page(10)
            .line(1, &[(10, 0)])
            .page(20)
            .line(1, &[(20, 0)]),
    );
    let timeline = Timeline::new(&gated);
    assert_eq!(
        timeline.frames[0].gate, 1,
        "the page's command reached its node"
    );
    assert!(!timeline.frames[0].time_advances());
    assert_eq!(
        timeline.frames[1].start_cs, 0,
        "a gated frame takes no time, so the next one starts at once"
    );
    assert_eq!(timeline.total_cs, 20, "and the file is a frame shorter");
    assert_eq!(Timeline::new(&plain).total_cs, 30);
    assert!(Timeline::new(&plain).frames[0].time_advances());
    // A frame that moves no clock is never what a moment lands on.
    assert_eq!(timeline.locate(0).map(|at| at.frame), Some(1));
}

// ---- the pair walk -------------------------------------------------------------

#[test]
fn an_object_whose_chain_neighbour_is_on_its_own_frame_draws_alone() {
    let scene = chained();
    let plan = plan_with(&scene, 0, 5);
    let first = &plan.items[0];
    assert_eq!(first.named.index, 0);
    // The second line is on frame 0 too, so it is not one frame away and the walk refuses
    // it (`functions/0x100101c0.c:69-71`).
    assert_eq!(first.pair, PairFlag::Drawn);
    assert_eq!(first.drawn.index, 0);
    assert_eq!(
        first.toward.index, 0,
        "'drawn alone' copies the object into both slots of the block"
    );
    assert_eq!(first.weights.toward(), 0, "and the weight to 0 with it");
    assert_eq!(first.point(0), Some(pt(0, 0)), "so it draws where it is");
}

#[test]
fn a_key_frame_one_frame_away_is_a_pair_and_the_offset_says_where_between_them_it_is() {
    let scene = chained();
    // The weight is the offset over the two nodes' start times
    // (`functions/0x100101c0.c:100-108`), so the middle of frame 0 - 5 of its 10
    // centiseconds - is the middle of the pair.
    let plan = plan_with(&scene, 0, 5);
    let item = &plan.items[1];
    assert_eq!(item.named.index, 1, "the list named the second line");
    assert_eq!(item.pair, PairFlag::Pair);
    assert_eq!(item.weights.toward(), 128);
    assert_eq!(item.point(0), Some(pt(384, 0)), "midway from 256 to 512");
    assert_eq!(
        item.bounds(),
        Some(Rect {
            left: 384,
            top: 0,
            right: 384,
            bottom: 0
        })
    );
    // At each end of the frame the pair is one of its key frames exactly.
    assert_eq!(plan_with(&scene, 0, 0).items[1].point(0), Some(pt(256, 0)));
    assert_eq!(plan_with(&scene, 0, 10).items[1].point(0), Some(pt(512, 0)));
    // And the weight never goes backwards across the frame, which is the whole point.
    let weights: Vec<i32> = (0..=10)
        .map(|at| plan_with(&scene, 0, at).items[1].weights.toward())
        .collect();
    assert!(
        weights.windows(2).all(|pair| pair[1] >= pair[0]),
        "{weights:?}"
    );
}

#[test]
fn a_key_frame_two_frames_away_is_no_pair_and_the_chain_is_reported_as_cut() {
    // A placeholder-free gap of two frames: the walk only ever steps to the next node
    // (`functions/0x100101c0.c:69-71`), and the evaluator's sweep cuts the link it refused
    // (`functions/0x100050a0.c:737-741`).
    let scene = build(
        Vec::new()
            .line(0, &[(0, 0)])
            .page(10)
            .page(10)
            .page(10)
            .line(1, &[(100, 0)]),
    );
    let timeline = Timeline::new(&scene);
    assert_eq!(timeline.frames.len(), 3, "three 'P' records");
    assert_eq!(timeline.frames[0].objects, 0..1);
    assert_eq!(
        timeline.frames[1].objects,
        1..1,
        "an empty page makes an empty frame"
    );
    assert_eq!(timeline.frames[2].objects, 1..2);
    let plan = plan_with(&scene, 0, 5);
    assert_eq!(
        plan.cut_links, 1,
        "the object ahead is not on the next frame"
    );
    assert_eq!(plan.items[0].pair, PairFlag::Drawn);
    assert_eq!(
        plan.items[0].point(0),
        Some(pt(0, 0)),
        "so it draws where it is"
    );
    // The frame with nothing on it is still a frame, and still a plan.
    let empty = plan_with(&scene, 1, 0);
    assert!(empty.items.is_empty() && empty.side.is_empty());
    assert_eq!(empty.events.len(), 1, "the frame itself");
}

#[test]
fn a_placeholder_between_two_frames_carries_the_earlier_drawing_into_the_later() {
    let scene = build(
        Vec::new()
            .line(0, &[(0, 0)])
            .page(10)
            .page(10)
            .placeholder(2, 1)
            .page(10)
            .line(1, &[(100, 0)]),
    );
    let timeline = Timeline::new(&scene);
    assert_eq!(timeline.frames.len(), 3);
    // The placeholder is walked *through* (`functions/0x100101c0.c:58-62`, `:72`), so the
    // line on frame 0 pairs with the line on frame 2 across it.
    let plan = plan_with(&scene, 0, 5);
    let item = &plan.items[0];
    assert_eq!(item.pair, PairFlag::Pair, "the gap is bridged");
    assert_eq!(item.drawn.index, 0);
    assert_eq!(item.toward.index, 2);
    assert_eq!(
        item.weights.toward(),
        64,
        "5 of the 20 centiseconds between them"
    );
    assert_eq!(item.point(0), Some(pt(25, 0)));
    // The placeholder draws nothing itself, but its frame still names it and the walk
    // resolves it to the object behind it (`functions/0x100050a0.c:802-805`).
    let middle = plan_with(&scene, 1, 0);
    let ghost = only(&middle);
    assert_eq!(ghost.named.kind_byte(), 5);
    assert_eq!(ghost.role, Role::Shape, "resolved to the line behind it");
    assert_eq!(ghost.drawn.index, 0);
    assert_eq!(ghost.toward.index, 2);
    // The addend in the weight is the *named* object's node, and the object the frame named
    // here is the placeholder on the middle frame, so the same moment blends further along
    // than it does on frame 0: `node(named) - node(drawn)` of the span
    // (`functions/0x100101c0.c:106-108`).
    assert_eq!(ghost.weights.toward(), 128, "10 of the 20 centiseconds");
    assert_eq!(ghost.point(0), Some(pt(50, 0)));
}

#[test]
fn a_pair_needs_two_sides_of_the_same_kind() {
    // A line and a string one frame apart: both sides are found, and the kind test at
    // `functions/0x100101c0.c:99` falls back to drawing the earlier one.
    let scene = build(
        Vec::new()
            .line(0, &[(0, 0)])
            .page(10)
            .page(10)
            .line(1, &[(100, 0)])
            .page(10)
            .string(b"ab"),
    );
    let plan = plan_with(&scene, 2, 0);
    let last = plan
        .items
        .iter()
        .find(|item| item.named.kind_byte() == 3)
        .expect("the string");
    assert_eq!(last.pair, PairFlag::Drawn, "kinds differ, so no pair");
    assert_eq!(last.role, Role::Text);
    assert_eq!(last.point(0), last.named.point(0));
    // And the line, whose own frame is the one behind, is drawn alone too.
    let line = plan_with(&scene, 1, 0);
    assert_eq!(only(&line).pair, PairFlag::Drawn);
}

#[test]
fn an_object_with_nothing_behind_it_is_drawn_at_its_partner_s_coordinates() {
    // Pair flag 2: the forward walk found an object and the backward walk found none, so
    // both slots of the block point at the later one and the weight is 0
    // (`functions/0x100101c0.c:93-96`). Only a placeholder can be asked like this, because
    // the first thing the backward walk does to any other kind is name it
    // (`:58-61`).
    let scene = build(
        Vec::new()
            .line(0, &[(0, 0)])
            .page(10)
            .placeholder(2, 0)
            .page(10)
            .line(1, &[(100, 0)]),
    );
    let plan = plan_with(&scene, 0, 0);
    let ghost = plan
        .items
        .iter()
        .find(|item| item.named.kind_byte() == 5)
        .expect("the frame named the placeholder");
    assert_eq!(ghost.pair, PairFlag::Toward);
    assert_eq!(ghost.drawn.index, 2, "it drew the next frame's line");
    assert_eq!(
        ghost.weights.toward(),
        0,
        "weighted entirely on the drawn slot"
    );
    assert_eq!(ghost.point(0), Some(pt(100, 0)));
    assert_eq!(ghost.role, Role::Shape);
}

// ---- the plan ------------------------------------------------------------------

#[test]
fn a_frame_hands_out_one_item_per_object_of_its_own_pages() {
    let scene = chained();
    let timeline = Timeline::new(&scene);
    for node in &timeline.frames {
        let plan = plan_with(&scene, node.index, 0);
        assert_eq!(
            plan.walked().count() + plan.hidden,
            node.objects.len(),
            "frame {}: an object that is neither drawn nor hidden",
            node.index
        );
        for item in plan.walked() {
            assert!(
                node.objects.contains(&item.named.index),
                "frame {}: item {} is not one of its objects",
                node.index,
                item.named.index
            );
            assert_eq!(item.points().len(), item.drawn.point_count());
            assert_eq!(item.weights.drawn() + item.weights.toward(), WEIGHT_SCALE);
        }
    }
}

#[test]
fn a_pair_with_fewer_points_on_the_far_side_keeps_the_drawn_tail() {
    // `functions/0x1000b300.c:23-32` copies the record of whichever side exists, so a short
    // partner leaves the tail of the drawn shape alone - and the loop is driven by the drawn
    // side's count (`functions/0x100137d0.c:56-80`), so a long partner adds nothing.
    let scene = build(
        Vec::new()
            .line(0, &[(0, 0)])
            .page(10)
            .line(1, &[(0, 0), (0, 10)])
            .page(10)
            .line(1, &[(100, 0)]),
    );
    let plan = plan_with(&scene, 0, 5);
    let item = &plan.items[1];
    assert_eq!(item.pair, PairFlag::Pair);
    let points = item.points();
    assert_eq!(points.len(), 2, "the drawn object's count rules");
    assert_eq!(points[0], pt(50, 0), "both sides have this one");
    assert_eq!(points[1], pt(0, 10), "the far side ran out, so no blend");
    assert_eq!(item.point(2), None);
}

#[test]
fn a_graph_is_walked_after_the_draw_list_and_not_with_it() {
    // A `'Q`' graph is moved out of the frame's draw list
    // (`functions/0x100050a0.c:806-815`) and the draw path walks the side list after the
    // draw list (`functions/0x100162b0.c:116-165`).
    let scene = build(
        Vec::new()
            .line(0, &[(0, 0)])
            // A graph needs two interior points: the builder refuses fewer than two
            // stored points (`functions/0x10007d30.c:42-45`).
            .graph(1, &[(0, 0), (2, 3), (5, 7), (9, 9)])
            .page(10)
            .page(10)
            .line(1, &[(10, 0)]),
    );
    let plan = plan_with(&scene, 0, 0);
    assert_eq!(
        plan.items.iter().map(|item| item.role).collect::<Vec<_>>(),
        vec![Role::Shape],
        "the draw list, in the order the frame holds it"
    );
    assert_eq!(
        plan.side.iter().map(|item| item.role).collect::<Vec<_>>(),
        vec![Role::Graph],
        "the side list, after it"
    );
    assert_eq!(plan.graphs().count(), 1);
    assert_eq!(
        plan.walked()
            .map(|item| item.named.index)
            .collect::<Vec<_>>(),
        vec![0, 1],
        "and both of them, in the plug-in's order"
    );
}

#[test]
fn the_events_are_the_frame_then_its_label_then_its_command() {
    let scene = build(
        Vec::new()
            .line(0, &[(0, 0)])
            .label(b"\x82\xa0")
            .command(0x0f, 0x20)
            .page(10)
            .line(1, &[(10, 0)])
            .page(10)
            .line(1, &[(20, 0)]),
    );
    let plan = plan_with(&scene, 0, 0);
    assert_eq!(
        plan.events.first(),
        Some(&PlayerEvent::FrameShown {
            frame: 0,
            hold_cs: 10
        }),
        "a host that owns a clock needs the frame first"
    );
    assert!(
        plan.events
            .contains(&PlayerEvent::Labelled { text: b"\x82\xa0" }),
        "{:?}",
        plan.events
    );
    assert!(
        plan.events.iter().any(|event| matches!(
            event,
            PlayerEvent::Command {
                code: 0x0f,
                argument: Some(0x20),
                ..
            }
        )),
        "{:?}",
        plan.events
    );
    // A label belongs to one page, so the frame after it has its own list of events.
    let next = plan_with(&scene, 1, 0);
    assert_eq!(
        next.events,
        vec![PlayerEvent::FrameShown {
            frame: 1,
            hold_cs: 10
        }],
        "the second page said nothing"
    );
}

#[test]
fn a_frame_the_file_does_not_have_is_a_plan_with_nothing_on_it() {
    let scene = chained();
    let plan = plan_with(&scene, 99, 3);
    assert_eq!(plan.frame, 99);
    assert_eq!(plan.elapsed_cs, 3, "the caller's own count survives");
    assert_eq!(plan.hold_cs, 0);
    assert!(plan.items.is_empty() && plan.side.is_empty() && plan.events.is_empty());
    assert_eq!(plan.hidden, 0);
    assert_eq!(plan.frame_of(&Timeline::new(&scene)), None);
}

#[test]
fn a_plan_and_a_timeline_agree_about_the_same_moment() {
    let scene = chained();
    let timeline = Timeline::new(&scene);
    let at = timeline.locate(15).expect("frame 1");
    let plan = plan_at(&scene, &at);
    assert_eq!(plan.frame, 1);
    assert_eq!(plan.elapsed_cs, 5);
    assert_eq!(plan.hold_cs, 20);
    assert_eq!(plan.start_cs, 10);
    assert_eq!(plan.frame_of(&timeline).map(|node| node.hold_cs), Some(20));
    // The one-argument spelling goes through the same arithmetic.
    assert_eq!(
        frame_at(&scene, 15).map(|plan| plan.items.len()),
        Some(plan.items.len())
    );
}

// ---- the corpus ----------------------------------------------------------------

/// Every `.eva` in the corpus directory; a machine without them runs nothing here.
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

fn build_file(path: &std::path::Path) -> Scene<'static> {
    let data = std::fs::read(path).expect("readable");
    let stream = evan_format::parse(&data).expect("parsable");
    let records: Vec<Record<'static>> = stream
        .records()
        .iter()
        .map(|record| Record {
            offset: record.offset,
            tag: record.tag,
            attr: record.attr,
            body: Box::leak(record.body.to_vec().into_boxed_slice()),
        })
        .collect();
    let mut builder = Builder::new(Level(0x100), Policy::default());
    for record in &records {
        if !builder.push(record) {
            break;
        }
    }
    builder.finish()
}

/// The name a failing corpus assertion can be recognised by.
fn name_of(path: &std::path::Path) -> String {
    path.file_name()
        .expect("name")
        .to_string_lossy()
        .into_owned()
}

#[test]
fn every_sample_has_a_frame_for_every_page_it_closed() {
    let mut checked = 0;
    for path in present() {
        let what = name_of(&path);
        let scene = build_file(&path);
        let timeline = Timeline::new(&scene);
        checked += 1;
        if scene.pages.is_empty() {
            assert!(timeline.frames.is_empty(), "{what}: a frame with no page");
            continue;
        }
        assert_eq!(
            timeline.frames.len(),
            scene.pages.len() - 1,
            "{what}: one frame per 'P'"
        );
        // The frames' object ranges partition the file: every object is on exactly one
        // frame, which is what `object_frames` and both partner tests rely on.
        let mut covered = vec![0usize; scene.objects.len()];
        for node in &timeline.frames {
            assert_eq!(
                node.pages.end - node.pages.start,
                if node.index == 0 { 2 } else { 1 },
                "{what}: frame {} holds {} pages",
                node.index,
                node.pages.end - node.pages.start
            );
            for index in node.objects.clone() {
                covered[index] += 1;
            }
        }
        assert!(
            covered.iter().all(|hits| *hits == 1),
            "{what}: an object on {} frames at once",
            covered.iter().max().unwrap_or(&0)
        );
        assert_eq!(
            timeline
                .frames
                .iter()
                .map(|node| node.objects.len())
                .sum::<usize>(),
            scene.objects.len(),
            "{what}: the frames do not cover the file"
        );
    }
    assert!(checked > 0, "no samples to check");
}

#[test]
fn every_pair_of_every_sample_is_a_step_forward_on_the_file_s_own_clock() {
    let mut pairs = 0;
    for path in present() {
        let what = name_of(&path);
        let scene = build_file(&path);
        let timeline = Timeline::new(&scene);
        let frames = timeline.object_frames();
        for node in &timeline.frames {
            let plan = plan_with(&scene, node.index, node.hold_cs / 2);
            assert_eq!(plan.hidden, 0, "{what}: nothing sets H+0x24 in a real file");
            assert_eq!(
                plan.walked().count(),
                node.objects.len(),
                "{what}: frame {} lost an object",
                node.index
            );
            for item in plan.walked() {
                assert_eq!(
                    item.weights.drawn() + item.weights.toward(),
                    WEIGHT_SCALE,
                    "{what}"
                );
                assert_eq!(item.points().len(), item.drawn.point_count(), "{what}");
                if item.pair != PairFlag::Pair {
                    continue;
                }
                pairs += 1;
                let here = frames[item.named.index];
                let toward = item.toward;
                assert!(
                    frames[toward.index] > here,
                    "{what}: frame {} paired {} with an object on frame {}",
                    here,
                    item.named.index,
                    frames[toward.index]
                );
            }
        }
    }
    assert!(pairs > 0, "no real pair anywhere in the corpus");
}

#[test]
fn every_sample_survives_being_planned_at_every_offset_of_a_frame() {
    // The offsets a caller can honestly hand the core, and the ones it cannot: the
    // plug-in's arithmetic wraps or divides a huge unsigned number there, and neither is
    // allowed to be a panic or a weight outside the clamp.
    for path in present() {
        let what = name_of(&path);
        let scene = build_file(&path);
        let timeline = Timeline::new(&scene);
        for node in &timeline.frames {
            let hold = node.hold_cs.max(1);
            for offset in [0, 1, hold / 2, hold, hold + 1, -1, i32::MIN, i32::MAX] {
                let plan = plan_with(&scene, node.index, offset);
                assert_eq!(plan.frame, node.index, "{what}: frame {}", node.index);
                for item in plan.walked() {
                    assert!(
                        (0..=WEIGHT_SCALE).contains(&item.weights.toward()),
                        "{what}: offset {offset} produced a weight of {}",
                        item.weights.toward()
                    );
                    let _ = item.points();
                    let _ = item.bounds();
                    let _ = item.colours();
                    let _ = item.needs();
                }
            }
        }
    }
}

#[test]
fn the_clock_a_plan_sees_is_the_sum_of_the_holds_before_it() {
    let mut checked = 0;
    for path in present() {
        let what = name_of(&path);
        let scene = build_file(&path);
        let timeline = Timeline::new(&scene);
        let mut clock = 0;
        let mut last_shown = None;
        for node in &timeline.frames {
            assert_eq!(node.start_cs, clock, "{what}: frame {}", node.index);
            if node.time_advances() {
                clock += node.hold_cs;
            }
            // The last frame that contains a moment at all: `locate` skips a frame held for
            // nothing and a frame that moves no clock, and so does the plug-in's own clock,
            // which never stops on a frame with no time in it.
            if node.time_advances() && node.hold_cs > 0 {
                last_shown = Some(node.index);
            }
        }
        assert_eq!(timeline.total_cs, clock, "{what}: the file's own length");
        checked += 1;
        if clock > 0 {
            if let Some(wanted) = last_shown {
                let at = timeline.locate(clock - 1).expect("the file's last moment");
                assert_eq!(
                    at.frame, wanted,
                    "{what}: its last moment is in its last frame"
                );
            }
        }
    }
    assert!(checked > 0, "no samples to check");
}
