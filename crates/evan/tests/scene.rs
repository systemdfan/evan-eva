// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The scene layer: what each record does to the object it names, and what the
//! page looks like after a run of them.
//!
//! There is no Python oracle for this. `src/eva` reads and decodes; it never
//! builds objects, so nothing here can be checked by comparing two
//! implementations. Instead every test below is a line-by-line transcription of
//! the plug-in's own behaviour, with the pseudocode line it came from, and the
//! corpus tests at the end run the builder over the real files and assert the
//! invariants that must hold however the details come out. When a number here and
//! the plug-in disagree, the plug-in is right and this file is the thing to fix.
//!
//! Three behaviours are deliberately *not* asserted because they are still open
//! in `docs/STATUS.md`: what a `'K`' gradient draws, what pixel format a `'b`'
//! blob holds, and the frames-per-second a duration is measured in. None of them
//! change what the scene holds.

use std::path::PathBuf;

use evan_format::body::Point;
use evan_format::scene::{off, Needs};
use evan_format::{Builder, Kind, Level, List, Object, PageSize, Policy, Record, Scene};

/// A record that was not read from a file. The offsets are all 0 because nothing
/// in the scene layer uses one; see `tests/typed.rs` for the tests that do.
fn record(tag: u8, attr: u8, body: &[u8]) -> Record<'_> {
    Record {
        offset: 0,
        tag,
        attr,
        body,
    }
}

/// A b16 as the file holds it: big-endian (`docs/format/framing.md`).
fn b16(value: i16) -> [u8; 2] {
    value.to_be_bytes()
}

/// A point as the file holds it.
fn point(x: i16, y: i16) -> Vec<u8> {
    let mut out = b16(x).to_vec();
    out.extend_from_slice(&b16(y));
    out
}

/// A point list, which is what most of the creating records carry after a b16.
fn points(list: &[(i16, i16)]) -> Vec<u8> {
    list.iter().flat_map(|(x, y)| point(*x, *y)).collect()
}

/// A `'L`' record: the list position, then the points. Its attribute is the
/// point count, which is also what sizes the struct (`dispatcher:631-641`).
fn vector(position: u16, list: &[(i16, i16)]) -> Vec<u8> {
    let mut out = b16(position as i16).to_vec();
    out.extend_from_slice(&points(list));
    out
}

/// The level every test uses: `0x100`, which is what every corpus file declares,
/// so nothing here depends on a level-dependent branch.
const AT: Level = Level(0x100);

/// A builder with the default policy - driver mode 0, and a caller that has a
/// container to attach objects to, which is what makes the chain walk answer.
fn new_builder() -> Builder<'static> {
    // The scene never has to borrow anything from the records a test hands it, and
    // `'static` is how a test says that: no string in these bodies is kept.
    Builder::new(AT, Policy::default())
}

/// Pushes records and finishes, failing at the first one the plug-in would stop
/// the whole walk for.
fn build_from<'a>(builder: &mut Builder<'a>, records: &[Record<'a>]) {
    for record in records {
        let tag = record.tag;
        assert!(
            builder.push(record),
            "the walk stopped at {:?} at offset 0x{tag:x}",
            tag as char
        );
    }
}

/// The page's object, of a one-object scene.
fn only<'a, 'b>(scene: &'a Scene<'b>) -> &'a Object<'b> {
    assert_eq!(scene.objects.len(), 1, "expected exactly one object");
    &scene.objects[0]
}

/// A point, spelled the way the crate spells it.
fn pt(x: i16, y: i16) -> Point {
    Point { x, y }
}

// ---- the lists and the chain ---------------------------------------------------

#[test]
fn a_vector_joins_the_vector_list_and_becomes_the_head() {
    let body = vector(0, &[(10, 20), (30, 40)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 2, &body)]);
    let scene = builder.finish();

    assert_eq!(only(&scene).kind, Kind::Vector);
    assert_eq!(only(&scene).list, List::Vectors);
    assert_eq!(scene.head(List::Vectors), Some(0));
    // A position of 0 splices in front of nothing: `FUN_10003b50.c:14-19` walks
    // `position - 1` steps and gives up, so there is no chain neighbour.
    assert_eq!(only(&scene).chain_prev, None);
    assert_eq!(only(&scene).position, 0);
    assert_eq!(scene.at_position(List::Vectors, 1), Some(0));
    assert_eq!(scene.at_position(List::Vectors, 2), None);
}

#[test]
fn the_newest_object_is_the_head_even_when_a_splice_skipped_past_it() {
    // Three `'L`' records naming position 2: the second splices in front of the
    // first, and the third splices in front of whatever is second - so the list
    // order and the creation order part company, which is why [`Scene::heads`]
    // stores the head rather than deriving it from the objects.
    let a = vector(0, &[(0, 0)]);
    let b = vector(2, &[(1, 1)]);
    let c = vector(2, &[(2, 2)]);
    let mut builder = new_builder();
    build_from(
        &mut builder,
        &[
            record(b'L', 1, &a),
            record(b'L', 1, &b),
            record(b'L', 1, &c),
        ],
    );
    let scene = builder.finish();

    // The head is the last one created, because `dispatcher:643-644` prepends
    // before the splice's own insert can be undone by anything.
    assert_eq!(scene.head(List::Vectors), Some(2));
    // And position 1 is the newest, so it is the one that got prepended last.
    assert_eq!(scene.at_position(List::Vectors, 1), Some(2));
}

#[test]
fn a_spliced_object_takes_the_object_it_landed_in_front_of_as_its_style_source() {
    // This is the whole reason inheritance is interesting: a position is not an
    // index into the file, it is a request to sit next to something.
    let a = vector(0, &[(0, 0)]);
    let b = vector(1, &[(1, 1)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &a)]);
    // `'w`': the whole style word, taken from the attribute and written as a u16 at
    // `S+0x02`; a lowercase tag carries no payload at all (`dispatcher:1002-1011`).
    build_from(&mut builder, &[record(b'w', 0x41, &[])]);
    build_from(&mut builder, &[record(b'L', 1, &b)]);
    let scene = builder.finish();

    assert_eq!(scene.objects[0].u16(off::vector::STYLE), Some(0x0041));
    assert_eq!(scene.objects[1].chain_prev, Some(0));
    assert_eq!(scene.objects[1].inherits_from, Some(0));
    assert_eq!(
        scene.objects[1].u16(off::vector::STYLE),
        Some(0x0041),
        "the spliced object should have inherited the style word"
    );
}

#[test]
fn a_position_beyond_the_list_splices_nothing() {
    let a = vector(0, &[(0, 0)]);
    let b = vector(9, &[(1, 1)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &a), record(b'L', 1, &b)]);
    let scene = builder.finish();

    // `FUN_10003b50.c:20-27` walks off the end and inserts nothing; the object is
    // still on the list, just at the head.
    assert_eq!(scene.objects[1].chain_prev, None);
    assert_eq!(scene.head(List::Vectors), Some(1));
}

#[test]
fn the_cast_list_and_the_vector_list_are_separate() {
    let cast = cast_record();
    let line = vector(0, &[(0, 0)]);
    let mut builder = new_builder();
    build_from(
        &mut builder,
        &[record(b'A', 1, &cast), record(b'L', 1, &line)],
    );
    let scene = builder.finish();

    assert_eq!(scene.objects[0].kind, Kind::Cast);
    assert_eq!(scene.head(List::Casts), Some(0));
    assert_eq!(scene.head(List::Vectors), Some(1));
    assert_eq!(scene.at_position(List::Casts, 1), Some(0));
}

// ---- inheritance -------------------------------------------------------------

#[test]
fn the_first_object_of_a_kind_gets_the_plug_in_default_style() {
    let body = vector(0, &[(0, 0)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &body)]);
    let scene = builder.finish();
    let object = only(&scene);

    // `functions/0x10008730.c:57-65`: `0x0040`, and both shape bytes 0.
    assert_eq!(object.u16(off::vector::STYLE), Some(0x0040));
    assert_eq!(object.byte(off::vector::SHAPE), Some(0));
    assert_eq!(object.byte(off::vector::SHAPE_AGAIN), Some(0));
    assert_eq!(object.inherits_from, None);
}

#[test]
fn a_vector_inherits_from_the_newest_of_its_own_kind_on_the_list() {
    // No splice here: both records name position 0, so the chain walk finds
    // nothing and `FUN_10008730.c:51-55` has to search the list. This is the
    // common case in the corpus, where 1 333 of the 1 578 `'L`' records carry
    // position 0.
    let a = vector(0, &[(0, 0)]);
    let b = vector(0, &[(1, 1)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &a)]);
    build_from(&mut builder, &[record(b't', 7, &[0])]);
    build_from(&mut builder, &[record(b'L', 1, &b)]);
    let scene = builder.finish();

    assert_eq!(scene.objects[0].byte(off::vector::SHAPE), Some(7));
    assert_eq!(scene.objects[1].chain_prev, None);
    assert_eq!(scene.objects[1].inherits_from, Some(0));
    assert_eq!(scene.objects[1].byte(off::vector::SHAPE), Some(7));
}

#[test]
fn inheritance_carries_the_colour_block_too_and_one_byte_further_than_it_is_wide() {
    // `'X`' writes twelve colour bytes; `FUN_10003df0.c:32-36` copies *sixteen*,
    // because it moves four words and the fourth one's last byte is past what the
    // reader can name as a colour.
    let a = vector(0, &[(0, 0), (1, 1)]);
    let b = vector(0, &[(2, 2), (3, 3)]);
    let colours = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 2, &a)]);
    build_from(&mut builder, &[record(b'X', 0x80, &colours)]);
    build_from(&mut builder, &[record(b'L', 2, &b)]);
    let scene = builder.finish();

    let from = &scene.objects[0];
    let to = &scene.objects[1];
    assert_eq!(from.byte(off::vector::COLOURS), Some(0x80));
    assert_eq!(
        to.byte(off::vector::COLOURS + 15),
        from.byte(off::vector::COLOURS + 15),
        "the sixteenth byte of the block has to come across with the rest"
    );
    assert_eq!(to.colours(), from.colours());
}

#[test]
fn a_copy_repeats_the_style_bytes_without_saying_it_inherited_anything() {
    // `dispatcher:987-1001` passes 0 as `FUN_10008730`'s third argument, so the
    // style body is not copied - yet the object's bytes are the source's bytes
    // anyway, because they came along with the whole struct. What the copy does
    // take through inheritance is the two header flags (`0x10008730.c:29-47`).
    let a = vector(0, &[(0, 0)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &a)]);
    build_from(&mut builder, &[record(b't', 5, &[0])]);
    build_from(&mut builder, &[record(b's', 1, &[])]);
    let scene = builder.finish();

    assert_eq!(scene.objects.len(), 2);
    assert_eq!(scene.objects[1].copy_of, Some(0));
    assert_eq!(scene.objects[1].inherits_from, None);
    assert_eq!(scene.objects[1].storage, scene.objects[0].storage);
    assert_eq!(scene.objects[1].flags, scene.objects[0].flags);
    assert_eq!(scene.objects[1].byte(off::vector::SHAPE), Some(5));
}

#[test]
fn a_digit_clears_the_current_object_and_every_attribute_after_it_lands_nowhere() {
    let a = vector(0, &[(0, 0)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &a)]);
    assert_eq!(builder.scene().current, Some(0));
    build_from(&mut builder, &[record(b'1', 0, &[])]);
    assert_eq!(builder.scene().current, None);
    // `'q`' after it has nothing to apply to.
    build_from(&mut builder, &[record(b'q', 3, &[])]);
    let scene = builder.finish();

    assert_eq!(scene.dropped.no_target, 1);
    assert_eq!(only(&scene).flags.graph_select, 0);
    assert_eq!(only(&scene).attributes, 0);
}

#[test]
fn an_attribute_for_a_kind_the_object_is_not_is_counted_and_changes_nothing() {
    // `'a`' is a kind-3 byte (`dispatcher:881-890`), so on a polyline it is spent.
    let a = vector(0, &[(0, 0)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &a)]);
    build_from(&mut builder, &[record(b'a', 3, &[])]);
    let scene = builder.finish();

    assert_eq!(scene.dropped.unmodelled, 1);
    assert_eq!(only(&scene).attributes, 0);
}

#[test]
fn patch_shape_is_two_writes_and_keeps_the_bits_the_previous_style_byte_had() {
    // `'d`' stores its attribute and then folds a mask into the byte below it,
    // preserving the low five bits (`dispatcher:915-945`). A `'t`' first is what
    // makes the preserving visible.
    let a = vector(0, &[(0, 0)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &a)]);
    build_from(&mut builder, &[record(b't', 0x1f, &[0])]);
    build_from(&mut builder, &[record(b'd', 7, &[])]);
    let scene = builder.finish();
    let object = only(&scene);

    assert_eq!(object.byte(off::vector::SHAPE_AGAIN), Some(7));
    assert_eq!(object.byte(off::vector::SHAPE), Some(0x80 | 0x1f));
}

#[test]
fn patch_shape_above_ten_stores_zero_and_folds_nothing() {
    let a = vector(0, &[(0, 0)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &a)]);
    build_from(&mut builder, &[record(b't', 0x1f, &[0])]);
    build_from(&mut builder, &[record(b'd', 11, &[])]);
    let scene = builder.finish();
    let object = only(&scene);

    assert_eq!(object.byte(off::vector::SHAPE_AGAIN), Some(0));
    assert_eq!(object.byte(off::vector::SHAPE), Some(0x1f));
}

#[test]
fn recolouring_copies_the_style_out_of_the_vector_list_by_position() {
    // `'r`' is the one attribute that names an object rather than following the
    // current one: the vector list, position `attr` (`dispatcher:965-986`,
    // `functions/0x10003da0.c`).
    let a = vector(0, &[(0, 0)]);
    let b = vector(0, &[(1, 1)]);
    let colours = [0xf0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &a)]);
    build_from(&mut builder, &[record(b'X', 0x0f, &colours)]);
    build_from(&mut builder, &[record(b'L', 1, &b)]);
    // The newest vector is at position 1, the styled one at position 2.
    build_from(&mut builder, &[record(b'r', 2, &[])]);
    let scene = builder.finish();

    assert_eq!(scene.objects[1].byte(off::vector::COLOURS), Some(0x0f));
    assert_eq!(
        scene.objects[0].byte(off::vector::COLOURS),
        Some(0x0f),
        "position 2 is the styled object, which is the one that should have been copied"
    );
    assert_eq!(scene.objects[1].colours(), scene.objects[0].colours());
}

#[test]
fn a_colour_block_is_eleven_bytes_and_not_a_string() {
    // The handler used the payload-as-a-string accessor, which ends at the first `0x00`, and
    // a colour block's zero byte is the ordinary case: a zero channel. The plug-in moves the
    // eleven bytes one at a time (`functions/0x100044d0.c:31-43`), so all twelve land, and a
    // reader that lost the last ten would draw a page of black pens.
    let shape = vector(0, &[(0, 0)]);
    // Chosen so the two repairs the handler does below level `0x101` are no-ops: the block's
    // fourth and eighth bytes are both zero, and the object is a vector, not text.
    let colours: [u8; 11] = [
        0x12, 0x34, 0x00, 0x00, 0xff, 0xff, 0x00, 0xff, 0x00, 0x00, 0x02,
    ];
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &shape)]);
    build_from(&mut builder, &[record(b'X', 0x80, &colours)]);
    let scene = builder.finish();

    let (fill, second, pen) = scene.objects[0].colours().expect("a vector has colours");
    assert_eq!(
        (fill.r, fill.g, fill.b, fill.a),
        (0x80, 0x12, 0x34, 0),
        "the attribute is the block's first byte, so the fill starts there"
    );
    assert_eq!(
        (second.r, second.g, second.b, second.a),
        (0, 0xff, 0xff, 0),
        "the second reference survives the zero byte"
    );
    assert_eq!(
        (pen.r, pen.g, pen.b, pen.a),
        (0xff, 0, 0, 2),
        "and so does the pen, with its style bucket"
    );
    assert_eq!(scene.objects[0].byte(off::vector::COLOURS + 11), Some(0x02));
}

// ---- creating records --------------------------------------------------------

/// The smallest legal `'A`' body: a position, then every field `FUN_10004670` reads.
/// Its length is the record's attribute, so a body with anything missing decodes as raw
/// bytes and builds no object at all (`docs/format/records.md`).
fn cast_record() -> Vec<u8> {
    let mut out = b16(0).to_vec(); // the list position
    out.push(2); // the key-frame count, which sizes the struct
    out.extend_from_slice(&b16(7)); // the bitmap's number
    out.push(3); // motion
    out.push(1); // deepest layer
    out.extend_from_slice(&b16(30)); // u
    out.extend_from_slice(&b16(40)); // v
    out.extend_from_slice(&b16(50)); // x
    out.extend_from_slice(&b16(60)); // y
    out.extend_from_slice(&b16(70)); // r
    out.extend_from_slice(&b16(80)); // wd
    out.extend_from_slice(&b16(90)); // hd
    for angle in [3_600i32, -7_200, 1_800] {
        out.extend_from_slice(&angle.to_be_bytes());
    }
    out
}

/// The smallest legal `'T`' body: a position, the box, then the name. A `'T`' payload's
/// length *is* the attribute, so a caller that hands over three bytes hands over a record
/// the reader cannot decode.
fn text_record(name: &[u8], rect: (i16, i16, i16, i16)) -> Vec<u8> {
    let mut out = b16(0).to_vec();
    for value in [rect.0, rect.1, rect.2, rect.3] {
        out.extend_from_slice(&b16(value));
    }
    out.extend_from_slice(name);
    out
}

#[test]
fn a_cast_keeps_its_own_angles_and_needs_the_caller_to_turn_them_into_corners() {
    let body = cast_record();
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'A', 1, &body)]);
    let scene = builder.finish();
    let object = only(&scene);

    assert_eq!(object.kind, Kind::Cast);
    assert_eq!(object.stored_count(), Some(2));
    // The point view is `count + 4`, and its first three entries are not key frames:
    // the view starts at `S+0x5d`, three entries before the array `'L`' fills at
    // `S+0x6c` (`functions/0x1000b840.c:77-80`, `functions/0x10006110.c:651-652`).
    assert_eq!(object.point_count(), 6);
    assert_eq!(object.point(3), Some(pt(0, 0)), "no key frame was supplied");
    assert_eq!(object.point(6), None);
    assert_eq!(object.needs(), Some(Needs::CastCorners));
    assert!(object.cast_corners.is_none());
    // AT is `0x100`, at or above the `0x92` the plug-in stops computing corners.
    assert!(!AT.computes_cast_corners());
}

#[test]
fn a_line_after_a_cast_fills_the_cast_and_leaves_the_cast_current() {
    // `dispatcher:648-664`: the points go into the cast at `S+0x6c`, the marker
    // object gets no struct, and the case never reaches `FUN_10008730`.
    let cast = cast_record();
    let keys = vector(0, &[(7, 8), (9, 10), (11, 12), (13, 14)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'A', 1, &cast)]);
    build_from(&mut builder, &[record(b'L', 4, &keys)]);
    let scene = builder.finish();

    assert_eq!(scene.objects.len(), 2);
    assert_eq!(scene.objects[1].kind, Kind::Continuation);
    assert_eq!(scene.objects[1].storage.len(), 0, "kind 0x11 has no struct");
    assert_eq!(scene.objects[1].link_target, Some(0));
    assert_eq!(scene.objects[1].list, List::Vectors);
    // Two key frames were wanted (`S+0x5c` + 1) and four were offered; the array
    // starts at the fourth entry of the point view.
    assert_eq!(scene.objects[0].point(3), Some(pt(7, 8)));
    assert_eq!(scene.objects[0].point(4), Some(pt(9, 10)));
    assert_eq!(scene.dropped.short_continuations, 0);
}

#[test]
fn a_line_after_a_cast_reports_a_short_key_frame_run() {
    let cast = cast_record();
    let keys = vector(0, &[(7, 8)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'A', 1, &cast)]);
    build_from(&mut builder, &[record(b'L', 2, &keys)]);
    let scene = builder.finish();

    assert_eq!(scene.dropped.short_continuations, 1);
    assert_eq!(scene.objects[0].point(3), Some(pt(7, 8)));
    // The plug-in would have read straight on through whatever followed the record;
    // the core stops at the end of the payload and leaves the rest zeroed.
    assert_eq!(scene.objects[0].point(4), Some(pt(0, 0)));
}

#[test]
fn a_graph_needs_two_interior_points_or_the_whole_walk_stops() {
    // `functions/0x10007d30.c:42-45` returns -1, which is `LAB_10006fb0`: the
    // object is destroyed and the reader quits with status -1.
    let body: Vec<u8> = b16(0).to_vec();
    let mut builder = new_builder();
    assert!(!builder.push(&record(b'Q', 6, &body)));
    assert_eq!(builder.scene().dropped.rejected, 1);
}

#[test]
fn a_graph_stores_the_box_the_plug_in_guarantees_rather_than_the_one_the_file_gave() {
    // count = (attr - 2) / 4, so three points need attr 0x0e. The record's first two
    // points become the box's two corners - each corner takes one number from each - and
    // its third point is the only interior one (`functions/0x10007d30.c:51-105`).
    let body = {
        let mut out = b16(0).to_vec();
        out.extend_from_slice(&points(&[(100, 1_000), (2_000, 200), (500, 500)]));
        out
    };
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'Q', 0x0e, &body)]);
    let scene = builder.finish();
    let object = only(&scene);

    assert_eq!(object.kind, Kind::Graph);
    assert_eq!(object.stored_count(), Some(3));
    // The one place in the format that knowingly builds a point out of two.
    assert_eq!(object.point(0), Some(pt(100, 200)));
    // The y span changed, so the far corner became (x_max, y_min) and the interior
    // point's y was scaled by the ratio of the two spans without its sign, which is how
    // the plug-in reads the same curve whichever way its axis runs.
    assert_eq!(object.point(1), Some(pt(500, 584)));
    assert_eq!(object.point(2), Some(pt(2_000, -824)));
    assert_eq!(object.point_flag(0), Some(0));
    assert_eq!(object.point_flag(1), Some(1));
    assert_eq!(object.point_flag(2), Some(0));
    assert_eq!(object.list, List::Graphs);
}

#[test]
fn a_graph_with_one_flat_axis_scales_by_one_and_lands_on_the_sentinel() {
    // x1 = x2, so the guaranteed `0x400` does change the box, and the flat axis's
    // divisor drops to 1 (`functions/0x10007d30.c:130-132`), which sends the product
    // past the limit and onto the sentinel - truncation happens before the base is
    // added back, and the sentinels are decided on the untruncated sum.
    let body = {
        let mut out = b16(0).to_vec();
        out.extend_from_slice(&points(&[(100, 1_000), (100, 200), (500, 500)]));
        out
    };
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'Q', 0x0e, &body)]);
    let scene = builder.finish();
    let object = only(&scene);

    // The interior point: its x crosses the limit and becomes the sentinel, its y still
    // scales normally - the two axes are done one after the other and one failing does
    // not stop the other (`functions/0x10007d30.c:139-189`, `:209-259`).
    assert_eq!(object.point(1).map(|p| p.x), Some(32_000));
    assert_eq!(object.point(1).map(|p| p.y), Some(584));
    // The far corner is the guaranteed box, not a scaled point.
    assert_eq!(object.point(2), Some(pt(1_124, -824)));
}

#[test]
fn a_translated_copy_moves_every_point_by_the_record_s_point_minus_the_source_s() {
    let a = vector(0, &[(10, 20), (30, 40)]);
    // A `'R`' payload is five bytes: the source's position, then the point the copy is
    // moved to. The attribute is the splice position, which real files almost always
    // leave at 0 (`dispatcher:773-790`).
    let mut body = vec![1u8];
    body.extend_from_slice(&b16(110));
    body.extend_from_slice(&b16(120));
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 2, &a)]);
    build_from(&mut builder, &[record(b'R', 0, &body)]);
    let scene = builder.finish();

    assert_eq!(scene.objects.len(), 2);
    assert_eq!(scene.objects[1].copy_of, Some(0));
    assert_eq!(scene.objects[1].translated_by, Some((100, 100)));
    assert_eq!(scene.objects[1].point(0), Some(pt(110, 120)));
    assert_eq!(scene.objects[1].point(1), Some(pt(130, 140)));
    let rect = scene.objects[1].bounds.expect("a copy of a box has a box");
    assert_eq!(
        (rect.left, rect.top, rect.right, rect.bottom),
        (110, 120, 130, 140)
    );
}

#[test]
fn a_placeholder_joins_the_list_its_attribute_names_and_an_unknown_attribute_drops_it() {
    for (attr, list) in [
        (2u8, List::Vectors),
        (3, List::Text),
        (6, List::Commands),
        (7, List::Graphs),
        (0xe, List::Casts),
    ] {
        let body = b16(0).to_vec();
        let mut builder = new_builder();
        build_from(&mut builder, &[record(b'G', attr, &body)]);
        let scene = builder.finish();
        assert_eq!(scene.objects.len(), 1, "'G' attr {attr:#x} made nothing");
        assert_eq!(scene.objects[0].kind, Kind::Placeholder);
        assert_eq!(scene.objects[0].storage.len(), 9, "'G' allocates 9 bytes");
        assert_eq!(scene.objects[0].list, list, "'G' attr {attr:#x} list");
    }

    let body = b16(0).to_vec();
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'G', 4, &body)]);
    let scene = builder.finish();
    assert!(
        scene.objects.is_empty(),
        "an unlisted 'G' attr must not allocate"
    );
    assert_eq!(scene.dropped.unknown_group, 1);
}

// ---- the page ----------------------------------------------------------------

/// A `'D`' record's payload: the link word, the rectangle, the code, then the code's own
/// arguments (`functions/0x10008170.c:40-44`, `docs/format/records.md`).
fn command_body(code: u8, args: &[u8]) -> Vec<u8> {
    let mut out = b16(0).to_vec();
    out.extend_from_slice(&b16(0));
    out.extend_from_slice(&b16(0));
    out.extend_from_slice(&b16(0));
    out.extend_from_slice(&b16(0));
    out.push(code);
    out.extend_from_slice(args);
    out
}

/// Runs one command record and hands back the two container words it wrote.
fn container_words_of(code: u8, args: &[u8]) -> (u8, u16) {
    let body = command_body(code, args);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'D', body.len() as u8, &body)]);
    let page = builder.finish().pages.remove(0);
    (page.container_mode, page.container_word)
}

#[test]
fn a_container_command_lands_on_the_page_it_was_read_on() {
    // `0x10` writes `container+0x1b = 1` and the b16, because exactly two bytes followed
    // the code (`functions/0x10008170.c:248-254`).
    assert_eq!(container_words_of(0x10, &b16(0x0020)), (1, 0x0020));
    // The other two codes write the mode byte only, and `0x10`'s word is the constant
    // `0x10` when the payload does not carry two bytes (`:252`).
    assert_eq!(container_words_of(0x10, &[]), (1, 0x10));
    assert_eq!(container_words_of(0x11, &[]), (2, 0));
    assert_eq!(container_words_of(0x0f, &[]), (1, 0));

    // A page after a `'P`' starts on a fresh container, so nothing carries over
    // (`functions/0x10004d50.c:141-161`, `functions/0x1000eaf0.c:17-28`).
    let opened = command_body(0x10, &b16(0x0020));
    let closed = command_body(0x11, &[]);
    let mut across = new_builder();
    build_from(
        &mut across,
        &[
            record(b'D', 13, &opened),
            record(b'P', 0, &[0]),
            record(b'D', 11, &closed),
        ],
    );
    let scene = across.finish();
    assert_eq!(scene.pages[0].container_word, 0x0020);
    assert_eq!(scene.pages[1].container_mode, 2);
    assert_eq!(
        scene.pages[1].container_word, 0,
        "the new container comes back zeroed"
    );
}

#[test]
fn a_page_size_is_stored_in_sixteenths_of_a_pixel_and_floor_at_one_pixel() {
    let mut body = b16(8).to_vec();
    body.extend_from_slice(&b16(200));
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'I', 4, &body)]);
    let scene = builder.finish();

    let size = scene.document.size.expect("the record wrote the pair");
    assert_eq!(size.width, 16 * 16);
    assert_eq!(size.height, 200 * 16);
    assert_eq!(size.width_px(), 16);
}

#[test]
fn a_size_above_the_limit_is_clamped_and_two_driver_modes_in_six_write_it_at_all() {
    let mut wide = b16(0x07d0).to_vec();
    wide.extend_from_slice(&b16(0x07d0));
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'I', 4, &wide)]);
    let scene = builder.finish();

    assert_eq!(
        scene.document.size,
        Some(PageSize {
            width: 0x640 * 16,
            height: 0x640 * 16,
        })
    );
    // The size is a show statement, so it belongs to no page - and an `'I`' that is
    // the file's only record leaves the show with no page at all.
    assert!(scene.pages.is_empty());

    for mode in [1u8, 2, 3, 4] {
        let mut other = Builder::new(
            AT,
            Policy {
                driver_mode: mode,
                ..Policy::default()
            },
        );
        build_from(&mut other, &[record(b'I', 4, &wide)]);
        let scene = other.finish();
        assert_eq!(
            scene.document.size, None,
            "driver mode {mode} writes no size"
        );
        assert!(scene.pages.is_empty(), "driver mode {mode} opens no page");
    }
}

#[test]
fn a_page_duration_is_the_attribute_in_hundreds_plus_a_byte_and_zero_is_a_real_duration() {
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'P', 0, &[0])]);
    build_from(&mut builder, &[record(b'V', 0, &[0x01, 0x00])]);
    build_from(&mut builder, &[record(b'P', 2, &[0x01])]);
    build_from(&mut builder, &[record(b'V', 0, &[0x01, 0x00])]);
    build_from(&mut builder, &[record(b'P', 0x7f, &[0xff])]);
    let scene = builder.finish();

    assert_eq!(scene.pages.len(), 3);
    assert_eq!(scene.pages[0].duration_cs, 0);
    assert_eq!(scene.pages[1].duration_cs, 0x201);
    // `attr * 0x100 + p[0]` is 32 767, and the plug-in replaces it with 32 000.
    assert_eq!(scene.pages[2].duration_cs, 32_000);
    assert!(scene.pages.iter().all(|page| page.closed));
}

#[test]
fn a_page_closes_on_the_record_that_ends_it_and_an_unclosed_file_still_gets_its_page() {
    let body = vector(0, &[(0, 0)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 1, &body)]);
    let scene = builder.finish();
    assert_eq!(scene.pages.len(), 1);
    assert_eq!(scene.pages[0].objects, 0..1);
    assert_eq!(scene.page_of(0), Some(0));
    // `finish` marks it closed so a caller can tell "the file ended" from "the
    // file said 'P'", which is the difference between a page and a fragment.
    assert!(scene.pages[0].closed);
}

#[test]
fn an_old_version_record_sets_the_level_and_a_new_one_is_only_a_show_byte() {
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'v', 3, &[])]);
    let modern = builder.finish();
    assert_eq!(modern.document.version_byte, 3);
    // `dispatcher:1055` writes `show+0x55`, and the show is not a page, so a file
    // whose only record is `'v`' has no pages.
    assert!(modern.pages.is_empty());

    // Below level 2 the same byte is the level itself (`dispatcher:1050-1057`).
    let mut old_builder = Builder::new(Level(1), Policy::default());
    build_from(&mut old_builder, &[record(b'v', 5, &[])]);
    let old = old_builder.finish();
    assert_eq!(old.level, Level(5));
}

#[test]
fn a_brush_keeps_the_high_byte_of_its_second_word_and_mode_zero_alone_sets_a_flag() {
    let mut body = b16(0x1234).to_vec();
    body.extend_from_slice(&b16(0x5601));
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'B', 4, &body)]);
    let scene = builder.finish();

    // The second word's low byte is shifted out and back in, so it never arrives
    // (`dispatcher:300`, `:303`).
    assert_eq!(scene.document.brush, Some([0x1234, 0x5600]));
    // The flag is the whole difference between the two default sets, and its meaning
    // belongs to a host call the render path never makes (`docs/STATUS.md`).
    assert_eq!(scene.document.brush_flag, Some(false));

    let mut other = Builder::new(
        AT,
        Policy {
            driver_mode: 2,
            ..Policy::default()
        },
    );
    build_from(&mut other, &[record(b'B', 4, &body)]);
    let scene = other.finish();
    assert_eq!(
        scene.document.brush,
        Some([0x1234, 0x5600]),
        "the pair is written at every mode"
    );
    assert_eq!(
        scene.document.brush_flag, None,
        "mode 2 skips the show write"
    );
}

// ---- points and flags --------------------------------------------------------

#[test]
fn a_flag_record_clears_a_point_and_the_excluded_points_are_left_alone() {
    let body = vector(0, &[(0, 0), (1, 1), (2, 2), (3, 3)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 4, &body)]);
    // `'C`' with attr 1 clears the point's curve bit for every point but the two
    // the plug-in exempts (`dispatcher:473-499`).
    build_from(&mut builder, &[record(b'C', 1, &[0])]);
    let scene = builder.finish();
    let object = only(&scene);

    assert_eq!(object.point_flag(0), Some(0));
    assert_eq!(object.point_flag(3), Some(0));
    assert_eq!(scene.dropped.short_flag_runs + scene.dropped.unmodelled, 0);
}

#[test]
fn a_flag_record_with_an_empty_payload_clears_the_flags_it_was_told_to_clear() {
    let body = vector(0, &[(0, 0), (1, 1)]);
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 2, &body)]);
    build_from(&mut builder, &[record(b'C', 1, &[0])]);
    let before = builder.finish();
    let flag_of = |scene: &Scene<'_>| scene.objects[0].point_flag(1).unwrap_or(0xff);
    assert_eq!(flag_of(&before), 0);

    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'L', 2, &body)]);
    build_from(&mut builder, &[record(b'E', 1, &[])]);
    let after = builder.finish();
    // With no payload byte the record still names a bit to clear, and clearing it
    // on a fresh object is a no-op - what matters is that it was not counted as a
    // drop, because a renderer that ignored it would draw a curve that is not there.
    assert_eq!(flag_of(&after), 0);
    assert_eq!(after.dropped.short_flag_runs, 0);
    assert_eq!(after.dropped.unmodelled, 0);
}

#[test]
fn a_string_lands_on_the_object_and_a_slot_above_two_is_refused() {
    // A `'J`' payload is a slot byte and then the text, and its attribute is the whole
    // payload's length (`dispatcher:504-568`).
    let text: &[u8] = b"\0hi\0";
    let hi: &[u8] = b"hi";
    let name: &[u8] = b"nx";
    let body = text_record(name, (0, 0, 100, 100));
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'T', 12, &body)]);
    build_from(&mut builder, &[record(b'J', 4, text)]);
    let scene = builder.finish();
    let object = only(&scene);

    assert_eq!(object.kind, Kind::Text);
    assert_eq!(object.name, Some(name));
    assert_eq!(object.string, Some(hi));
    assert_eq!(object.text(), Some(hi));
    // On a text object the slot byte is not a slot at all: it is stored as the type
    // byte at `S+0x0d`.
    assert_eq!(object.byte(off::text::TYPE), Some(0));

    // Below two bytes the record keeps its slot byte and frees the text it was given
    // (`dispatcher:507-523`), which makes a one-byte `'J`' a clearing record.
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'T', 12, &body)]);
    build_from(&mut builder, &[record(b'J', 4, text)]);
    build_from(&mut builder, &[record(b'J', 1, &[7, 0, 0, 0])]);
    let cleared = builder.finish();
    assert_eq!(only(&cleared).string, None);
    assert_eq!(only(&cleared).byte(off::text::TYPE), Some(7));

    let cast = cast_record();
    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'A', 1, &cast)]);
    build_from(&mut builder, &[record(b'J', 4, &[3, b'h', b'i', 0])]);
    let scene = builder.finish();
    assert_eq!(scene.objects[0].slots, [None, None, None]);
    assert_eq!(scene.dropped.short_flag_runs, 1);

    let mut builder = new_builder();
    build_from(&mut builder, &[record(b'A', 1, &cast)]);
    build_from(&mut builder, &[record(b'J', 4, &[1, b'h', b'i', 0])]);
    let scene = builder.finish();
    assert_eq!(scene.objects[0].slots[1], Some(hi));
}

// ---- the corpus --------------------------------------------------------------

/// Every `.eva` in the corpus directory. The files are other people's artwork and
/// are not in git, so a machine without them runs only the tests above.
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

/// Builds a whole file, ignoring a walk the plug-in would itself have stopped: what
/// was built up to that point is still the scene the plug-in had.
fn build_file(path: &std::path::Path) -> (Scene<'static>, usize, usize) {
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
    let mut pushed = 0;
    for record in &records {
        if !builder.push(record) {
            break;
        }
        pushed += 1;
    }
    (builder.finish(), pushed, records.len())
}

#[test]
fn every_object_of_every_sample_is_whole() {
    let mut checked = 0;
    for path in present() {
        let what = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        let (scene, pushed, total) = build_file(&path);
        let count = scene.objects.len();
        for object in &scene.objects {
            assert_eq!(
                object.index,
                scene
                    .objects
                    .iter()
                    .position(|o| o.index == object.index)
                    .expect("itself"),
                "{what}: an index that does not point at itself"
            );
            assert!(
                object.page < scene.pages.len(),
                "{what}: object {} is on page {}",
                object.index,
                object.page
            );
            assert!(
                scene.pages[object.page].objects.contains(&object.index),
                "{what}: object {} is outside its page's range",
                object.index
            );
            assert_eq!(
                object.page,
                scene.page_of(object.index).expect("a page"),
                "{what}: the two ways of asking which page disagree"
            );
            // The struct is exactly the size the plug-in's allocator would have
            // used for this kind and this count - or empty for a kind that has
            // none, which `Kind::struct_size` also says.
            let size = object.kind.struct_size(object.stored_count().unwrap_or(0));
            assert_eq!(
                object.storage.len(),
                size.unwrap_or(0),
                "{what}: object {} ({}) has {} bytes of struct, expected {:?}",
                object.index,
                object.kind.name(),
                object.storage.len(),
                size
            );
            for (link, name) in [
                (object.chain_prev, "chain_prev"),
                (object.list_next, "list_next"),
                (object.child_next, "child_next"),
                (object.copy_of, "copy_of"),
                (object.inherits_from, "inherits_from"),
                (object.link_target, "link_target"),
            ] {
                if let Some(at) = link {
                    assert!(
                        at < count,
                        "{what}: object {}'s {name} is {at}, past the {} objects",
                        object.index,
                        count
                    );
                }
            }
        }
        for (list, head) in scene.heads.iter().enumerate() {
            if let Some(at) = head {
                assert!(
                    *at < count,
                    "{what}: the head of list {list} is out of range"
                );
                assert_eq!(
                    scene.objects[*at].list,
                    List::ALL[list],
                    "{what}: the head of list {list} is on list {}",
                    scene.objects[*at].list as u8
                );
            }
        }
        checked += 1;
        println!(
            "{what}: {}/{} records built {} objects on {} pages",
            pushed,
            total,
            count,
            scene.pages.len()
        );
    }
    assert!(checked > 0, "no sample on disk to build");
}

#[test]
fn no_chain_or_list_walk_in_a_sample_is_longer_than_the_scene_has_objects() {
    // `FUN_10003d60` and the list walk have no counter of their own, and `H+0x0c`
    // has two writers for two different jobs (`docs/STATUS.md`), so a real file can
    // make them come back around. The builder bounds each walk by the object count;
    // this checks the walks that finished are all shorter than that bound, which is
    // what makes the bound a guard rather than a behaviour.
    for path in present() {
        let what = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        let (scene, _, _) = build_file(&path);
        let limit = scene.objects.len();
        for object in &scene.objects {
            for (start, name) in [
                (object.chain_prev, "chain_prev"),
                (object.list_next, "list_next"),
            ] {
                let mut node = start;
                let mut steps = 0;
                while let Some(at) = node {
                    assert!(at < limit, "{what}: {name} walks out of the scene");
                    steps += 1;
                    assert!(
                        steps <= limit,
                        "{what}: {} cycles at object {}",
                        name,
                        object.index
                    );
                    node = if name == "chain_prev" {
                        scene.objects[at].chain_prev
                    } else {
                        scene.objects[at].list_next
                    };
                }
            }
        }
    }
}
