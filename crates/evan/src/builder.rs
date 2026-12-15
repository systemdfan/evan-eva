// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! Turns decoded records into a [`Scene`], one record at a time.
//!
//! This is the plug-in's `FUN_10006110` and the functions it calls, reimplemented as the
//! second of the core's four pure functions. It is a state machine because the format is
//! one: there is a current object, six lists whose heads the records rewrite, and an
//! attribute record means something only in terms of what was created before it. A file's
//! objects therefore have to be built in file order, which is also the only order that is
//! cheap.
//!
//! # The create epilogue
//!
//! Every record that creates an object goes through the same steps, in this order, and the
//! order is load-bearing because inheritance reads state the earlier steps wrote:
//!
//! 1. allocate the object and its struct ([`Builder::create`], which is `FUN_1000e8a0`
//!    plus `FUN_10003b50`'s splice);
//! 2. fill the struct - the tag's own builder;
//! 3. hang it under the object created before it ([`Builder::attach`], `FUN_1000ea60`);
//! 4. prepend it to its list ([`Builder::prepend`], `dispatcher:283-284`, `:643-644`);
//! 5. inherit ([`Builder::inherit`], `FUN_10008730`).
//!
//! Step 5 is what makes the new object current: `FUN_10008730.c:48-49` stores it in both
//! `doc+0xeb7` and `doc+0xeb3` on every call. The dispatcher itself only ever *clears*
//! those slots (`dispatcher:179`, `:742`), so a creation that skips the call - an `'L`'
//! continuing an `'A`' (`dispatcher:659-664`) - leaves them where they were. That is why
//! the call is written out per arm rather than folded into one epilogue.
//!
//! A builder that fails makes the dispatcher destroy the object and stop with `-1`
//! (`dispatcher:289-290`; `FUN_1000f7c0` is the destructor, and it is what confirms each
//! kind's struct size). Here the object never reaches [`Scene::objects`] and
//! [`crate::scene::Dropped::rejected`] counts it. The plug-in's other failure path - the
//! `else` arms at `dispatcher:282-286` and `:642-646`, which leave a struct-less object on
//! the list - is only reachable when its allocator fails, so it is not modelled;
//! `docs/STATUS.md` records the difference.
//!
//! # What is left unresolved
//!
//! The writes are all verified against the pseudocode. A number of their *meanings* are
//! not, and `docs/STATUS.md` grades them; those bytes stay in [`Object::storage`] rather
//! than becoming invented fields, and an object whose meaning the caller has to supply
//! says so through [`Object::needs`].

use alloc::vec;
use alloc::vec::Vec;
use core::cmp::{max, min};

use crate::body::{is_no_op, Body, Command, HintMetrics, Point, Rect};
use crate::framing::Record;
use crate::scene::off::{cast, command, text, vector};
use crate::scene::{
    colour_base, Defaults, Document, Kind, List, Object, Page, PageSize, Policy, Resource, Scene,
    CONTROL_POINTS_2, CONTROL_POINTS_3, KIND_PLACEHOLDER,
};
use crate::Level;

/// Builds scenes, record by record.
///
/// One `Builder` holds one scene while it grows and [`Builder::finish`] hands it over.
/// Keeping the two separate is what lets the records borrow a payload the caller owns.
///
/// The two slots the dispatcher keeps on the document - the current object and the
/// container - live in [`Scene`], not here, because they are part of the answer a
/// caller inspects mid-walk and having a second copy of them would let the two drift.
#[derive(Debug)]
pub struct Builder<'a> {
    /// The scene under construction.
    scene: Scene<'a>,
    /// The dispatcher's `param_6` and `param_7`, which several records gate on.
    policy: Policy,
    /// The first object the caller's container got as a child, which is the head of
    /// the sibling chain `FUN_1000ea60` appends to when `doc+0xeb3` is empty. It is
    /// the container's own `H+0x0c`, and the container belongs to the caller rather
    /// than to the file, so the scene does not hold it
    /// (`functions/0x1000ea60.c:30-52`).
    root_sibling: Option<usize>,
    /// The index `'b`' fills in, set by an `'O`' with an empty payload.
    pending: Option<usize>,
}

impl<'a> Builder<'a> {
    /// A builder for a show that starts at `level` and is read under `policy`.
    #[must_use]
    pub fn new(level: Level, policy: Policy) -> Self {
        Self {
            scene: Scene {
                level,
                pages: Vec::new(),
                objects: Vec::new(),
                document: Document::default(),
                resources: Vec::new(),
                dropped: crate::scene::Dropped::default(),
                current: None,
                container: None,
                heads: [None; 6],
            },
            policy,
            root_sibling: None,
            pending: None,
        }
    }

    /// The scene built so far.
    #[must_use]
    pub fn scene(&self) -> &Scene<'a> {
        &self.scene
    }

    /// Applies one record and says whether the walk may continue.
    ///
    /// `false` is the plug-in's `-1`: the object it was building is destroyed and the reader
    /// stops reading (`dispatcher:110-114`, `LAB_10006fb0`). One thing reaches it in this
    /// build - a `'Q`' with fewer than two interior points, which `FUN_10007d30` refuses.
    /// Everything else the plug-in cannot make sense of is dropped and counted instead,
    /// because a file with an odd record in it still draws the rest of it; a refused level is
    /// reported by [`crate::level::Level::is_supported`] to the caller rather than by this.
    pub fn push(&mut self, record: &Record<'a>) -> bool {
        let body = Body::decode(record);
        if is_no_op(record.tag) {
            // The dispatcher has no case for these at all. Their payload still moved the
            // read position, which framing already accounted for.
            return true;
        }
        if !body.is_known() {
            self.scene.dropped.unknown_group += 1;
            return true;
        }
        self.apply(record, &body)
    }

    /// Consumes the builder, closing the page the file left open.
    ///
    /// A file that never says `'P`' still gets its page, because the plug-in has already
    /// built the objects in it; [`crate::scene::Page::closed`] tells the two endings apart.
    #[must_use]
    pub fn finish(mut self) -> Scene<'a> {
        if let Some(page) = self.scene.pages.last_mut() {
            page.closed = true;
        }
        self.scene
    }

    /// The dispatcher's `switch`.
    fn apply(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        match record.tag {
            b'P' => self.end_page(record),
            b'V' => self.level(record, body),
            b'I' => self.page_size(record),
            b'Z' => self.page_colour(body),
            b'v' => self.version(record),
            b'S' => self.label(body),
            b'B' => self.brush(body),
            b'O' => self.file(record, body),
            b'b' => self.blob(record, body),
            b'!' => self.link_steps(body),
            b'@' => self.member(record, body),
            b'A' => self.cast(record, body),
            b'C' | b'E' => self.point_bits(record, body),
            b'D' => self.command(record, body),
            b'F' => self.copy_from_payload(record, body, Kind::Vector, List::Vectors),
            b'G' => self.ghost(record, body),
            b'H' => self.hinting(record, body),
            b'J' => self.string(record, body),
            b'L' => self.vector(record, body),
            b'Q' => self.graph(record, body),
            b'R' => self.translated(record, body),
            b'T' => self.text(record, body),
            b'U' => self.copy_from_payload(record, body, Kind::Text, List::Text),
            b'X' => self.colour_block(record, body),
            b'$' => self.colour_select(record, body),
            b'K' => self.gradient(record, body),
            b'r' => self.recolour(record),
            b's' => self.copy_from_attribute(record, Kind::Vector, List::Vectors),
            b'u' => self.copy_from_attribute(record, Kind::Text, List::Text),
            b'a' | b'c' | b'd' | b'e' | b'f' | b'i' | b'o' | b'q' | b't' | b'w' | b'y' | b'z' => {
                self.attribute(record)
            }
            b'0'..=b'9' => {
                // The digits clear the current object and do nothing else
                // (`dispatcher:177-181`), so every attribute record after one applies to
                // nothing until the next creation. This is the most consequential thing a
                // file can do to its own styles, and 9VAe files are full of them.
                self.scene.current = None;
                true
            }
            _ => {
                self.scene.dropped.unmodelled += 1;
                true
            }
        }
    }

    // ---- the document and the page ----------------------------------------------

    /// `'V`': the format level. Above `0x0100` the reader returns `-6`, and the check is
    /// `>` and not `>=`, so `0x0110` still loads (`dispatcher:863-867`).
    fn level(&mut self, _record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Level { level, .. } = body else {
            return true;
        };
        self.scene.level = *level;
        if level.is_supported() {
            return true;
        }
        // The level the plug-in stored *is* the level its later records were read at, so
        // it is kept even though the walk ends here.
        self.scene.dropped.rejected += 1;
        false
    }

    /// `'I`': the page size. Both axes take the same route whichever way the level sends
    /// them - under `0x11` becomes `0x10`, above `0x640` becomes `0x640` - and the value is
    /// scaled by 16 on the way in, which is the unit every coordinate in the format uses
    /// (`dispatcher:472-503`).
    ///
    /// The level's two branches look like a difference and are not: below level 4 a value
    /// above `0x10` jumps to the same clamp the other branch uses, so every level ends with
    /// the same number. Two things *are* differences. `param_7` gates the whole case, so
    /// four of the six driver modes read the record and write nothing; and the pair lands
    /// on the show struct the reader was handed, not on a page, so it opens no page and a
    /// file that says it twice keeps the second answer (`dispatcher:473`,
    /// `:492-501`, `functions/0x10004d50.c:52-53`).
    fn page_size(&mut self, record: &Record<'a>) -> bool {
        if self.policy.driver_mode != 0 && self.policy.driver_mode != 5 {
            // `dispatcher:472-473`: the size is only written by the two modes that own a
            // page of their own, so in the other four the record is read and dropped.
            self.scene.dropped.unmodelled += 1;
            return true;
        }
        let read = |at: usize| -> i16 {
            let raw = i32::from(record.u16(at).unwrap_or(0));
            let clamped = if raw < 0x11 {
                0x10
            } else if raw < 0x640 {
                raw
            } else {
                0x640
            };
            (clamped * 16) as i16
        };
        self.scene.document.size = Some(PageSize {
            width: read(0),
            height: read(2),
        });
        true
    }

    /// `'Z`': one of the page's colour slots. Only selector 1 is handled; the dispatcher
    /// has no other case (`dispatcher:872-880`).
    fn page_colour(&mut self, body: &Body<'a>) -> bool {
        if self.policy.driver_mode != 0 {
            return true;
        }
        if let Body::PageColour {
            selector: 1,
            colour,
            ..
        } = body
        {
            self.scene.document.colour = Some(*colour);
        }
        true
    }

    /// `'v`': below level 2 this is the show's version, stored into the level's own word -
    /// which is why [`Level`] allows 0; from level 2 up the byte goes to a show field and
    /// the level is left alone (`dispatcher:1050-1057`).
    fn version(&mut self, record: &Record<'a>) -> bool {
        if self.scene.level.old_level_record_sets_level() {
            // `dispatcher:1052` writes the byte into `doc+0x16c`, the same word the `'V`'
            // record owns, so on an old file this record really is the level.
            self.scene.level = Level(u16::from(record.attr));
        } else {
            self.scene.document.version_byte = record.attr;
        }
        true
    }

    /// `'S`': the page's label, which is what a jump command names. The whole payload is
    /// the label - there is no terminator inside it, which is why the record needs an
    /// attribute to say how long it is (`dispatcher:791-831`).
    fn label(&mut self, body: &Body<'a>) -> bool {
        if self.policy.driver_mode == 1 {
            return true;
        }
        if let Body::Label(label) = body {
            self.open_page().comment = Some(label);
        }
        true
    }

    /// `'B`': the two document words, and at driver mode 0 a flag on the show. The
    /// second word loses its low byte on the way in, and the flag is the only
    /// difference between the two "default sets" the record picks between - which is
    /// why the record is worth modelling at all (`dispatcher:294-318`).
    fn brush(&mut self, body: &Body<'a>) -> bool {
        if let Body::Brush { first, second, .. } = body {
            self.scene.document.brush = Some([*first, *second & 0xff00]);
            if self.policy.driver_mode == 0 {
                self.scene.document.brush_flag = Some(*second & 1 == 0);
            }
        }
        true
    }

    /// `'O`': a file the show refers to, by kind and name. The empty form is the
    /// placeholder whose bytes arrive in the `'b`' that follows (`dispatcher:667-740`).
    fn file(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let (kind, name, placeholder) = match body {
            Body::File { kind, name, .. } => (*kind, *name, false),
            Body::FilePlaceholder => (0, &[][..], true),
            _ => {
                self.scene.dropped.unmodelled += 1;
                return true;
            }
        };
        let index = self.scene.resources.len();
        self.scene.resources.push(Resource {
            kind,
            name,
            offset: record.offset,
            blob: None,
            declared_size: None,
        });
        if placeholder {
            self.pending = Some(index);
        }
        self.open_page().resources.push(index);
        true
    }

    /// `'b`': the bytes of the file `'O`' named. The dispatcher reads a b32 length and then
    /// that many bytes, clamped to `0x7ff0` a chunk; framing already framed the block, so
    /// the whole thing arrives here (`dispatcher:118-153`).
    fn blob(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Resource { size, blob } = body else {
            return true;
        };
        if let Some(at) = self.pending.take() {
            let resource = &mut self.scene.resources[at];
            resource.blob = Some(blob);
            resource.declared_size = Some(*size);
        } else {
            // A `'b`' with nothing waiting for it still belongs to the page that
            // carried it: dropping it would lose bytes no rewrite could put back.
            let index = self.scene.resources.len();
            self.scene.resources.push(Resource {
                kind: 0,
                name: &[],
                offset: record.offset,
                blob: Some(blob),
                declared_size: Some(*size),
            });
            self.open_page().resources.push(index);
        }
        true
    }

    /// `'P`': close the page. Its duration is `attr * 0x100 + payload[0]`, with anything
    /// above 31 999 replaced by 32 000; a duration of 0 is a real duration and is kept
    /// (`dispatcher:741-756`). It clears the current object and the parent first, so a
    /// duration-less `'P`' still separates the pages, and it is the dispatcher's answer of
    /// 1, which ends the reader's call and makes the host start a fresh container for the
    /// page that follows (`functions/0x10004d50.c:63`, `:141-161`).
    fn end_page(&mut self, record: &Record<'a>) -> bool {
        self.scene.current = None;
        self.scene.container = None;
        let low = i32::from(record.u8(0).unwrap_or(0));
        let page = self.open_page();
        let raw = i32::from(record.attr) * 0x100 + low;
        page.duration_high = record.attr;
        page.duration_cs = if raw == 0 { 0 } else { min(raw, 32_000) };
        page.closed = true;
        true
    }

    /// `'!'`: the current object's link, as a number of `H+0x1e` steps to walk back from
    /// itself. A count of 0 leaves the link at the self-pointer the allocator set, and
    /// running off the end of the chain leaves it there too
    /// (`dispatcher:163-181`).
    fn link_steps(&mut self, body: &Body<'a>) -> bool {
        let Body::Link { count, .. } = body else {
            return true;
        };
        let Some(index) = self.scene.current else {
            self.scene.dropped.no_target += 1;
            return true;
        };
        if *count == 0 {
            return true;
        }
        let mut node = Some(index);
        for _ in 0..*count {
            let Some(next) = node.and_then(|at| self.scene.objects[at].list_next) else {
                self.scene.dropped.short_continuations += 1;
                return true;
            };
            node = Some(next);
        }
        self.scene.objects[index].link_target = node;
        true
    }

    // ---- creators -------------------------------------------------------------

    /// `'@`': an id holder in the type-15 queue. Its whole struct is the record's second
    /// word; the dispatcher writes the kind byte itself, which is why
    /// [`Kind::Member`]'s struct has no kind field (`dispatcher:253-272`).
    fn member(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Member { value, .. } = body else {
            return true;
        };
        let index = self.create(record, Kind::Member, 0);
        self.set_block(index, 0, &[*value as u8, (*value >> 8) as u8]);
        self.attach(index);
        self.prepend(index);
        self.inherit(index, true);
        true
    }

    /// `'A`': an animation cast. The three angles are kept as the integers the format
    /// stores, because the core is integer-only; what to do with them is
    /// [`Needs::CastCorners`](crate::scene::Needs::CastCorners), since the plug-in turns
    /// them into corners with `fcos` and `fsin` and the operand pairing was never
    /// recovered (`docs/STATUS.md`).
    fn cast(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Cast(fields) = body else {
            return true;
        };
        let index = self.create(record, Kind::Cast, usize::from(fields.count));
        {
            let object = &mut self.scene.objects[index];
            put_i16(&mut object.storage, cast::X, fields.x1);
            put_i16(&mut object.storage, cast::Y, fields.y1);
            put_i16(&mut object.storage, cast::R, fields.r);
            put_i16(&mut object.storage, cast::WD, fields.wd);
            put_i16(&mut object.storage, cast::HD, fields.hd);
            put_i16(&mut object.storage, cast::U, fields.u0);
            put_i16(&mut object.storage, cast::V, fields.v0);
            put_u8(&mut object.storage, cast::MAX_LAYER, fields.max_layer);
            put_u8(&mut object.storage, cast::MOTION, fields.motion_attr);
            put_u8(&mut object.storage, cast::COUNT, fields.count);
            object.angles = [fields.phi, fields.theta, fields.psi];
            // The number at `payload[3]` picks the bitmap out of the caller's list; it is
            // not a position on the cast list, and the cast's `H+0x2a` link keeps the
            // self-pointer the allocator gave it (`functions/0x10004670.c:54-62`).
            object.bitmap_id = Some(fields.base);
        }
        self.attach(index);
        self.prepend(index);
        self.inherit(index, true);
        true
    }

    /// `'L`': a polyline - or, when the object created before it was an `'A`' cast, the key
    /// frames that go into that cast's own array instead. The two paths share the case, and
    /// only the first one inherits (`dispatcher:631-666`).
    fn vector(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Vector { points, .. } = body else {
            return true;
        };
        let count = usize::from(record.attr);
        if self.parent_is_cast() {
            // The points do not become a polyline. They are copied into the *cast's* own
            // key-frame array at `S+0x6c`, and the number copied comes from the cast's
            // count at `S+0x5c`, not from this record - so a file that carries fewer
            // points than that gets read past: `FUN_10004480` simply keeps going through
            // the caller's buffer, which by then holds whatever followed the record
            // (`functions/0x10006110.c:649-652`, `functions/0x10004480.c:20-30`).
            let Some(cast_index) = self.scene.container else {
                return true;
            };
            let wanted = {
                let cast = &self.scene.objects[cast_index];
                cast.byte(cast::COUNT).map_or(0, |n| usize::from(n) + 1)
            };
            let have = points.bytes().len() / 4;
            let take = min(wanted, have);
            {
                let object = &mut self.scene.objects[cast_index];
                for at in 0..take {
                    let Some(point) = points.get(at) else {
                        break;
                    };
                    // The source entries are 4 bytes and the destination ones are 5, which
                    // is what `FUN_10004480.c:26-29` does: `+4` on the file's side, `+5` on
                    // the struct's, so these land on the view's own key-frame slots
                    // (`functions/0x1000b840.c:77-80`).
                    let base = cast::KEYS_CONT + at * ENTRY;
                    put_i16(&mut object.storage, base, point.x);
                    put_i16(&mut object.storage, base + 2, point.y);
                }
            }
            if take < wanted {
                self.scene.dropped.short_continuations += 1;
            }
            // The object made here is a kind-`0x11` marker with no struct of its own, and
            // it is spliced by nobody: `FUN_1000e8a0` only allocates, so its two chain links
            // stay empty and the style walk sees nothing. It joins the vector list by the
            // dispatcher's own two lines, the container slot moves to *it*, and because the
            // case never reaches `FUN_10008730` the current object stays the cast - so an
            // `'a`' after a continuation restyles the cast and not the marker. Moving the
            // container is also what stops a second `'L`' continuing the same cast: the test
            // at `dispatcher:634` wants kind `0x0e` and the marker is kind `0x11`
            // (`functions/0x10006110.c:653-664`).
            let index = self.create_unspliced(record, Kind::Continuation, 0);
            self.scene.objects[index].link_target = Some(cast_index);
            self.attach(index);
            self.prepend(index);
            self.scene.container = Some(index);
            return true;
        }
        let index = self.create(record, Kind::Vector, count);
        let bounds = bounding_rect(points.iter().take(count));
        {
            let object = &mut self.scene.objects[index];
            object.set_points(count, *points);
            object.bounds = Some(bounds);
        }
        self.attach(index);
        self.prepend(index);
        self.inherit(index, true);
        true
    }

    /// `'Q`': a motion graph - the piecewise-linear curve that remaps time, which is also
    /// how a cast's motion is expressed. Every line of the arithmetic here is
    /// `functions/0x10007d30.c`: the count, the two fixed end points with their `0x400`
    /// minimum span, and the rescale of the interior points onto that span.
    fn graph(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Graph { points, .. } = body else {
            return true;
        };
        // `(attr - 2) / 4` stored points, and fewer than two is the one thing this
        // builder refuses: its `-1` is the dispatcher's `LAB_10006fb0`, so the object is
        // destroyed and the walk stops (`functions/0x10007d30.c:42-45`). An attribute
        // below 2 takes the plug-in's unsigned underflow into an allocation no process
        // can satisfy, which ends the same way.
        let count = i32::from(record.attr).saturating_sub(2) / 4;
        if count < 2 {
            self.scene.dropped.rejected += 1;
            return false;
        }
        let count = count as usize;
        let index = self.create(record, Kind::Graph, count);
        let p0 = points.get(0).unwrap_or_default();
        let p1 = points.get(1).unwrap_or_default();
        // The curve's box is not the record's box: it is guaranteed `0x400` units wide
        // and tall, and the guarantee is taken out of the *end* corner rather than the
        // start (`functions/0x10007d30.c:58-104`).
        let x_max = max(i32::from(p1.x), clamp(i32::from(p0.x) + 0x400)) as i16;
        let y_min = min(clamp(i32::from(p1.y) - 0x400), i32::from(p0.y)) as i16;
        {
            let object = &mut self.scene.objects[index];
            put_u16(&mut object.storage, 0, count as u16);
            // The first stored point is the box's near corner, built out of two record
            // points: its x from the first and its y from the second
            // (`functions/0x10007d30.c:51`, `:55-56`). This is the one place in the
            // format that knowingly builds a point out of two.
            put_point(
                &mut object.storage,
                GRAPH_POINTS,
                Point { x: p0.x, y: p1.y },
            );
            let tail = GRAPH_POINTS + (count - 1) * ENTRY;
            put_point(&mut object.storage, tail, Point { x: p1.x, y: p0.y });
            // The record's own points 2 to `count - 1` are copied into stored entries 1 to
            // `count - 2`, one place lower, because its first two points have already been
            // spent: their four numbers built the two corners. They are moved only when the
            // guarantee actually changed the box, so a graph whose span was already wide
            // enough keeps the points its file carried
            // (`functions/0x10007d30.c:52-54`, `:106`, `:119-262`).
            let rescaled = x_max != p1.x || y_min != p0.y;
            for at in 0..count.saturating_sub(2) {
                let Some(point) = points.get(2 + at) else {
                    self.scene.dropped.short_flag_runs += 1;
                    continue;
                };
                let base = GRAPH_POINTS + (at + 1) * ENTRY;
                put_point(
                    &mut object.storage,
                    base,
                    if rescaled {
                        Point {
                            x: rescale(point.x, p0.x, x_max, p1.x),
                            y: rescale(point.y, p1.y, y_min, p0.y),
                        }
                    } else {
                        point
                    },
                );
            }
            // The flag bytes come last, and are set whether or not the rescale ran - so
            // they mark which entries are interior points rather than what was scaled
            // (`functions/0x10007d30.c:269-277`).
            if count > 2 {
                for at in 0..count - 2 {
                    put_u8(&mut object.storage, GRAPH_POINTS + (at + 1) * ENTRY + 4, 1);
                }
            }
            if rescaled {
                put_point(&mut object.storage, tail, Point { x: x_max, y: y_min });
            }
        }
        self.attach(index);
        self.prepend(index);
        self.inherit(index, true);
        true
    }

    /// `'T`': a string in a rectangle, with a name. The name's length goes in twice - the
    /// plug-in writes the cap it was given and the length it measured, into two adjacent
    /// bytes, which is why [`Object::text_metrics`] reports a pair
    /// (`dispatcher:832-846`, `functions/0x10004290.c:36-48`).
    fn text(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Text { rect, text, .. } = body else {
            return true;
        };
        let index = self.create(record, Kind::Text, 0);
        let len = min(
            trim_nul(text).len(),
            usize::from(record.attr).saturating_sub(10),
        );
        // The first word is the list position the object splices into, not a link, so it
        // is already spent in `Builder::create` and `H+0x2a` keeps its self-pointer.
        {
            let object = &mut self.scene.objects[index];
            put_i16(&mut object.storage, 0, rect.left);
            put_i16(&mut object.storage, 2, rect.top);
            put_i16(&mut object.storage, 4, rect.right);
            put_i16(&mut object.storage, 6, rect.bottom);
            put_u8(&mut object.storage, text::NAME_LEN, len as u8);
            put_u8(&mut object.storage, text::NAME_LEN + 1, len as u8);
            object.name = Some(trim_nul(text));
        }
        self.attach(index);
        self.prepend(index);
        self.inherit(index, true);
        true
    }

    /// `'F`' and `'U`': a whole-struct copy of an object named by an index.
    ///
    /// The copy happens before the epilogue and it does not inherit: the dispatcher passes
    /// `FUN_10008730` a zero flag for these two (`dispatcher:356`, `:860`), because the
    /// struct arrived complete. `'U`' then overwrites the kind byte with 4, a byte no
    /// [`Kind`] names - which is what [`Object::raw_kind`] is for.
    ///
    /// The two records use the record's two numbers in opposite orders: `'F`' splices at
    /// its attribute and copies the index its payload carries (`dispatcher:341-356`),
    /// while `'U`' splices at the payload index and copies the one its attribute names
    /// (`dispatcher:1036-1047`).
    fn copy_from_payload(
        &mut self,
        record: &Record<'a>,
        body: &Body<'a>,
        kind: Kind,
        list: List,
    ) -> bool {
        let Body::CopyFromPayload { source, .. } = body else {
            return true;
        };
        if record.tag == b'F' {
            self.copy(
                record,
                kind,
                list,
                usize::from(*source),
                usize::from(record.attr),
            )
        } else {
            self.copy(
                record,
                kind,
                list,
                usize::from(record.attr),
                usize::from(*source),
            )
        }
    }

    /// `'s`' and `'u`': the same whole-struct copy with the attribute as both the source
    /// index and the splice position - so the new object lands in front of the one it was
    /// copied from (`dispatcher:987-1001`, `:1036-1049`).
    fn copy_from_attribute(&mut self, record: &Record<'a>, kind: Kind, list: List) -> bool {
        let at = usize::from(record.attr);
        self.copy(record, kind, list, at, at)
    }

    /// The body of the four copy records. `as_text` marks the `'U`' and `'u`' case, where
    /// the source is a text object and the copy duplicates its strings too - which is why
    /// `FUN_1000f7c0` frees three strings for kind 3 and none for kind 2.
    ///
    /// `source` and `position` are two different numbers. A source that does not resolve,
    /// or that is not an object of the kind being copied, or that has no struct - or, for
    /// the text pair, no name - makes the copy function return `-1`, which is the
    /// destroy-and-stop label (`functions/0x100040d0.c:43-55`, `functions/0x10003e60.c:38-53`,
    /// reached from `dispatcher:345` and `:1043`). So a refused copy ends the walk; it is
    /// not a record that can be counted and skipped.
    fn copy(
        &mut self,
        record: &Record<'a>,
        kind: Kind,
        list: List,
        source: usize,
        position: usize,
    ) -> bool {
        let as_text = record.tag == b'U' || record.tag == b'u';
        let Some(target) = self
            .at_position(list, source)
            .filter(|at| self.scene.objects[*at].kind_byte() == kind as u8)
            .filter(|at| !self.scene.objects[*at].storage.is_empty())
            .filter(|at| !as_text || self.scene.objects[*at].name.is_some())
        else {
            self.scene.dropped.unresolved_source += 1;
            self.scene.dropped.rejected += 1;
            return false;
        };
        let points = self.scene.objects[target].stored_count().unwrap_or(0);
        let index = self.create_at(record, kind, points, position);
        // The whole struct moves, at the size the *source's* count asked for, which is what
        // `FUN_100040d0.c:52` and `FUN_10003e60.c:50` allocate - not what this record's
        // attribute says. Each field is read and then written in its own statement because
        // the two objects live in the same `Vec` and the plug-in's memcpy does not care.
        let storage = self.scene.objects[target].storage.clone();
        self.scene.objects[index].storage = storage;
        let bounds = self.scene.objects[target].bounds;
        self.scene.objects[index].bounds = bounds;
        let string = self.scene.objects[target].string;
        self.scene.objects[index].string = string;
        let angles = self.scene.objects[target].angles;
        self.scene.objects[index].angles = angles;
        let command = self.scene.objects[target].command;
        self.scene.objects[index].command = command;
        if as_text {
            let name = self.scene.objects[target].name;
            self.scene.objects[index].name = name;
        }
        self.scene.objects[index].copy_of = Some(target);
        self.attach(index);
        self.prepend(index);
        self.inherit(index, false);
        if record.tag == b'U' {
            self.scene.objects[index].set_kind_byte(4);
        }
        true
    }

    /// `'R`': a translated copy. The offset is the record's point minus the source's point
    /// 0, then added to every point, every control point the shape selects and every entry
    /// of the bounding rectangle - with no clamping, which is why coordinates past `0x7fff`
    /// are a feature of the format and not a bug to hide (`dispatcher:773-790`,
    /// `functions/0x100040d0.c:59-101`).
    fn translated(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Translated(fields) = body else {
            return true;
        };
        let level = self.scene.level;
        // Two different numbers come out of the same two bytes. From level 2 up the
        // splice position is the record's attribute and the source is the payload's first
        // byte; below level 2 the dispatcher reverses them, and leaves the source byte
        // holding whatever an earlier case had put in the same register
        // (`dispatcher:773-790`). A copy whose position names a slot past the end of the
        // list lands with no chain neighbour, which the plug-in survives; a source that is
        // not a kind-2 object with a struct does not - that is the destroy-and-stop label
        // (`dispatcher:786`, `functions/0x100040d0.c:28-42`).
        let position = usize::from(fields.position(level));
        let Some(target) = self
            .at_position(List::Vectors, usize::from(fields.source(level)))
            .filter(|at| self.scene.objects[*at].kind_byte() == 2)
            .filter(|at| !self.scene.objects[*at].storage.is_empty())
        else {
            self.scene.dropped.unresolved_source += 1;
            self.scene.dropped.rejected += 1;
            return false;
        };
        let points = self.scene.objects[target].stored_count().unwrap_or(0);
        let old = self.scene.objects[target].point(0);
        let index = self.create_at(record, Kind::Vector, points, position);
        // `'R`' moves the copy so that its point 0 is the record's point, which is a shift
        // of `p - old0`, and it does the same to the rectangle.
        let shift = match old {
            Some(old) => (
                i32::from(fields.x) - i32::from(old.x),
                i32::from(fields.y) - i32::from(old.y),
            ),
            None => (0, 0),
        };
        let (dx, dy) = (shift.0 as i16, shift.1 as i16);
        let storage = self.scene.objects[target].storage.clone();
        self.scene.objects[index].storage = storage;
        let bounds = self.scene.objects[target].bounds;
        self.scene.objects[index].bounds = bounds;
        self.scene.objects[index].copy_of = Some(target);
        {
            let object = &mut self.scene.objects[index];
            object.translate_by(dx, dy, points);
            object.translated_by = Some((dx, dy));
        }
        self.attach(index);
        self.prepend(index);
        self.inherit(index, false);
        true
    }

    /// `'G`': a placeholder a page carries for a file that arrives later, which is how a
    /// template keeps a hole in it. The attribute names the list it joins, and an attribute
    /// the dispatcher's `switch` has no case for drops the record before it allocates
    /// anything (`dispatcher:359-408`).
    fn ghost(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Ghost { .. } = body else {
            return true;
        };
        let Some(list) = group_list(record.attr) else {
            self.scene.dropped.unknown_group += 1;
            return true;
        };
        // The record's first word is the list position, which the splice has already spent;
        // nothing here resolves it to an object, because the only two writers of `H+0x2a` in
        // the whole reader are `'!'` and the `'L`' continuation. The kind byte is 5 for
        // every `'G`' whatever the attribute chose, and the struct is 9 bytes
        // (`dispatcher:390-401`).
        let index = self.create_in(record, Kind::Placeholder, 0, list);
        self.attach(index);
        self.prepend(index);
        self.inherit(index, true);
        true
    }

    /// `'D`': a command.
    ///
    /// The kind, the rectangle, the code and the arguments all come from
    /// `functions/0x10008170.c`; what the command *does* belongs to the next layer, so the
    /// object reports [`Needs::CommandMeaning`](crate::scene::Needs::CommandMeaning). The
    /// dispatcher ignores that builder's return value here and runs the epilogue whenever
    /// the allocation worked (`dispatcher:324-337`), so an unknown code still makes an
    /// object - with no struct at all, which is [`Kind::Bare`] and is what the fall-through
    /// at `functions/0x10008170.c:305` leaves.
    fn command(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Command(fields) = body else {
            return true;
        };
        let level = self.scene.level;
        let code = fields.code_for(level);
        let shape = command_shape(code);
        let index = self.create(record, shape.kind, shape.points);
        {
            let object = &mut self.scene.objects[index];
            object.command = Some(*fields);
            if shape.rectangle {
                // The two-point form is the only one that writes a rectangle, and it does
                // so from the record's own two pairs (`functions/0x10008170.c:232-241`).
                put_i16(&mut object.storage, command::RECT, fields.rect.left);
                put_i16(&mut object.storage, command::RECT + 2, fields.rect.top);
                put_i16(&mut object.storage, command::RECT + 4, fields.rect.right);
                put_i16(&mut object.storage, command::RECT + 6, fields.rect.bottom);
            }
            if let Some(para) = fields.para() {
                put_u16(&mut object.storage, command::PARA, para);
            }
            put_u8(&mut object.storage, command::CODE, code);
        }
        if self.policy.driver_mode != 1 {
            if let Some((mode, word)) = container_words(code, fields) {
                let page = self.open_page();
                page.container_mode = mode;
                if let Some(word) = word {
                    page.container_word = word;
                }
            }
        }
        self.attach(index);
        self.prepend(index);
        self.inherit(index, true);
        true
    }

    // ---- attribute records ----------------------------------------------------

    /// The twelve records whose value *is* the attribute byte.
    ///
    /// Which field each writes, and on which kinds, is `docs/format/records.md`; the
    /// offsets are the [`crate::scene::off`] constants and each arm cites the dispatcher
    /// lines that do the write. An attribute record with no current object does nothing at
    /// all - including after a digit, which is why the digits are in [`Builder::apply`].
    fn attribute(&mut self, record: &Record<'a>) -> bool {
        let attr = record.attr;
        let Some(index) = self.scene.current else {
            self.scene.dropped.no_target += 1;
            return true;
        };
        let level = self.scene.level;
        let kind = self.scene.objects[index].kind_byte();
        // Every arm that wrote something returns true; the arms that did not incremented a
        // [`crate::scene::Dropped`] counter instead. Counting once here, rather than in the
        // writers, is what keeps [`Object::attributes`] the number of records and not the
        // number of bytes they moved.
        let wrote = match record.tag {
            // `'a`', `'f`', `'o`': one byte of a text object's style
            // (`dispatcher:881-908`).
            b'a' | b'f' | b'o' if kind == 3 => {
                let offset = match record.tag {
                    b'a' => text::A,
                    b'f' => text::F,
                    _ => text::O,
                };
                self.set_byte(index, offset, attr);
                true
            }
            // `'e`': the same, with the plug-in's own odd clamp - 0 stays 0 and anything
            // else is capped at `0xfa` (`dispatcher:890-896`).
            b'e' if kind == 3 => {
                let value = if attr == 0 { 0 } else { min(attr, 0xfa) };
                self.set_byte(index, text::E, value);
                true
            }
            // `'c`': the name's length, `S+0x09` - the same byte `'T`' wrote twice at
            // creation, which is why [`Object::text_metrics`] reports a pair
            // (`dispatcher:882`, `:893-895`).
            b'c' if kind == 3 => {
                self.set_byte(index, text::NAME_LEN, attr);
                true
            }
            // `'d`': the shape byte, with the fold each kind needs.
            b'd' => self.patch_shape(index, attr),
            b'i' | b'y' => {
                // Both records write the same header byte, `H+0x25`, and nothing else
                // (`dispatcher:965-970`). What it means is unresolved; `'q`' owns `H+0x22`.
                let object = &mut self.scene.objects[index];
                object.flags.time_number = attr;
                true
            }
            // `'q`': the graph select, capped at 7 rather than masked, so 8 and 0xf are
            // both 7 (`dispatcher:971-981`).
            b'q' => {
                let object = &mut self.scene.objects[index];
                object.flags.graph_select = min(attr, 7);
                true
            }
            // `'t`' and `'w`': the line style, which the dispatcher writes for a kind-2
            // object and for nobody else. `'t`' writes one byte and repacks it below level
            // `0x90`; `'w`' writes the whole style word raw
            // (`dispatcher:1002-1034`).
            b't' | b'w' if kind == 2 => {
                if record.tag == b'w' {
                    self.set_u16(index, vector::STYLE, u16::from(attr));
                } else if level.repacks_line_style() {
                    self.set_byte(index, vector::SHAPE, repack_line_style(attr));
                } else {
                    self.set_byte(index, vector::SHAPE, attr);
                }
                true
            }
            // `'z`': the legacy flag (`dispatcher:1058-1062`).
            b'z' => {
                let object = &mut self.scene.objects[index];
                object.flags.not_drawn = true;
                true
            }
            _ => false,
        };
        if wrote {
            self.applied(index);
        } else {
            self.scene.dropped.unmodelled += 1;
        }
        true
    }

    /// `'d`': the shape byte, which is *two* writes rather than one.
    ///
    /// Both kinds store the value itself first and then, only for an attribute of 6 to 10,
    /// fold a mask into the neighbouring style byte (`dispatcher:915-963`). Two details are
    /// easy to lose: the fold keeps the low five bits of what was already there, so a
    /// previous `'t`' or `'X`' survives it; and an attribute above 10 stores 0 first and
    /// then takes the `default:` arm, which folds nothing at all.
    fn patch_shape(&mut self, index: usize, attr: u8) -> bool {
        let value = if attr > 10 { 0 } else { attr };
        match self.scene.objects[index].kind_byte() {
            2 => {
                self.set_byte(index, vector::SHAPE_AGAIN, value);
                let mask = match value {
                    6 => Some(0x60),
                    7 => Some(0x80),
                    8 => Some(0xa0),
                    9 | 10 => Some(0xc0),
                    _ => None,
                };
                if let Some(mask) = mask {
                    self.fold_byte(index, vector::SHAPE, 0x1f, mask);
                }
                true
            }
            3 => {
                self.set_byte(index, text::D, value);
                // The four folds each clear a different single bit and set a different
                // pair, exactly as `dispatcher:947-960` has them - no pattern to
                // abstract into, and pretending otherwise would be a worse citation.
                let fold = match value {
                    6 => Some((0xfb, 3)),
                    7 => Some((0xfc, 4)),
                    8 => Some((0xfd, 5)),
                    9 | 10 => Some((0xfe, 6)),
                    _ => None,
                };
                if let Some((keep, mask)) = fold {
                    self.fold_byte(index, text::SHAPE, keep, mask);
                }
                true
            }
            _ => false,
        }
    }

    /// Keeps the bits of a stored byte that [`Builder::mask_of`] selects and ORs a mask
    /// into the rest, which is the shape every one of these folds has.
    fn fold_byte(&mut self, index: usize, at: usize, keep: u8, mask: u8) {
        let before = self.scene.objects[index].byte(at).unwrap_or(0);
        self.set_byte(index, at, (before & keep) | mask);
    }

    /// `'H`': the text metrics, which is why `'H`' looks more like an object than an
    /// attribute. Each field has its own `attr` threshold and its own clamp, and the height
    /// is the one that is not gated at all (`dispatcher:409-471`).
    fn hinting(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Hinting(fields) = body else {
            return true;
        };
        let Some(index) = self.scene.current else {
            self.scene.dropped.no_target += 1;
            return true;
        };
        if self.scene.objects[index].kind_byte() != 3 {
            self.scene.dropped.unmodelled += 1;
            return true;
        }
        let attr = usize::from(record.attr);
        // The two bytes the record opens with: the alignment bits and the box bits.
        self.set_byte(index, text::HINT_A, fields.abiu);
        self.set_byte(index, text::SHAPE, fields.box_flags);
        if let Some(metrics) = fields.metrics() {
            let HintMetrics {
                height,
                width,
                external_leading,
                kern,
            } = metrics;
            self.set_i16(index, text::HEIGHT, clamp_range(height, 2, 400));
            if attr > 4 {
                self.set_i16(index, text::WIDTH, clamp_range(width, 2, 4000));
            }
            if attr > 6 {
                self.set_i16(
                    index,
                    text::LEADING,
                    clamp_range(external_leading, -100, 2000),
                );
                self.set_i16(index, text::KERN, clamp_range(kern, -100, 2000));
            }
        }
        if attr > 10 {
            // A byte load stored into a `u16` slot, so the second byte is always 0
            // (`dispatcher:462-463`) - the one field whose width in the struct does not
            // match its width in the file.
            if let Some(byte) = record.u8(10) {
                self.set_u16(index, text::STRIKEOUT, u16::from(byte));
            }
        }
        if attr > 12 {
            // The shape byte's second writer, and the byte at `S+0x16`.
            if let Some(again) = fields.shape_again() {
                self.set_byte(index, text::SHAPE, again);
            }
            if let Some(extra) = fields.struct_plus_16() {
                self.set_byte(index, text::HINT_B, extra);
            }
        }
        self.applied(index);
        true
    }

    /// `'J`': a string. The payload's first byte picks the slot and the rest is the text,
    /// `attr - 1` bytes of it. On a cast the slot has to be 0, 1 or 2 - a fourth is
    /// refused; on a text object the same byte is *stored* at `S+0x0d` and the text goes
    /// with the object. Below two bytes the record stores that one byte and frees the
    /// text it replaces, so a one-byte `'J`' is a clearing record (`dispatcher:504-568`).
    fn string(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::String {
            index: slot, text, ..
        } = body
        else {
            return true;
        };
        let Some(index) = self.scene.current else {
            self.scene.dropped.no_target += 1;
            return true;
        };
        let attr = record.attr;
        match self.scene.objects[index].kind_byte() {
            3 if attr < 2 => {
                self.set_byte(index, text::TYPE, *slot);
                self.scene.objects[index].string = None;
                self.applied(index);
            }
            3 => {
                self.set_byte(index, text::TYPE, *slot);
                self.scene.objects[index].string = Some(trim_nul(text));
                self.applied(index);
            }
            0x0e if attr >= 2 => {
                if *slot > 2 {
                    self.scene.dropped.short_flag_runs += 1;
                    return true;
                }
                let at = usize::from(*slot);
                self.scene.objects[index].slots[at] = Some(trim_nul(text));
                self.applied(index);
            }
            _ => self.scene.dropped.unmodelled += 1,
        }
        true
    }

    /// `'X`': the twelve colour bytes, in the order the file has them.
    ///
    /// `functions/0x100044d0.c:31-43` writes the record's attribute as the block's first byte
    /// and the payload's eleven after it, one byte at a time - so the block is kept in *file*
    /// order and not in any order this crate prefers. Two repairs follow: below `0x101` a
    /// text object's last byte is forced to 0 and every object's eighth is copied from its
    /// fourth (`:44-49`), and a vector object always has the byte past the block forced to 0
    /// (`:50-52`).
    fn colour_block(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        if !matches!(body, Body::Colours { .. }) {
            return true;
        }
        let Some(index) = self.scene.current else {
            self.scene.dropped.no_target += 1;
            return true;
        };
        let kind = self.scene.objects[index].kind_byte();
        let Some(base) = colour_base(kind) else {
            self.scene.dropped.unmodelled += 1;
            return true;
        };
        // The eleven bytes are moved verbatim, one byte at a time
        // (`functions/0x100044d0.c:31-43`), so nothing about them is text: a `0x00` in the
        // middle of a block - a zero colour channel, which is the common case - ends no copy
        // here. `Record::bytes` stops at the first `0x00` because the records it was written
        // for are strings, and using it here handed back a two-byte slice and left the other
        // nine bytes at whatever the object already held.
        let payload = record.body;
        let len = min(payload.len(), 11);
        let mut block = [0u8; 12];
        block[0] = record.attr;
        block[1..=len].copy_from_slice(&payload[..len]);
        if !self.scene.level.patches_fill_alpha() {
            if kind == 3 {
                block[11] = 0;
            }
            block[7] = block[3];
        }
        self.set_block(index, base, &block);
        if kind == 2 {
            self.set_byte(index, vector::FORCED_ZERO, 0);
        }
        self.applied(index);
        true
    }

    /// `'$`': one colour, into a place that depends on the current object's kind *and* on
    /// which sub-command the selector byte names (`dispatcher:189-252`).
    ///
    /// The byte forms write two bytes each, taken from the payload's second and third
    /// bytes. A kind-6 object's form is gated on the command not having an id yet, which is
    /// the plug-in refusing to restyle a command that already named one; sub-command 4 is
    /// the one form that takes two points rather than two bytes.
    fn colour_select(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::Colour2 { selector, .. } = body else {
            return true;
        };
        let Some(index) = self.scene.current else {
            self.scene.dropped.no_target += 1;
            return true;
        };
        let kind = self.scene.objects[index].kind_byte();
        let selector = *selector;
        if selector == 4 && kind == 2 {
            let (Some(x), Some(y)) = (record.s16(1), record.s16(3)) else {
                self.scene.dropped.short_flag_runs += 1;
                return true;
            };
            self.set_i16(index, text::DOLLAR_0, x);
            self.set_i16(index, text::DOLLAR_1, y);
            self.applied(index);
            return true;
        }
        let offsets: &[usize] = match (kind, selector) {
            (2, 2) => &[0x25, 0x29],
            (2, 3) => &[0x1d, 0x21],
            (3, 3) => &[0x28, 0x2c],
            (6, 5) => {
                if self.scene.objects[index].byte(0x0c) == Some(0) {
                    &[0x11]
                } else {
                    &[]
                }
            }
            _ => &[],
        };
        if offsets.is_empty() {
            self.scene.dropped.unmodelled += 1;
            return true;
        }
        for (at, offset) in offsets.iter().enumerate() {
            let Some(value) = (if at == 0 { record.u8(1) } else { record.u8(2) }) else {
                self.scene.dropped.short_flag_runs += 1;
                return true;
            };
            self.set_byte(index, *offset, value);
        }
        self.applied(index);
        true
    }

    /// `'K`': the four gradient reference points.
    ///
    /// Below `attr` 12 the plug-in derives the third as `(gp0 + gp1 + 1) / 2` per axis and
    /// copies the fourth from it; from 12 it reads the third, and above 15 the fourth as
    /// well; between the two the fourth stays whatever the object held
    /// (`dispatcher:569-628`).
    fn gradient(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::GradientPoints { points, .. } = body else {
            return true;
        };
        let Some(index) = self.scene.current else {
            self.scene.dropped.no_target += 1;
            return true;
        };
        let kind = self.scene.objects[index].kind_byte();
        let bases: &[usize] = match kind {
            2 => &CONTROL_POINTS_2,
            3 => &CONTROL_POINTS_3,
            _ => {
                self.scene.dropped.unmodelled += 1;
                return true;
            }
        };
        let attr = usize::from(record.attr);
        let gp0 = points.get(0).unwrap_or_default();
        let gp1 = points.get(1).unwrap_or_default();
        self.set_point(index, bases[0], gp0);
        self.set_point(index, bases[1], gp1);
        if attr >= 12 {
            let gp2 = points.get(2).unwrap_or_default();
            self.set_point(index, bases[2], gp2);
            if attr > 15 {
                let gp3 = points.get(3).unwrap_or_default();
                self.set_point(index, bases[3], gp3);
            }
        } else {
            let mid = Point {
                x: mean(gp0.x, gp1.x),
                y: mean(gp0.y, gp1.y),
            };
            self.set_point(index, bases[2], mid);
            // The fourth is a copy of the third's whole 5-byte entry, flag byte included
            // (`dispatcher:613-614`).
            self.copy_entry(index, bases[2], bases[3]);
        }
        self.applied(index);
        true
    }

    /// `'r`': the recolour - `FUN_10003da0`, which is `FUN_10003df0` with a walk in front
    /// of it.
    ///
    /// It does not use the current object at all: the target is the *head of the vector
    /// list*, and the source is that same list at the position the attribute carries, where
    /// a position of 0 or 1 is the head again. So the effect is "re-apply a style from
    /// earlier on the list to whatever is newest", which is what a template file that
    /// restyles a whole group does.
    fn recolour(&mut self, record: &Record<'a>) -> bool {
        let position = usize::from(record.attr);
        let Some(head) = self.scene.head(List::Vectors) else {
            self.scene.dropped.no_target += 1;
            return true;
        };
        let source = if position <= 1 {
            head
        } else if let Some(source) = self.at_position(List::Vectors, position) {
            source
        } else {
            // `FUN_10003da0.c:14-19` returns `-1` here and the dispatcher ignores
            // it: nothing is copied and the record is spent.
            self.scene.dropped.unresolved_source += 1;
            return true;
        };
        self.copy_style(head, source);
        // One attribute record, however many bytes `FUN_10003df0` moved.
        self.scene.objects[head].attributes += 1;
        true
    }

    /// `'C`' and `'E`': one bit per point.
    ///
    /// `functions/0x10003f40.c:19-57` walks the object's *point view* - not its stored
    /// points - taking bit 7 of the first byte for point 0 and going down, and `'C`' sets
    /// bit 0 of each selected point's flag byte while `'E`' sets bit 1. Four things about
    /// it are load-bearing and none is in the tag's `LENGTH` rule: the current object is
    /// used as it is unless it is a kind-`0x11` curve, in which case the bits land on the
    /// `'A`' cast at its link and nowhere else if that link is not a cast
    /// (`:20-21`); an empty payload means *clear that bit on every point*, with no
    /// exemptions at all; two shapes are exempt from a set, kind-7 point 0 and a cast's
    /// first three points (`:40-43`); and the bitmap is read past `attr` with no bound, so
    /// a short one is the file's problem, counted rather than guessed at.
    fn point_bits(&mut self, record: &Record<'a>, body: &Body<'a>) -> bool {
        let Body::PointFlags(bitmap) = body else {
            return true;
        };
        let Some(index) = self.scene.current else {
            self.scene.dropped.no_target += 1;
            return true;
        };
        let bit = if record.tag == b'C' { 1 } else { 2 };
        // The redirect is a short-circuit in the plug-in's own `||`: a kind-`0x11` curve is
        // written only through its link, and the plug-in dereferences that link without
        // checking it, so a curve with no link is a crash there and a dropped record here.
        // Nothing in the reader makes a curve current, so this arm is a guard rather than a
        // path a file takes (`functions/0x10003f40.c:20-21`, `dispatcher:654-663`).
        let target = match self.scene.objects[index].kind_byte() {
            0x11 => self.scene.objects[index]
                .link_target
                .filter(|at| self.scene.objects[*at].kind_byte() == 0x0e),
            _ => Some(index),
        };
        let Some(target) = target else {
            self.scene.dropped.no_target += 1;
            return true;
        };
        let count = self.scene.objects[target].point_count();
        let kind = self.scene.objects[target].kind_byte();
        let mut wrote = false;
        if bitmap.is_empty() {
            for at in 0..count {
                wrote |= self.write_point_bit(target, at, bit, false);
            }
            if wrote {
                self.applied(target);
            }
            return true;
        }
        for at in 0..count {
            let Some(byte) = bitmap.get(at / 8).copied() else {
                self.scene.dropped.short_flag_runs += 1;
                break;
            };
            if byte & (0x80 >> (at % 8)) != 0 {
                if exempt(kind, at) {
                    continue;
                }
                wrote |= self.write_point_bit(target, at, bit, true);
            } else {
                wrote |= self.write_point_bit(target, at, bit, false);
            }
        }
        // The record touched the object once, whichever points its bitmap named.
        if wrote {
            self.applied(target);
        }
        true
    }

    /// Sets or clears one bit of one point's flag byte, and says whether it got there;
    /// dropping the write when the object has no such point is [`Builder::point_bits`]' job.
    fn write_point_bit(&mut self, index: usize, point: usize, bit: u8, set: bool) -> bool {
        let Some(at) = self.scene.objects[index].point_base(point) else {
            self.scene.dropped.short_flag_runs += 1;
            return false;
        };
        let Some(slot) = self.scene.objects[index].storage.get_mut(at + 4) else {
            return false;
        };
        *slot = if set { *slot | bit } else { *slot & !bit };
        true
    }

    // ---- the create epilogue --------------------------------------------------

    /// Allocates the object a record creates, as `FUN_1000e8a0` and `FUN_10003b50` do it:
    /// the kind, the struct at the size the allocator used, the header the plug-in zeroes,
    /// and the splice into the list the kind names.
    ///
    /// `points` is what sizes the struct - a stored point count for a vector or a graph, an
    /// `'A`' record's key-frame count, and 0 for everything with a fixed size.
    ///
    /// The plug-in's allocator answers `NULL` when a size cannot be satisfied and the
    /// dispatcher then returns `-1` (`functions/0x1000e8a0.c:29-33`); a Rust allocation of a
    /// `Vec` cannot be declined, so this build has no equivalent failure and callers are
    /// not required to handle one. A hostile file is stopped earlier, by the bounds the
    /// framing layer checks before any of this runs.
    fn create(&mut self, record: &Record<'a>, kind: Kind, points: usize) -> usize {
        let position = position_of(record);
        let list = kind.list();
        self.build(record, kind, points, Some(position), list)
    }

    /// [`Builder::create`] with the list position named by the caller.
    ///
    /// Two records cannot use the plain one: a copy splices at the index its payload or its
    /// attribute carries (`dispatcher:341-356`, `:987-1001`) and `'R`' splices at a position
    /// that is not the byte its source index comes from (`dispatcher:774-782`).
    fn create_at(
        &mut self,
        record: &Record<'a>,
        kind: Kind,
        points: usize,
        position: usize,
    ) -> usize {
        self.build(record, kind, points, Some(position), kind.list())
    }

    /// [`Builder::create`] into a list its kind does not belong to - the `'G`' placeholder,
    /// whose attribute selects a slot of its own and whose kind byte is always 5
    /// (`dispatcher:361-390`, `:398`).
    fn create_in(&mut self, record: &Record<'a>, kind: Kind, points: usize, list: List) -> usize {
        let position = position_of(record);
        self.build(record, kind, points, Some(position), list)
    }

    /// [`Builder::create`] that joins **no list by splicing**.
    ///
    /// The `'L`' continuation is the only object built this way: it comes from
    /// `FUN_1000e8a0`, which allocates the header with `FUN_10003bc0` and never calls
    /// `FUN_10003b50`, so its two chain links stay 0 and the chain walk that decides its
    /// style sees nothing (`functions/0x1000e8a0.c:21-29`, `dispatcher:654`). It still gets
    /// a place on the list, because the case goes on to prepend it by hand.
    fn create_unspliced(&mut self, record: &Record<'a>, kind: Kind, points: usize) -> usize {
        self.build(record, kind, points, None, kind.list())
    }

    fn build(
        &mut self,
        record: &Record<'a>,
        kind: Kind,
        points: usize,
        position: Option<usize>,
        list: List,
    ) -> usize {
        let size = kind.struct_size(points).unwrap_or(0);
        self.open_page();
        let index = self.scene.objects.len();
        let mut object = Object::allocate(
            index,
            self.scene.pages.len() - 1,
            record.offset,
            record.tag,
            kind,
            position.unwrap_or(0) as u16,
            vec![0; size],
        );
        object.list = list;
        // `FUN_1000ea60` stores the dispatcher's own `param_4` here, which is the same
        // object for every record of the walk - so `H+0x10` is a fact about the caller,
        // not about this object (`functions/0x1000ea60.c:22-24`).
        object.attached = self.policy.has_container;
        // `FUN_10003b50.c:40`: the allocator itself decides the legacy flag from the
        // level, before any record has said anything about this object.
        object.flags.not_drawn = self.scene.level.marks_objects_legacy();
        self.scene.objects.push(object);
        self.open_page().objects.end = self.scene.objects.len();
        if let Some(position) = position {
            self.splice(index, list, position);
        }
        index
    }

    /// `FUN_10003b50.c:14-29`: a position of 0, or a walk that runs off the end of the
    /// list, splices nothing and the object is simply the newest on the list. Otherwise the
    /// object is inserted in front of the object it resolved to - the anchor's `H+0x08`
    /// gets the new object and the new object's `H+0x0c` gets the anchor - which is what
    /// makes that object its chain neighbour and therefore its style source.
    fn splice(&mut self, index: usize, list: List, position: usize) {
        if position < 1 {
            return;
        }
        match self.at_position(list, position) {
            Some(prev) => {
                self.scene.objects[prev].chain_next = Some(index);
                self.scene.objects[index].chain_prev = Some(prev);
            }
            None => self.scene.dropped.unresolved_source += 1,
        }
    }

    /// `FUN_1000ea60(obj, doc+0xeb3, param_4, 0)`: hang the object on the sibling chain of
    /// whatever `doc+0xeb3` names, or of the caller's container when that slot is empty.
    ///
    /// Two things ride on this slot. The `'L`' case reads it to decide whether it is
    /// building a cast's key frames (`dispatcher:633-634`), and
    /// `FUN_10003d60.c:22` will not follow a chain through an object whose `H+0x10` is
    /// empty - which the caller's container is what fills. `FUN_10008730.c:49` writes it
    /// for every created object, so a page's objects end up one long sibling chain
    /// through `H+0x14`.
    fn attach(&mut self, index: usize) {
        if let Some(container) = self.scene.container {
            // `functions/0x1000ea60.c:67-69`: insert straight after the container, keeping
            // whatever was there before it.
            let next = self.scene.objects[container].child_next;
            self.scene.objects[index].child_next = next;
            self.scene.objects[container].child_next = Some(index);
            return;
        }
        if !self.policy.has_container {
            // `param_1 + 0x10` stays 0 and the function returns at `:26-27`: nothing to
            // link, and no chain for `FUN_10003d60` to walk.
            return;
        }
        // `:30-52`: the chain's head is the caller's container's own `H+0x0c`, which the
        // first child of the run takes; after that the new object goes at the tail.
        match self.root_sibling {
            None => self.root_sibling = Some(index),
            Some(head) => {
                let mut tail = head;
                let mut steps = 0;
                while let Some(next) = self.scene.objects[tail].child_next {
                    if steps > self.scene.objects.len() {
                        break;
                    }
                    steps += 1;
                    tail = next;
                }
                self.scene.objects[tail].child_next = Some(index);
            }
        }
    }

    /// The list insert: `obj.next = head; head = obj`, the two lines that appear in every
    /// create arm (`dispatcher:283-284`, `:643-644`, `:1045-1046`).
    fn prepend(&mut self, index: usize) {
        let list = self.scene.objects[index].list;
        let head = self.scene.head(list);
        self.scene.objects[index].list_next = head;
        self.scene.heads[list as usize] = Some(index);
    }

    /// `FUN_10008730`: the style, and the record of who it came from.
    ///
    /// Two sources, and they are not the same one. The two header bytes come from the chain
    /// walk, falling back to whatever was current before this object
    /// (`functions/10008730.c:29-47` - the fallback is why a page of twenty `'L`' records
    /// with no attribute records at all still ends up with twenty objects that look the
    /// same). The style itself comes from the chain walk too, but when that gives up the
    /// plug-in walks the *list*, newest first, for the first object of the same kind
    /// (`:51-55`) - a different search, over a different link, which is why a spliced object
    /// can inherit from an object its chain never touched.
    ///
    /// `inherits` is the dispatcher's third argument: 1 for the records that build a struct
    /// out of a payload, 0 for the ones that copy one. The two header bytes go across either
    /// way and both slots are updated either way (`:48-50`), which is the part of inheritance
    /// a copy does not escape.
    fn inherit(&mut self, index: usize, inherits: bool) {
        let chain = self.chain_style_source(index);
        let header_source = chain.or(self.scene.current);
        let style_source = chain.or_else(|| self.same_kind_in_list(index));
        let flags = header_source.and_then(|at| self.scene.objects.get(at).map(|from| from.flags));
        {
            let object = &mut self.scene.objects[index];
            // `0x10008730.c:34-47` touches only `H+0x22` and `H+0x25`, and leaves the
            // legacy byte in `H+0x24` alone: it was decided by the allocator from the
            // level and no record in a file can put it back.
            if let Some(from) = flags {
                object.flags.graph_select = from.graph_select;
                object.flags.time_number = from.time_number;
            } else {
                object.flags.graph_select = 0;
                object.flags.time_number = 0;
            }
            object.inherits_from = if inherits { style_source } else { None };
        }
        // `FUN_10008730.c:48-49`: the new object is both current and the parent the next
        // creation hangs from.
        self.scene.current = Some(index);
        self.scene.container = Some(index);
        if !inherits {
            return;
        }
        let source = style_source;
        match self.scene.objects[index].kind_byte() {
            // `:57-70`: a kind-2 object with nothing to inherit from gets the defaults, and
            // only when it has a struct to put them in.
            2 => match source {
                Some(from) => self.copy_style(index, from),
                None if self.has_storage(index) => {
                    self.set_u16(index, vector::STYLE, Defaults::STYLE_WORD);
                    self.set_byte(index, vector::SHAPE, 0);
                    self.set_byte(index, vector::SHAPE_AGAIN, 0);
                }
                None => {}
            },
            3 => match source {
                // `:71-75`: the type byte is the whole inheritance when there is no source.
                None if self.has_storage(index) => {
                    self.set_byte(index, text::TYPE, Defaults::TEXT_TYPE);
                }
                None => {}
                Some(from) => self.inherit_text_style(index, from),
            },
            _ => {}
        }
    }

    /// The kind-3 branch of `FUN_10008730` (`:76-122`): sixteen bytes of colour and metrics,
    /// four bytes of patch and type, the string, and six scattered metric bytes. The string
    /// is the one field the plug-in cannot share - it frees the target's own and allocates a
    /// copy of the source's - so the copy here is a copy of the same `&'a [u8]` the source
    /// borrowed from the file, which is the same value by a different route.
    fn inherit_text_style(&mut self, target: usize, source: usize) {
        // `:77`: both structs have to exist, and nothing at all happens when one does not -
        // not even the type byte.
        if !self.has_storage(target) || !self.has_storage(source) {
            return;
        }
        self.copy_field(target, source, 0x25, 16);
        self.copy_field(target, source, 0x0a, 2);
        self.copy_field(target, source, 0x0c, 2);
        let string = self.scene.objects[source].string;
        self.scene.objects[target].string = string;
        self.copy_field(target, source, 0x1d, 2);
        self.copy_field(target, source, 0x12, 4);
        self.copy_field(target, source, 0x17, 6);
        self.copy_field(target, source, 0x1f, 2);
        self.copy_field(target, source, 0x35, 4);
    }

    /// The second style search, `FUN_10008730.c:51-55`: the list this object is on, newest
    /// first from its own successor, stopped at the first object with the same kind byte.
    /// Bounded by the object count for the reason [`Builder::chain_style_source`] gives.
    fn same_kind_in_list(&self, index: usize) -> Option<usize> {
        let kind = self.scene.objects[index].kind_byte();
        let mut node = self.scene.objects[index].list_next;
        let mut steps = 0usize;
        while let Some(at) = node {
            if steps > self.scene.objects.len() {
                return None;
            }
            steps += 1;
            let object = self.scene.objects.get(at)?;
            if object.kind_byte() == kind {
                return Some(at);
            }
            node = object.list_next;
        }
        None
    }

    /// `FUN_10003df0`: the vector style, copied from one object to another. `'r`' calls it
    /// directly and `FUN_10008730` calls it for every kind-2 object that inherits, which is
    /// why the two cannot disagree.
    ///
    /// The groups are the style word, the two shape bytes and four words from `S+0x1a` -
    /// sixteen bytes, one more than the twelve a caller can read back as colours. The
    /// per-point flag bytes are copied as many times as the *source* has points and stop
    /// early when the target has fewer, which is `FUN_10003df0.c:26-35` including its use of
    /// the source's count to bound a walk of the target's array.
    ///
    /// Nothing in here counts as an attribute record, because most calls come from
    /// `FUN_10008730` and were not records at all; the one caller that *was* a record,
    /// [`Builder::recolour`], adds the count itself.
    fn copy_style(&mut self, target: usize, source: usize) {
        // Both objects need a struct of their own (`FUN_10003df0.c:24-26`); a kind with no
        // struct simply has no style to give or take.
        if !self.has_storage(target) || !self.has_storage(source) {
            return;
        }
        self.copy_field(target, source, vector::STYLE, 2);
        self.copy_field(target, source, vector::SHAPE, 2);
        self.copy_field(target, source, vector::COLOURS, 16);
        let source_count = self.scene.objects[source].stored_count().unwrap_or(0);
        let target_count = self.scene.objects[target].stored_count().unwrap_or(0);
        for at in 0..min(source_count, target_count) {
            // The flag byte is the fifth byte of the point entry, on both sides, so a
            // target whose point bases differ from the source's still lands correctly.
            let Some(from) = self.scene.objects[source].point_base(at) else {
                continue;
            };
            let Some(to) = self.scene.objects[target].point_base(at) else {
                return;
            };
            let Some(flag) = self.scene.objects[source].byte(from + 4) else {
                continue;
            };
            self.set_byte(target, to + 4, flag);
        }
    }

    /// Whether an object owns a struct at all. A kind with none - a `'!`' link or an `'L`'
    /// continuation marker - takes no style in any of the three places that copy one.
    fn has_storage(&self, index: usize) -> bool {
        self.scene
            .objects
            .get(index)
            .is_some_and(|object| !object.storage.is_empty())
    }

    /// Moves `len` bytes of one object's struct into another's at the same offset, which is
    /// the shape of every field group `FUN_10008730` and `FUN_10003df0` move. A group that
    /// runs off either struct is skipped whole rather than half-applied.
    fn copy_field(&mut self, target: usize, source: usize, at: usize, len: usize) {
        let Some(bytes) = self
            .scene
            .objects
            .get(source)
            .and_then(|from| from.storage.get(at..at + len))
            .map(<[u8]>::to_vec)
        else {
            return;
        };
        self.set_block(target, at, &bytes);
    }

    /// `FUN_10003d60`: walk the chain the splices built and return the nearest object of the
    /// same kind, which is the object the style came from.
    ///
    /// Only an object with a container in `H+0x10` can answer, and two kinds may reach
    /// through each other - a kind-5 placeholder looking for anything, and anything looking
    /// for a placeholder - which is how a `'G`' keeps a page's style flowing across the hole
    /// it makes. The walk is bounded by the number of objects, because `H+0x0c` has two
    /// writers for two different jobs and a chain that both of them have written can come
    /// back around; giving up returns `None`, and the caller falls back to the previous
    /// current object exactly as `FUN_10008730.c:31-33` does.
    fn chain_style_source(&self, index: usize) -> Option<usize> {
        let kind = self.scene.objects[index].kind_byte();
        let mut node = self.scene.objects[index].chain_prev;
        let mut steps = 0usize;
        while let Some(at) = node {
            if steps > self.scene.objects.len() {
                return None;
            }
            steps += 1;
            let object = self.scene.objects.get(at)?;
            if object.attached {
                if object.kind_byte() == kind {
                    return Some(at);
                }
                if object.kind_byte() != KIND_PLACEHOLDER && kind != KIND_PLACEHOLDER {
                    return None;
                }
            }
            node = object.chain_prev;
        }
        None
    }

    // ---- small write helpers --------------------------------------------------
    //
    // These write. They deliberately do not count themselves: the three places that move
    // bytes without a record saying so are a new object's compiled defaults, an inheritance
    // copy and a whole-struct copy, so each *record* handler adds the one count itself with
    // [`Builder::applied`] and [`Object::attributes`] stays the number of records.

    /// Writes one byte of an object's struct. A struct too short for the field is a corrupt
    /// object, and dropping the write rather than growing the block is what keeps
    /// [`Kind::struct_size`] meaningful.
    fn set_byte(&mut self, index: usize, at: usize, value: u8) {
        put_u8(&mut self.scene.objects[index].storage, at, value);
    }

    /// Writes a native little-endian `u16`, which is the order the plug-in's own stores use
    /// - the opposite of the file's.
    fn set_u16(&mut self, index: usize, at: usize, value: u16) {
        put_u16(&mut self.scene.objects[index].storage, at, value);
    }

    /// [`Builder::set_u16`] for a signed value.
    fn set_i16(&mut self, index: usize, at: usize, value: i16) {
        self.set_u16(index, at, value as u16);
    }

    /// [`Builder::set_byte`] for a run of bytes.
    fn set_block(&mut self, index: usize, at: usize, bytes: &[u8]) {
        for (offset, byte) in bytes.iter().enumerate() {
            self.set_byte(index, at + offset, *byte);
        }
    }

    /// [`Builder::set_byte`] for one point: the x, the y, and the flag byte left as it was.
    fn set_point(&mut self, index: usize, at: usize, point: Point) {
        put_point(&mut self.scene.objects[index].storage, at, point);
    }

    /// Records that one attribute record landed on this object.
    fn applied(&mut self, index: usize) {
        self.scene.objects[index].attributes += 1;
    }

    /// Copies one 5-byte point entry within an object, flag byte included. `'K`' uses it to
    /// make a fourth gradient point that is a straight copy of the third.
    fn copy_entry(&mut self, index: usize, from: usize, to: usize) {
        let bytes: Vec<u8> = self.scene.objects[index]
            .storage
            .get(from..from + 5)
            .map_or_else(Vec::new, <[u8]>::to_vec);
        if bytes.is_empty() {
            return;
        }
        self.set_block(index, to, &bytes);
    }

    /// The object at a 1-based position of a list, newest first. See
    /// [`Scene::at_position`].
    fn at_position(&self, list: List, position: usize) -> Option<usize> {
        self.scene.at_position(list, position)
    }

    /// Whether the object created before this one was an `'A`' cast, which is the only test
    /// that decides a vector is a cast's key frames (`dispatcher:633-634`).
    fn parent_is_cast(&self) -> bool {
        self.scene
            .container
            .and_then(|at| self.scene.objects.get(at))
            .is_some_and(|object| object.kind_byte() == 0x0e)
    }

    /// The page records go on now, opened if the file has not asked for one yet. The plug-in
    /// has a container before its first record arrives, and a file that never says `'P`'
    /// keeps it; a file that does say `'P`' starts the next page on a *fresh* container,
    /// because the record ends the reader's call and the next call walks to a new node
    /// (`functions/0x10004d50.c:63`, `:141-161`, `functions/0x1000eaf0.c:17-28`). The core
    /// reads a whole file in one pass, so this is where it plays the host's part.
    fn open_page(&mut self) -> &mut Page<'a> {
        // `is_none_or` would say this better, but it is only stable since 1.82 and the
        // workspace holds its MSRV at 1.81.
        if self.scene.pages.last().map_or(true, |page| page.closed) {
            let number = self.scene.pages.len() + 1;
            let start = self.scene.objects.len();
            self.scene.pages.push(Page {
                number,
                duration_cs: 0,
                duration_high: 0,
                comment: None,
                // A fresh container node comes back zeroed, which is the state a page
                // starts in (`functions/0x10004d50.c:147`, `functions/0x1000eaf0.c:21-28`).
                container_mode: 0,
                container_word: 0,
                resources: Vec::new(),
                objects: start..start,
                closed: false,
            });
        }
        self.scene.pages.last_mut().expect("a page was just made")
    }
}

/// A graph's points start at `S+0x02`, right after the count, at a stride of 5: four bytes
/// of point and the flag byte `FUN_1000b840.c:46-52` reads.
const GRAPH_POINTS: usize = 2;

/// The size of one point entry in every struct that stores points.
const ENTRY: usize = 5;

/// Which list a `'G`' attribute names, and `None` for the ones the dispatcher's `switch` has
/// no case for - which drop the record without allocating
/// (`dispatcher:361-389`).
fn group_list(attr: u8) -> Option<List> {
    match attr {
        2 => Some(List::Vectors),
        3 => Some(List::Text),
        6 | 8 | 9 | 0x0b | 0x0c | 0x0d | 0x13 => Some(List::Commands),
        7 => Some(List::Graphs),
        0x0e => Some(List::Casts),
        _ => None,
    }
}

/// The list position a record asks for.
///
/// The creators that take one carry it as the b16 at payload offset 0. The copy records use
/// their attribute instead, and [`Builder::copy`] is handed that value rather than reading
/// it here; `'@`' and `'H`' name no position at all.
fn position_of(record: &Record<'_>) -> usize {
    match record.tag {
        b'A' | b'D' | b'G' | b'L' | b'Q' | b'T' => usize::from(record.u16(0).unwrap_or(0)),
        _ => 0,
    }
}

/// What a `'D`' code makes. `points` sizes the struct and `rectangle` marks the one shape
/// that writes the record's rectangle into it (`functions/0x10008170.c:66-82`, `:200-217`,
/// `:232-241`, `:305`).
struct CommandShape {
    /// The kind to build.
    kind: Kind,
    /// The point count that sizes the struct.
    points: usize,
    /// Whether the record's rectangle is written into the struct.
    rectangle: bool,
}

fn command_shape(code: u8) -> CommandShape {
    match code {
        0x05 | 0x07 | 0x0a => CommandShape {
            kind: Kind::TwoPoints,
            points: 0,
            rectangle: true,
        },
        0x08 | 0x09 => CommandShape {
            kind: Kind::Command6,
            points: 0,
            rectangle: false,
        },
        0x04 | 0x06 => CommandShape {
            kind: Kind::Command9,
            points: 0,
            rectangle: false,
        },
        _ => CommandShape {
            kind: Kind::Bare,
            points: 0,
            rectangle: false,
        },
    }
}

/// What `'D`' codes `0x0f`, `0x10` and `0x11` write on the page's container, and `None`
/// for every other code. The three cases share one write and differ only in the value:
/// `2` for `0x11`, `1` for the other two, because `0x10` falls through into the `0x0f`
/// case after setting its own word (`functions/0x10008170.c:244-267`). `0x10` is the only
/// code that also writes `container+0x22`, and it takes the payload's b16 only when
/// exactly two bytes follow the code - otherwise the constant `0x10` (`:248-254`), which
/// is why the word is `Option` and the caller leaves the field alone for the other two.
fn container_words(code: u8, fields: &Command<'_>) -> Option<(u8, Option<u16>)> {
    match code {
        0x0f => Some((1, None)),
        0x10 => Some((
            1,
            Some(if fields.args.len() == 2 {
                fields.para().unwrap_or(0x10)
            } else {
                0x10
            }),
        )),
        0x11 => Some((2, None)),
        _ => None,
    }
}

/// `'Q`' moves one interior point onto the guaranteed span: the offset from the box's own
/// corner, scaled by the ratio of the two spans, with the *quotient* truncated to 16 bits
/// before the corner is added back - so a large product wraps there and not afterwards
/// (`functions/0x10007d30.c:139-189` for x, `:209-259` for y).
///
/// `end` is the span the plug-in settled on and `other` the one the record named; both are
/// measured from `base`, and both lose their sign, which is why a graph can be read the
/// same way whichever way its time axis runs. The divisor's magnitude is forced to at
/// least 2 so that a degenerate axis survives without dividing by zero.
fn rescale(value: i16, base: i16, end: i16, other: i16) -> i16 {
    let magnitude = |value: i32| if value < 0 { -value } else { value };
    let scaled = {
        let span = magnitude(i32::from(other) - i32::from(base));
        let divisor = if span < 2 { 1 } else { span };
        (i32::from(value) - i32::from(base)) * magnitude(i32::from(end) - i32::from(base)) / divisor
    };
    let total = scaled + i32::from(base);
    if total < -31_999 {
        -32_000
    } else if total < 32_000 {
        (scaled as i16).wrapping_add(base)
    } else {
        32_000
    }
}

/// The coordinate limit the plug-in keeps: `functions/0x10007d30.c:62-70` and `:84-92`
/// compare against `-31999` and `32000` and substitute `-32000` and `32000`, so the pair of
/// sentinels sits one unit outside the pair of tests. `docs/STATUS.md` keeps this as the
/// recorded form of the limit the reader rejects at [`crate::scene::COORD_LIMIT`].
fn clamp(value: i32) -> i32 {
    if value < -31_999 {
        -32_000
    } else if value < 32_000 {
        value
    } else {
        32_000
    }
}

/// The plug-in's round-half-up mean: `(a + 1 + b) / 2` with a truncating divide
/// (`dispatcher:601-612`). Keeping the `+ 1` exactly is what makes a derived gradient point
/// land on the same pixel the plug-in's lands on.
fn mean(a: i16, b: i16) -> i16 {
    ((i32::from(a) + 1 + i32::from(b)) / 2) as i16
}

/// `'t`' below level `0x90`: the attribute's bits are read one at a time and rebuilt, with
/// the top five set by either of two tests. The order of the tests is visible in the result
/// (`dispatcher:1008-1025`).
fn repack_line_style(attr: u8) -> u8 {
    let mut value = 0u8;
    if attr & 2 != 0 {
        value = 2;
    }
    if attr & 4 != 0 {
        value |= 4;
    }
    if attr & 8 != 0 {
        value |= 8;
    }
    if attr & 0x10 == 0 {
        value |= 0xe0;
    }
    if attr & 1 != 0 {
        value |= 0xe0;
    }
    value
}

/// Whether a point is exempt from a `'C`' or `'E`' set. A graph's point 0 is the curve's own
/// start, and a cast's first three points are its three angles rather than points in the
/// drawable sense (`functions/0x10003f40.c:22-40`).
fn exempt(kind: u8, point: usize) -> bool {
    match kind {
        7 => point == 0,
        0x0e => point <= 2,
        _ => false,
    }
}

/// The rectangle `'L`' computes for its points: the running min and max of each axis, seeded
/// at `0x7fff` and `-0x7fff`, so a vector with no points keeps the open pair rather than
/// pretending to be a rectangle at the origin (`functions/1000c890.c:29-70`).
fn bounding_rect(points: impl Iterator<Item = Point>) -> Rect {
    let mut rect = Rect {
        left: Defaults::RECT_OPEN_MIN,
        top: Defaults::RECT_OPEN_MIN,
        right: Defaults::RECT_OPEN_MAX,
        bottom: Defaults::RECT_OPEN_MAX,
    };
    for point in points {
        rect.left = min(rect.left, point.x);
        rect.right = max(rect.right, point.x);
        rect.top = min(rect.top, point.y);
        rect.bottom = max(rect.bottom, point.y);
    }
    rect
}

/// Trims the terminator off a Shift-JIS string and keeps every other byte.
fn trim_nul(bytes: &[u8]) -> &[u8] {
    match bytes.iter().position(|byte| *byte == 0) {
        Some(end) => &bytes[..end],
        None => bytes,
    }
}

/// Writes a native little-endian `u16` into a struct image, doing nothing if it would run
/// past the end. See [`Object::u16`].
fn put_u16(storage: &mut [u8], at: usize, value: u16) {
    let bytes = value.to_le_bytes();
    if let Some(slot) = storage.get_mut(at..at + 2) {
        slot.copy_from_slice(&bytes);
    }
}

/// Writes a native little-endian `i16`. See [`put_u16`].
fn put_i16(storage: &mut [u8], at: usize, value: i16) {
    put_u16(storage, at, value as u16);
}

/// Writes a point as two native little-endian `i16`s. See [`put_u16`].
fn put_point(storage: &mut [u8], at: usize, point: Point) {
    put_i16(storage, at, point.x);
    put_i16(storage, at + 2, point.y);
}

/// Writes one byte, doing nothing past the end. See [`put_u16`].
fn put_u8(storage: &mut [u8], at: usize, value: u8) {
    if let Some(slot) = storage.get_mut(at) {
        *slot = value;
    }
}

/// The `'H`' fields' clamp, which is a range the plug-in names per field rather than the
/// coordinate limit: the height is 2 to 400, the width 2 to 4000, and leading and kern
/// -100 to 2000 (`dispatcher:424-455`).
fn clamp_range(value: i16, low: i16, high: i16) -> i16 {
    let value = i32::from(value);
    if value < i32::from(low) {
        low
    } else if value > i32::from(high) {
        high
    } else {
        value as i16
    }
}
