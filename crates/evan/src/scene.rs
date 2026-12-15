// SPDX-License-Identifier: MPL-2.0
// Copyright 2026 evan authors
//! The scene layer: pages, objects and the styles they inherit.
//!
//! This is the second of the core's four pure functions: `Records -> Scene`, and the
//! types here are what [`crate::builder`] produces. It models what the plug-in
//! *builds in memory*, not what it draws - evaluation is the next layer - and it is
//! shaped like the plug-in rather than like an idealised scene graph, because the
//! format's semantics are the ones the samples were written against.
//!
//! # Why objects hold bytes
//!
//! Each object keeps the **plug-in's own struct image**, at the size its allocator
//! used ([`Kind::struct_size`]), and attribute records are applied as the byte writes
//! the dispatcher performs at the offsets in `docs/format/records.md`. There is no
//! `Style` struct with one field per concept, because `docs/STATUS.md` lists a dozen
//! of those offsets whose *meaning* is unresolved: a struct of named fields would
//! either drop them or invent a name for them. As bytes with cited accessors, the
//! unresolved slots survive, an inherited value is the plug-in's own copy rather than
//! an approximation, and "meaning unknown" stays a documentation fact rather than
//! becoming a data-model one.
//!
//! The image is the plug-in's **memory**, not the file: the file's fields are
//! big-endian and the plug-in converts each one to its native x86 order as it stores
//! it, so a stored coordinate is little-endian here. The exception is a block the
//! plug-in copies verbatim - the twelve `'X`' colour bytes stay in file order. Every
//! accessor says which of the two orders it reads, so no call site has to guess.
//!
//! # The three rules that make a scene
//!
//! * Each of the plug-in's six type lists is a stack: every new object is pushed at
//!   the head ([`crate::framing::Record`]'s dispatcher does the push), so a *position*
//!   counts backwards through creation order, and position 0 means "join no chain".
//!   Both `link` and the attribute byte serve as that position depending on the
//!   record, which is what makes `'R`' - 1 148 of the corpus' 8 539 records - mean
//!   anything.
//! * A new object splices itself in front of the object standing at its position,
//!   and that two-way splice ([`Object::chain_prev`], [`Object::chain_next`]) is the
//!   key-frame chain.
//! * A new object inherits its style from the nearest predecessor of the same kind -
//!   through the chain first, then down its type list - and only if there is one;
//!   otherwise it gets the plug-in's compiled defaults ([`Defaults`]). A copy
//!   (`'F`' `'R`' `'s`' `'U`' `'u`') inherits nothing, because its struct already
//!   arrived whole.
//!
//! # What is not modelled
//!
//! The `'A`' cast's four control points come out of `fcos`/`fsin` over its three
//! angles (`docs/records-objects.md`, open question 1), which is both floating-point
//! and unrecovered; the angles stay integers and [`Object::needs`] names what a
//! caller must supply. `'D`' commands get the kind, rectangle, code and string the
//! builder stores, but what a code *does* when played is the next layer's question.

use alloc::vec::Vec;
use core::ops::Range;

use crate::body::{Colour, Command, Point, Points, Rect};
use crate::level::Level;

/// The kind byte the plug-in gives the object `'G'` creates.
pub const KIND_PLACEHOLDER: u8 = 5;

/// The upper bound every coordinate the plug-in stores is clamped to.
///
/// `'L`' clamps through `FUN_1000c890`, `'Q`' through its own box growth, and `'D`'
/// through `FUN_10008170`'s duration arithmetic - but `'R`' does *not* clamp the
/// translation it adds, so a stored value may exceed this.
pub const COORD_LIMIT: i16 = 32_000;

/// A built scene: the pages, the objects in the order the plug-in created them, and
/// the document-level state the records left behind.
///
/// Objects are held flat, in creation order, and a [`Page`] names a range of them.
/// That is how the plug-in works - its objects live on six type lists and a page is a
/// record in a different list - and it keeps an object's scene index stable, which is
/// what every resolved position, copy and `'r`' argument means.
#[derive(Debug)]
pub struct Scene<'a> {
    /// The format level: what the last `'V`' record carried, or what a last `'v`' record
    /// carried on a level-0 or level-1 file, or the level a file that declared neither is
    /// read at - the plug-in leaves `doc+0x16c` at 0 and applies every `L < n` rule, which
    /// is what [`Level::default`] means.
    pub level: Level,
    /// The pages, in order. A file that ends without a `'P`' still gets one, because
    /// the plug-in has already built the objects it contains.
    pub pages: Vec<Page<'a>>,
    /// Every object, in creation order.
    pub objects: Vec<Object<'a>>,
    /// The document-level state: page size, `'B`', `'D`'s mode codes.
    pub document: Document,
    /// The `'O`'/`'b`' pairs the file declared, in order.
    pub resources: Vec<Resource<'a>>,
    /// What the walk dropped, which is never an error. See [`Dropped`].
    pub dropped: Dropped,
    /// The current object (`doc+0xeb7`) at the end of the walk, kept because `'C`'
    /// and `'E`' after the last `'P`' act on it and a tool that reports the last
    /// styled object wants the same answer the plug-in had.
    pub current: Option<usize>,
    /// The container slot (`doc+0xeb3`) at the end of the walk.
    ///
    /// It is not the same thing as [`Scene::current`] even though
    /// `FUN_10008730.c:48-49` writes both: the dispatcher's `'L`' case tests *this*
    /// one to decide whether it is building a cast's key frames
    /// (`dispatcher:633-634`), `'P`' and the page reset clear it
    /// (`dispatcher:745`, `functions/0x10004a90.c:62`), and an `'L`' continuation
    /// points it at the cast rather than at the marker it made
    /// (`dispatcher:662`). A new object hangs under it in `H+0x14`.
    pub container: Option<usize>,
    /// The head of each of the six lists, in [`List`]'s order (`doc+0xe8f` to
    /// `doc+0xeab`).
    ///
    /// It is stored rather than recomputed because the records rewrite it directly: a
    /// creation prepends (`dispatcher:283-284`), and a `'G`' joins whichever list its own
    /// attribute named (`dispatcher:361-389`). Recomputing "the newest object of that
    /// list" would be wrong for the second case and for a list a splice bypassed.
    pub heads: [Option<usize>; 6],
}

impl<'a> Scene<'a> {
    /// The objects a page created.
    #[must_use]
    pub fn page_objects(&self, page: usize) -> &[Object<'a>] {
        match self.pages.get(page) {
            Some(range) => &self.objects[range.objects.clone()],
            None => &[],
        }
    }

    /// The page an object belongs to.
    #[must_use]
    pub fn page_of(&self, index: usize) -> Option<usize> {
        self.pages
            .iter()
            .position(|page| page.objects.start <= index && index < page.objects.end)
    }

    /// The object at a 1-based position of one of the six type lists - position 1 is
    /// the head, which is the most recently created object on that list.
    ///
    /// This is `FUN_10003b50`'s and `FUN_100040d0`'s walk, and it is the only way to
    /// read a `link` field or a copy's source index. The position is a `u16`, so the
    /// walk is bounded even where the plug-in's own is not: an object spliced in front
    /// of the head - which is what a `position` of 1 asks for, and 18 of the corpus' 33
    /// `'A`' records use - makes that chain circular, and here the walk simply lands on
    /// some object on the cycle, the same way the plug-in's does.
    #[must_use]
    pub fn at_position(&self, list: List, position: usize) -> Option<usize> {
        let mut node = self.head(list)?;
        for _ in 2..=position {
            node = self.objects.get(node)?.list_next?;
        }
        Some(node)
    }

    /// The head of a type list, which is its newest object - or `None` when nothing has
    /// ever joined it. See [`Scene::heads`].
    #[must_use]
    pub fn head(&self, list: List) -> Option<usize> {
        self.heads[list as usize]
    }

    /// Every object a caller cannot finish drawing without help.
    #[must_use = "an iterator does nothing until it is consumed"]
    pub fn unresolved(&self) -> impl Iterator<Item = (usize, Needs)> + '_ {
        self.objects
            .iter()
            .filter_map(|object| object.needs().map(|need| (object.index, need)))
    }
}

/// One page, from one `'P`' record.
///
/// A page is a *call* boundary in the plug-in, not just a marker in the file: `'P`' returns
/// 1 and `FUN_10004d50` treats any positive dispatcher result as "this call is finished"
/// (`dispatcher:741-756`, `functions/0x10004d50.c:63`). The host then asks again, and the
/// new call's container is the tail of the chain that starts at `show+8`
/// (`functions/0x1000eaf0.c:17-28`) - a node the driver had appended when it stored the
/// duration at `+0x1c` and the page number at `+0x18` (`functions/0x10004d50.c:141-161`).
/// So every page really does start with a clean container, which is why the fields the
/// records write there live on this struct.
#[derive(Debug)]
pub struct Page<'a> {
    /// 1-based, the way the plug-in counts pages.
    pub number: usize,
    /// The page's duration in centiseconds: `attr * 0x100 + p[0]`, with the value
    /// above 31 999 replaced by 32 000 (`dispatcher:741-757`).
    ///
    /// Frames per second is not in the file - the plug-in counts frames internally
    /// and never stores a rate - so this is centiseconds, and [`Policy::fps`] is how a
    /// caller turns it into a time.
    pub duration_cs: i32,
    /// The byte `'P`' carried in its attribute, kept so a rewrite reproduces the
    /// file's own split of the duration across the two bytes.
    pub duration_high: u8,
    /// `'S`'s label: Shift-JIS bytes, kept as they are in the file. It lands on this
    /// page's own container (`dispatcher:791-831`), which is fresh for every page because
    /// `'P`' ends the reader's call and the next call starts on a new container node - see
    /// [`Page`]. Unlike the size and the colour, which go to the show: [`Document`].
    pub comment: Option<&'a [u8]>,
    /// `container+0x1b`: `'D`' codes `0x0f`, `0x10` and `0x11` store 1, a read value or 2
    /// here, and all three are skipped at driver mode 1
    /// (`functions/0x10008170.c:244-267`). Below level 4 the value `2` is the extra
    /// condition for the page's own label and kind byte to be carried off into a page node
    /// of the reader's list (`functions/0x10004d50.c:64-79`). Value and meaning otherwise
    /// unknown.
    pub container_mode: u8,
    /// `container+0x22`: `'D`' code `0x10`'s word, taken from the payload when it is
    /// exactly two bytes and forced to `0x10` otherwise
    /// (`functions/0x10008170.c:248-254`). Value and meaning unknown.
    pub container_word: u16,
    /// The `'O`' records this page declared, as indices into [`Scene::resources`].
    pub resources: Vec<usize>,
    /// The range of [`Scene::objects`] this page created.
    pub objects: Range<usize>,
    /// Whether a `'P`' record closed this page, as opposed to the file ending.
    pub closed: bool,
}

/// The size `'I`' gives the show, in the unit every coordinate in the format uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PageSize {
    /// `show+0x10`: the width, in 1/16ths of a pixel.
    pub width: i16,
    /// `show+0x12`: the height, in 1/16ths of a pixel.
    pub height: i16,
}

impl PageSize {
    /// The width in pixels, exactly as the plug-in's `<< 4` made it: `'I`'s field is
    /// pixels and it is scaled by 16 on the way in.
    #[must_use]
    pub fn width_px(self) -> i16 {
        self.width / 16
    }

    /// The height in pixels. See [`PageSize::width_px`].
    #[must_use]
    pub fn height_px(self) -> i16 {
        self.height / 16
    }
}

/// Show-level state, which the plug-in keeps on the struct the reader was handed and every
/// page reads.
///
/// This is the dispatcher's `param_2` - `FUN_10004d50` requires it non-null and passes it
/// unchanged for every record (`functions/0x10004d50.c:42-53`), so a record that writes it
/// is a *show* statement: a file that says it twice keeps the second answer, and every page
/// sees the same value whatever page it was on when the record arrived. It survives the
/// page boundary too, because the host asks for each page again with the same show
/// (`functions/0x10002f30.c:18-21`); what does *not* survive is the container, which is
/// per page and lives in [`Page`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Document {
    /// `'I`': the two words at `+0x10` and `+0x12`, in 1/16ths of a pixel. `None` until a
    /// file says it, which is what makes the difference between "never declared" and
    /// "declared as 0" visible. Every corpus file carries exactly one.
    pub size: Option<PageSize>,
    /// `+0x55`: what a `'v`' record stored while the level was 2 or above. On a level-0
    /// or level-1 file the same record sets [`Scene::level`] instead, because
    /// `dispatcher:1052` writes the level's own word. Nothing in the plug-in's draw path
    /// was found reading it, so it is kept for the rewrite and for whoever finds what it
    /// is for.
    pub version_byte: u8,
    /// `+0x122` to `+0x124`: `'Z`' selector 1's three-byte colour, in file order.
    pub colour: Option<[u8; 3]>,
    /// `'B`': the two words, in the form the plug-in keeps them. The second one loses
    /// its low byte on the way in - `dispatcher:300` shifts the b16 right eight and
    /// `:303`/`:317` shifts it back - and the pair lands on the reader's own big
    /// struct at `doc+0x12e0` and `doc+0x12e2`, whatever the driver mode.
    pub brush: Option<[u16; 2]>,
    /// `'B`' at driver mode 0 also writes the byte at `show+0x118`: false when the
    /// second word's low bit is set, true when it is not (`dispatcher:306-315`). This
    /// is the record's only visible act - the colour it writes at `show+0x114` and the
    /// zero at `+0x11c` are the same values the file-open path wrote before it read a
    /// byte of the file (`functions/0x10004a90.c:31-33`, `:72-75`), and `+0x118`
    /// defaults to true there, so `'B`' with an odd second word clears the default and
    /// an even one leaves it. `functions/0x10003720.c:21-26` writes the same byte from a
    /// host call and hands back the value it replaced, so what it gates is unresolved
    /// (`docs/STATUS.md`).
    pub brush_flag: Option<bool>,
}

/// An `'O`' record and the `'b`' blob that fills it in.
#[derive(Debug, Clone, Copy)]
pub struct Resource<'a> {
    /// `'O`'s selector byte: 0 midi or png, 1 bmp, 2 wav, 4 eva.
    ///
    /// The names are what `difc` calls them; the bytes decide, because 270 of the
    /// corpus' 280 blobs are neither PNG nor BMP (`docs/STATUS.md`).
    pub kind: u8,
    /// The name, Shift-JIS bytes with the terminator trimmed.
    pub name: &'a [u8],
    /// Where the `'O`' record was.
    pub offset: usize,
    /// The bytes, if a `'b`' followed. A file whose `'b`' never arrives is truncated
    /// by the loader, so `None` means a writer left it out.
    pub blob: Option<&'a [u8]>,
    /// The blob's inline size field, kept even when the blob is absent.
    pub declared_size: Option<u32>,
}

impl Resource<'_> {
    /// The blob's first bytes, for a caller that identifies a resource by its magic
    /// number. Fewer bytes than asked for come back as `false`.
    #[must_use]
    pub fn starts_with(&self, magic: &[u8]) -> bool {
        self.blob.is_some_and(|blob| blob.starts_with(magic))
    }
}

/// What the walk could not do, because the plug-in would have done nothing either.
///
/// These are not errors: the plug-in drops every one of these silently - a copy whose
/// source index is 0 returns -1 from `0x10004020.c:33-38` and the dispatcher's
/// `default:` drops an uncased tag. Counting them is how a tool tells a caller that a
/// file asked for something this build could not honour.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dropped {
    /// Attribute records with no current object, or one of the wrong kind. The
    /// corpus has real kind-gate failures, which is why the gate is a rule rather
    /// than a bug report.
    pub no_target: usize,
    /// `'F`' `'R`' `'s`' `'U`' `'u`' records naming a position of 0 or past the end.
    pub unresolved_source: usize,
    /// A builder the plug-in fails at: `'Q`' with fewer than two points, `'R`' or a
    /// copy whose source is not the kind it needs.
    pub rejected: usize,
    /// `'G`' records whose attribute names no list, which the plug-in drops by zeroing
    /// its own list pointer (`dispatcher:390`).
    pub unknown_group: usize,
    /// `'C`' `'E`' records whose bitmap reached past the point view. There is no
    /// bounds check in the plug-in either (`0x10003f40.c:52-56`), so this counts
    /// points that were *not* flagged where the file asked.
    pub short_flag_runs: usize,
    /// `'L`' continuations whose `'A`' object was not big enough for the points.
    pub short_continuations: usize,
    /// Records of a tag whose effect this build does not model, by count. See
    /// [`crate::body::Body::is_known`] for what counts as read.
    pub unmodelled: usize,
}

impl Dropped {
    /// Every count that says "a record asked for something and nothing happened".
    #[must_use]
    pub fn total(&self) -> usize {
        self.no_target
            + self.unresolved_source
            + self.rejected
            + self.unknown_group
            + self.short_flag_runs
            + self.short_continuations
            + self.unmodelled
    }
}

/// What kind of object a record created, which is the plug-in's `H+0x18` byte.
///
/// The values are the plug-in's own: they are written straight into its header, and
/// `FUN_1000b840` switches on them to find an object's points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// `'@`': an id holder.
    Member = 0x0f,
    /// `'A`': a three-angle animation object; its point view is its key frames.
    Cast = 0x0e,
    /// '`L`' '`R`' '`F`' '`s`': a polyline, or a curve when its shape byte says so.
    Vector = 2,
    /// `'T`' `'U`' `'u`': a string in a box.
    Text = 3,
    /// `'G`': a list placeholder with a 9-byte struct nobody writes.
    Placeholder = KIND_PLACEHOLDER,
    /// `'Q`': a boxed point list, which is also a motion graph.
    Graph = 7,
    /// `'D`' with a code that takes a rectangle and a sticker resource.
    Command6 = 6,
    /// `'D`' with a code that takes a rectangle, a code byte and a string.
    Command9 = 9,
    /// `'D`' code `0x0a`: two points.
    TwoPoints = 0x0c,
    /// A `'L`' that followed an `'A`': its points went into that object's array.
    Continuation = 0x11,
    /// A `'D`' code that gives the object no struct at all, which is what the
    /// builder's fall-through does (`functions/0x10008170.c:305-306`).
    Bare = 0,
}

impl Kind {
    /// The kind a stored kind byte names, or `None` for a byte the builders never use.
    ///
    /// A `'D`' code can write any byte at all into the kind slot
    /// (`functions/0x10008170.c:300`), so an object's byte is not always a [`Kind`];
    /// [`Object::raw_kind`] keeps those.
    #[must_use]
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Bare),
            2 => Some(Self::Vector),
            3 => Some(Self::Text),
            KIND_PLACEHOLDER => Some(Self::Placeholder),
            6 => Some(Self::Command6),
            7 => Some(Self::Graph),
            9 => Some(Self::Command9),
            0x0c => Some(Self::TwoPoints),
            0x0e => Some(Self::Cast),
            0x0f => Some(Self::Member),
            0x11 => Some(Self::Continuation),
            _ => None,
        }
    }

    /// The size of the struct the plug-in allocates for this kind, or `None` for a
    /// kind that has none (`functions/0x1000e8a0.c:27-29`, `:75-80`).
    ///
    /// `points` is the count the builder stored: kind 2 holds `count*5 + 0x2a` bytes,
    /// kind 7 `count*5 + 2`, and kind `0x0e` `n*5 + 0x71` where `n` is the `'A`'
    /// record's own key-frame count.
    #[must_use]
    pub fn struct_size(self, points: usize) -> Option<usize> {
        match self {
            Self::Vector => points.checked_mul(5)?.checked_add(0x2a),
            Self::Text => Some(0x55),
            Self::Placeholder => Some(9),
            Self::Graph => points.checked_mul(5)?.checked_add(2),
            Self::Command9 => Some(0x23),
            Self::Command6 => Some(0x16),
            Self::TwoPoints => Some(10),
            Self::Cast => points.checked_mul(5)?.checked_add(0x71),
            Self::Member => Some(6),
            Self::Continuation | Self::Bare => None,
        }
    }

    /// The kind's name, from `difc` and the 9VAe article, for `evan dump`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::Cast => "cast",
            Self::Vector => "vector",
            Self::Text => "text",
            Self::Placeholder => "placeholder",
            Self::Graph => "graph",
            Self::Command6 => "sticker command",
            Self::Command9 => "command",
            Self::TwoPoints => "two points",
            Self::Continuation => "continuation",
            Self::Bare => "bare",
        }
    }

    /// The list this kind normally lives on, for a caller that has a kind and not an
    /// object.
    ///
    /// [`Object::list`] is authoritative: `'G`' joins whichever list its own attribute
    /// selected, and a `'D`' code can overwrite its kind byte with an arbitrary value
    /// (`functions/0x10008170.c:300`).
    #[must_use]
    pub fn list(self) -> List {
        match self {
            Self::Vector | Self::Continuation => List::Vectors,
            Self::Text => List::Text,
            Self::Graph => List::Graphs,
            Self::Cast => List::Casts,
            Self::Member => List::Members,
            Self::Placeholder | Self::Command6 | Self::Command9 | Self::TwoPoints | Self::Bare => {
                List::Commands
            }
        }
    }
}

/// The six object lists the dispatcher keeps at `doc+0xe8f` to `doc+0xeab`.
///
/// Which list an object is on is not cosmetic: a position counts objects of that list
/// only, and a copy's source and a style's predecessor are both found that way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum List {
    /// `doc+0xe8f`: `'D`' commands and the placeholders `'G`' named for them.
    Commands,
    /// `doc+0xe93`: `'T`' `'U`' `'u`', and `'G`' attr 3.
    Text,
    /// `doc+0xe9b`: `'L`' `'R`' `'F`' `'s`', the `'L`' continuations of a cast, and
    /// `'G`' attr 2.
    Vectors,
    /// `doc+0xea3`: `'Q`', and `'G`' attr 7.
    Graphs,
    /// `doc+0xea7`: `'A`', and `'G`' attr `0xe`.
    Casts,
    /// `doc+0xeab`: `'@`'.
    Members,
}

impl List {
    /// Every list, in the order the plug-in's document slots have them - which is
    /// the order of [`Scene::heads`], so a caller that wants all six can index them
    /// the same way.
    pub const ALL: [List; 6] = [
        List::Commands,
        List::Text,
        List::Vectors,
        List::Graphs,
        List::Casts,
        List::Members,
    ];
}

/// The header flags a new object starts with.
///
/// Both byte flags are normally *inherited* - from the object the style came from, or
/// from whatever was the current object when this one was created - which is why they
/// are here rather than among the attributes: an object that never sees a `'q`' record
/// still has a value for them, and most objects on a real page do exactly that
/// (`functions/0x10008730.c:29-47`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flags {
    /// `H+0x22`: written by `'q`' clamped to 7, inherited otherwise.
    pub graph_select: u8,
    /// `H+0x24`: the draw path's visibility byte - an object is skipped while it is
    /// non-zero, and only in animated mode (`functions/0x100162b0.c:59`, `:118`). `'z`'
    /// sets it (`functions/0x10006110.c:1058-1061`) and the allocator stores `level < 3`
    /// into it (`functions/0x10003b50.c:40`), which is 0 for every level a file in the
    /// corpus uses. Below level 4 the page evaluator overwrites it for every object of
    /// every node from its own partner test (`functions/0x100050a0.c:77-89`), which
    /// [`crate::plan`] replays; above it, what is stored here is what the draw path sees.
    pub not_drawn: bool,
    /// `H+0x25`: written by `'i`' and `'y`', inherited otherwise.
    pub time_number: u8,
}

/// One object, as the records built it.
///
/// The fields are the plug-in's *header* (`H+0x00` to `H+0x2a`), of which only the
/// ones a record can reach are modelled; the *struct* is [`Object::storage`].
#[derive(Debug)]
pub struct Object<'a> {
    /// Its index in [`Scene::objects`], which is what every resolved reference means.
    pub index: usize,
    /// Which page created it.
    pub page: usize,
    /// Where the creating record started.
    pub offset: usize,
    /// The tag of the creating record, so a caller can tell `'L`' from `'R`' without
    /// matching kinds.
    pub tag: u8,
    /// What it is.
    pub kind: Kind,
    /// A kind byte a `'D`' code stored that no [`Kind`] names
    /// (`functions/0x10008170.c:294-301`). `Some` wins in [`Object::kind_byte`]; the
    /// object keeps its [`Object::kind`] too, because that is what says how its struct
    /// is laid out.
    pub raw_kind: Option<u8>,
    /// Which list it was pushed onto.
    pub list: List,
    /// The 1-based position this object named when it was created. 0 means it named
    /// none, which is what 1 333 of the corpus' 1 578 `'L`' records do.
    pub position: u16,
    /// The object that stood at that position, if any (`H+0x0c` after
    /// `FUN_10003b50`). It is where inheritance looks first.
    pub chain_prev: Option<usize>,
    /// The object that named this one as its chain neighbour (`H+0x08`). The insert
    /// overwrites, so an object spliced twice leaves the older splice behind.
    pub chain_next: Option<usize>,
    /// Whether the plug-in stored a container in `H+0x10`, which is what
    /// `FUN_10003d60` requires before it will follow a chain at all.
    pub attached: bool,
    /// The next object on this object's list (`H+0x1e`) - the next *older* one,
    /// because the list is a stack.
    pub list_next: Option<usize>,
    /// The next child of the same parent (`H+0x14`).
    pub child_next: Option<usize>,
    /// The object this one is a copy of, for `'F`' `'R`' `'s`' `'U`' `'u`'. A
    /// translated copy keeps its own points, so this is separate from
    /// [`Object::inherits_from`].
    pub copy_of: Option<usize>,
    /// The object this one's style was copied from, or `None` when it got
    /// [`Defaults`]. Copies are always `None`: the dispatcher passes them a zero
    /// inherit flag (`dispatcher:356`, `:860`, `:999`, `:1047`), because their
    /// struct arrived whole.
    pub inherits_from: Option<usize>,
    /// The translation `'R`' applied: new point 0 minus the source's point 0, added to
    /// every point, control point and rect entry with no clamping
    /// (`functions/0x100040d0.c:59-101`).
    pub translated_by: Option<(i16, i16)>,
    /// `H+0x22`, `H+0x24`, `H+0x25`.
    pub flags: Flags,
    /// The object `'!`' walked to, or the `'A`' a continuation points at. `None` means
    /// the self-pointer the allocator set is still in place
    /// (`functions/0x1000e8a0.c:61`). Nothing else writes it: the position field a
    /// create record starts with is *not* a link, it is the list position
    /// (`functions/0x10003b50.c:24-37`).
    pub link_target: Option<usize>,
    /// The bitmap an `'A`' cast draws, as the number its record carried at `payload[3]`.
    /// The plug-in resolves it by walking the bitmap list at `doc+0x1a4` for the entry
    /// whose id minus `doc+0x12a8` equals it (`functions/0x10004670.c:55-62`), and the
    /// base at `doc+0x12a8` is set by the host rather than by the file, so the core
    /// keeps the number and lets the caller do the subtraction. `None` for every other
    /// object.
    pub bitmap_id: Option<u16>,
    /// The bounding rectangle (`H+0x00` to `H+0x06`). Only `'L`' computes one
    /// (`functions/0x1000c890.c`); `'R`' translates it and `'F`'/`'s`' copy it, and
    /// every other record leaves it at the allocated zero - which is why this is an
    /// `Option` rather than a rectangle of zeroes.
    pub bounds: Option<Rect>,
    /// How many attribute records were applied to this object.
    pub attributes: usize,
    /// The struct's bytes, at [`Kind::struct_size`], empty for a kind that has none.
    pub storage: Vec<u8>,
    /// The string `'J`' set at `S+0x0e` of a text object, or a `'T`' name. Shift-JIS
    /// bytes with the terminator trimmed, as the plug-in keeps them.
    pub string: Option<&'a [u8]>,
    /// The name `'T`' allocated at `S+0x51`, which is a separate string from
    /// [`Object::string`]: `'T`' writes this one and `'J`' writes that one, and `'U`'
    /// duplicates both.
    pub name: Option<&'a [u8]>,
    /// The three string slots an `'A`' cast keeps at `S+0x2e + 4*index`, filled by
    /// `'J`' with an index of 0 to 2.
    pub slots: [Option<&'a [u8]>; 3],
    /// The `'A`' record's three angles, as stored. They are doubles in the plug-in and
    /// integers here; [`Object::needs`] says what a caller must do with them.
    pub angles: [i32; 3],
    /// A `'D`' record's code, arguments and rectangle, for the kinds that have them.
    pub command: Option<Command<'a>>,
    /// The four control points an `'A`' cast's three angles imply, when a caller has
    /// computed them. `None` is the normal state: the arithmetic is floating point and
    /// the operand pairing is unresolved, so the core stores the angles and leaves
    /// these empty. See [`Needs::CastCorners`].
    pub cast_corners: Option<[Point; 4]>,
}

impl<'a> Object<'a> {
    /// Writes a freshly read point list into a just-allocated object: the count at
    /// [`off::vector::COUNT`], then one 5-byte entry per point at this object's own point
    /// base, each with its flag byte left at 0 for `'C`' and `'E`' to patch
    /// (`functions/0x100088e0.c:36-72`).
    ///
    /// Points past the ones the view has are dropped rather than appended, because the
    /// struct was sized for the count the record carried and growing it would make
    /// [`Kind::struct_size`] a lie.
    pub(crate) fn set_points(&mut self, count: usize, points: Points<'_>) {
        put_u16_le(&mut self.storage, off::vector::COUNT, count as u16);
        for (at, point) in points.iter().take(count).enumerate() {
            let Some(base) = self.point_base(at) else {
                break;
            };
            put_i16_le(&mut self.storage, base, point.x);
            put_i16_le(&mut self.storage, base + 2, point.y);
        }
    }

    /// `'R`' moves a copy: the same offset added to every stored point, to every control
    /// point the shape selects, and to every entry of the bounding rectangle - wrapping where
    /// a `short` wraps, with no clamping at all, which is why a copy can end up with
    /// coordinates no other record could have written
    /// (`functions/0x100040d0.c:59-101`).
    pub(crate) fn translate_by(&mut self, dx: i16, dy: i16, count: usize) {
        for at in 0..count {
            if let Some(base) = self.point_base(at) {
                self.shift_point(base, dx, dy);
            }
        }
        if self.kind_byte() == 2 && shape_selects_control_points(self.shape_byte()) {
            for base in CONTROL_POINTS_2 {
                self.shift_point(base, dx, dy);
            }
        }
        if let Some(rect) = self.bounds {
            self.bounds = Some(Rect {
                left: rect.left.wrapping_add(dx),
                top: rect.top.wrapping_add(dy),
                right: rect.right.wrapping_add(dx),
                bottom: rect.bottom.wrapping_add(dy),
            });
        }
    }

    /// Adds an offset to one 5-byte point entry. Split out so [`Object::translate_by`] reads
    /// as the three lists it walks.
    fn shift_point(&mut self, base: usize, dx: i16, dy: i16) {
        if let Some(x) = self.i16(base) {
            put_i16_le(&mut self.storage, base, x.wrapping_add(dx));
        }
        if let Some(y) = self.i16(base + 2) {
            put_i16_le(&mut self.storage, base + 2, y.wrapping_add(dy));
        }
    }

    /// The number of points this object's *point view* has - the count `'C`', `'E`' and
    /// a renderer iterate, which is not always the stored count.
    ///
    /// `FUN_1000b840.c:22-81` defines it: a vector's vertices plus its four control
    /// points when its shape byte selects them, a text object's four control points
    /// when its box byte selects them, a graph's or a two-point command's stored
    /// points, and a cast's `count + 4`.
    #[must_use]
    pub fn point_count(&self) -> usize {
        match self.kind_byte() {
            2 => {
                let count = self.stored_count().unwrap_or(0);
                if shape_selects_control_points(self.shape_byte()) {
                    count + 4
                } else {
                    count
                }
            }
            3 => {
                let selected = self.byte(off::text::SHAPE).unwrap_or(0) & 7;
                if selected != 0 && selected < 7 {
                    4
                } else {
                    0
                }
            }
            7 | 0x0c => self.stored_count().unwrap_or(0),
            // Four more than the key-frame count: the view starts at `S+0x5d` and the
            // array `'L`' fills starts at `S+0x6c`, three entries later
            // (`functions/0x1000b840.c:77-80`).
            0x0e => self.stored_count().map_or(0, |count| count + 4),
            _ => 0,
        }
    }

    /// The stored point count: `S+0x00` for a vector, `S+0x00` for a graph, `S+0x5c`
    /// for a cast, and 2 for a two-point command.
    #[must_use]
    pub fn stored_count(&self) -> Option<usize> {
        match self.kind_byte() {
            2 | 7 => Some(usize::from(self.u16(off::vector::COUNT)?)),
            0x0e => Some(usize::from(self.byte(off::cast::COUNT)?)),
            0x0c => Some(2),
            _ => None,
        }
    }

    /// The offset of a point's 5-byte entry in the struct image, or `None` when the
    /// view has no such point. This is `FUN_1000b840.c:22-81` translated.
    #[must_use]
    pub fn point_base(&self, index: usize) -> Option<usize> {
        match self.kind_byte() {
            2 => {
                let count = self.stored_count()?;
                if index < count {
                    return Some(0x2a + index * 5);
                }
                if !shape_selects_control_points(self.shape_byte()) {
                    return None;
                }
                CONTROL_POINTS_2.get(index - count).copied()
            }
            3 => {
                let selected = self.byte(off::text::SHAPE).unwrap_or(0) & 7;
                if selected == 0 || selected >= 7 {
                    return None;
                }
                CONTROL_POINTS_3.get(index).copied()
            }
            7 => {
                if index < self.stored_count()? {
                    Some(2 + index * 5)
                } else {
                    None
                }
            }
            0x0c => {
                if index < 2 {
                    Some(index * 5)
                } else {
                    None
                }
            }
            0x0e => {
                if index < self.stored_count()? + 4 {
                    // Four more than the stored count because the plug-in's own point view of
                    // a cast starts three entries before its first key frame
                    // (`functions/0x1000b840.c:60-73`).
                    Some(off::cast::KEYS + index * 5)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// The point at an index of the point view, or `None` if the view has no such
    /// point. `FUN_1000b840.c:22-81` is the map this follows.
    #[must_use]
    pub fn point(&self, index: usize) -> Option<Point> {
        let base = self.point_base(index)?;
        Some(Point {
            x: self.i16(base)?,
            y: self.i16(base + 2)?,
        })
    }

    /// The flag byte of a point in the view, the fifth byte of its 5-byte entry.
    #[must_use]
    pub fn point_flag(&self, index: usize) -> Option<u8> {
        self.point_base(index).and_then(|base| self.byte(base + 4))
    }

    /// The four control points, in storage order. A kind that has none returns
    /// [`None`].
    #[must_use]
    pub fn control_point(&self, which: usize) -> Option<Point> {
        let base = match self.kind_byte() {
            2 => CONTROL_POINTS_2.get(which).copied(),
            3 => CONTROL_POINTS_3.get(which).copied(),
            _ => None,
        }?;
        Some(Point {
            x: self.i16(base)?,
            y: self.i16(base + 2)?,
        })
    }

    /// The vector style word at `S+0x02`, which `'w`' writes.
    #[must_use]
    pub fn style_word(&self) -> Option<u16> {
        match self.kind_byte() {
            2 => self.u16(off::vector::STYLE),
            _ => None,
        }
    }

    /// The vector shape byte at `S+0x04`, which `'t`' writes and `'d`' patches.
    #[must_use]
    pub fn shape_byte(&self) -> u8 {
        match self.kind_byte() {
            2 => self.byte(off::vector::SHAPE).unwrap_or(0),
            _ => 0,
        }
    }

    /// The twelve colour bytes, at `S+0x1a` for a vector and `S+0x25` for a text
    /// object, in file order.
    #[must_use]
    pub fn colour_block(&self) -> Option<[u8; 12]> {
        let base = colour_base(self.kind_byte())?;
        let block = self.storage.get(base..base + 12)?;
        let mut out = [0u8; 12];
        out.copy_from_slice(block);
        Some(out)
    }

    /// The three colour references the `'X`' block holds: fill 0, fill 1, pen.
    #[must_use]
    pub fn colours(&self) -> Option<(Colour, Colour, Colour)> {
        let block = self.colour_block()?;
        let colour = |range: core::ops::Range<usize>| -> Option<Colour> {
            let bytes: [u8; 4] = block.get(range)?.try_into().ok()?;
            Some(Colour::from(bytes))
        };
        Some((colour(0..4)?, colour(4..8)?, colour(8..12)?))
    }

    /// The rectangle a text object was created with, normalised to `min x, min y,
    /// max x, max y` at `S+0x00` by `FUN_1000c5c0`.
    #[must_use]
    pub fn box_rect(&self) -> Option<Rect> {
        if self.kind_byte() != 3 {
            return None;
        }
        Some(Rect {
            left: self.i16(0)?,
            top: self.i16(2)?,
            right: self.i16(4)?,
            bottom: self.i16(6)?,
        })
    }

    /// The text to draw, preferring the string `'J`' set - which is the one the
    /// plug-in renders - and falling back to the name `'T`' allocated.
    #[must_use]
    pub fn text(&self) -> Option<&'a [u8]> {
        self.string.or(self.name)
    }

    /// The four `'H`' metrics, at `S+0x17`, `S+0x19`, `S+0x1d` and `S+0x1f`.
    #[must_use]
    pub fn text_metrics(&self) -> Option<(i16, i16, i16, i16)> {
        if self.kind_byte() != 3 {
            return None;
        }
        Some((
            self.i16(off::text::WIDTH)?,
            self.i16(off::text::HEIGHT)?,
            self.i16(off::text::LEADING)?,
            self.i16(off::text::KERN)?,
        ))
    }

    /// What a caller has to supply to draw this object.
    #[must_use]
    pub fn needs(&self) -> Option<Needs> {
        match self.kind_byte() {
            0x0e if self.cast_corners.is_none() => Some(Needs::CastCorners),
            6 | 9 | 0x0c | 0x0f => Some(Needs::CommandMeaning),
            _ => None,
        }
    }

    /// The plug-in's kind byte: [`Object::raw_kind`] when a `'D`' code overwrote it, and
    /// [`Object::kind`] otherwise.
    #[must_use]
    pub fn kind_byte(&self) -> u8 {
        self.raw_kind.unwrap_or(self.kind as u8)
    }

    /// Records that the dispatcher overwrote the container's kind slot with `byte`.
    pub(crate) fn set_kind_byte(&mut self, byte: u8) {
        self.raw_kind = Some(byte);
    }

    /// Reads a native little-endian `u16` out of the struct image - the order the
    /// plug-in's own stores use.
    #[must_use]
    pub fn u16(&self, at: usize) -> Option<u16> {
        let bytes = self.storage.get(at..at + 2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    /// Reads a native little-endian `i16`. See [`Object::u16`].
    #[must_use]
    pub fn i16(&self, at: usize) -> Option<i16> {
        self.u16(at).map(|v| v as i16)
    }

    /// Reads one byte of the struct image.
    #[must_use]
    pub fn byte(&self, at: usize) -> Option<u8> {
        self.storage.get(at).copied()
    }

    /// The string the plug-in stored at one of a cast's three slots.
    #[must_use]
    pub fn slot(&self, index: usize) -> Option<&'a [u8]> {
        self.slots.get(index).copied().flatten()
    }

    /// A freshly allocated object: the header the plug-in zeroes, the struct of
    /// `storage`'s zeroed bytes, and the defaults `FUN_10008730` would leave behind if
    /// it had nothing to inherit.
    ///
    /// The list it joins is named by the caller: it is the one its kind belongs to for
    /// every record but `'G`', whose attribute selects a slot of its own
    /// (`dispatcher:361-390`).
    pub(crate) fn allocate(
        index: usize,
        page: usize,
        offset: usize,
        tag: u8,
        kind: Kind,
        position: u16,
        storage: Vec<u8>,
    ) -> Self {
        Self {
            index,
            page,
            offset,
            tag,
            kind,
            raw_kind: None,
            list: kind.list(),
            position,
            chain_prev: None,
            chain_next: None,
            attached: false,
            list_next: None,
            child_next: None,
            copy_of: None,
            inherits_from: None,
            translated_by: None,
            flags: Flags::default(),
            link_target: None,
            bitmap_id: None,
            bounds: None,
            attributes: 0,
            storage,
            string: None,
            name: None,
            slots: [None; 3],
            angles: [0; 3],
            command: None,
            cast_corners: None,
        }
    }
}

/// Whether a vector's shape byte adds its four control points to the point view.
///
/// `FUN_1000b840.c:27-33` tests `& 0xec` against 0x20, 0x40, 0x60, 0x80, 0xa0 and
/// 0xc0, so bits 2 and 3 do not matter and 0 does not select them.
#[must_use]
pub fn shape_selects_control_points(shape: u8) -> bool {
    matches!(shape & 0xec, 0x20 | 0x40 | 0x60 | 0x80 | 0xa0 | 0xc0)
}

/// Where an object kind keeps its twelve colour bytes.
#[must_use]
pub fn colour_base(kind: u8) -> Option<usize> {
    match kind {
        2 => Some(off::vector::COLOURS),
        3 => Some(off::text::COLOURS),
        _ => None,
    }
}

/// The bases of a vector object's four control points, 5 bytes apart, the fifth being
/// the per-point flag (`functions/0x1000b840.c:34-45`).
pub const CONTROL_POINTS_2: [usize; 4] = [0x06, 0x0b, 0x10, 0x15];

/// The bases of a text object's four control points (`functions/0x1000b840.c:50-61`).
pub const CONTROL_POINTS_3: [usize; 4] = [0x39, 0x3e, 0x43, 0x48];

/// The offsets a builder writes and an attribute record patches.
///
/// Each constant is `docs/format/records.md`'s offset for the field named beside it,
/// and every function that writes one cites the pseudocode line that does it. They
/// are public because [`Object::storage`] is: a caller that reads a field the crate
/// has no accessor for yet should be reading it at the plug-in's offset, not at one
/// it guessed.
pub mod off {
    /// Kind 2: a vector object, `0x2a` bytes of style before the points.
    pub mod vector {
        /// `S+0x00`: the point count.
        pub const COUNT: usize = 0x00;
        /// `S+0x02`: the style word `'w`' writes; the default is 0x0040.
        pub const STYLE: usize = 0x02;
        /// `S+0x04`: the shape byte `'t`' writes.
        pub const SHAPE: usize = 0x04;
        /// `S+0x05`: the byte `'d`' writes.
        pub const SHAPE_AGAIN: usize = 0x05;
        /// `S+0x1a`: the twelve `'X`' bytes, in file order.
        pub const COLOURS: usize = 0x1a;
        /// `S+0x29`: forced to 0 for a kind-2 object by the `'X`' builder
        /// (`functions/0x100044d0.c:50-52`), and the last byte of the 16-byte region
        /// `'r`' copies.
        pub const FORCED_ZERO: usize = 0x29;
    }

    /// Kind 3: a text object, 0x55 bytes.
    pub mod text {
        /// `S+0x09`: the name length `'T`' writes, and the cap `'J`' enforces
        /// (`dispatcher:514`, `functions/0x10004290.c:44`).
        pub const NAME_LEN: usize = 0x09;
        /// `S+0x0a`: `'H`' `payload[0]`.
        pub const HINT_A: usize = 0x0a;
        /// `S+0x0b`: the shape byte, written by `'H`' twice and patched by `'d`'.
        pub const SHAPE: usize = 0x0b;
        /// `S+0x0c`: `'f`'.
        pub const F: usize = 0x0c;
        /// `S+0x0d`: the type byte, from `'J`', default 0x80.
        pub const TYPE: usize = 0x0d;
        /// `S+0x12`: `'e`', clamped to 0..0xfa.
        pub const E: usize = 0x12;
        /// `S+0x13`: `'d`'.
        pub const D: usize = 0x13;
        /// `S+0x14`: `'a`'.
        pub const A: usize = 0x14;
        /// `S+0x15`: `'o`'.
        pub const O: usize = 0x15;
        /// `S+0x16`: `'H`' `payload[12]`, only when `attr > 12`.
        pub const HINT_B: usize = 0x16;
        /// `S+0x17`: `'H`' `payload[4]`, the width, clamped 2…4000.
        pub const WIDTH: usize = 0x17;
        /// `S+0x19`: `'H`' `payload[2]`, the height, clamped 2…400.
        pub const HEIGHT: usize = 0x19;
        /// `S+0x1b`: `'H`' `payload[10]`, the strikeout, only when `attr > 10`.
        pub const STRIKEOUT: usize = 0x1b;
        /// `S+0x1d`: `'H`' `payload[6]`, external leading, clamped -100…2000.
        pub const LEADING: usize = 0x1d;
        /// `S+0x1f`: `'H`' `payload[8]`, the kern offset, clamped -100…2000.
        pub const KERN: usize = 0x1f;
        /// `S+0x25`: the twelve `'X`' bytes, in file order.
        pub const COLOURS: usize = 0x25;
        /// `S+0x31`: `'$`' sub-command 0, four bytes.
        pub const DOLLAR_0: usize = 0x31;
        /// `S+0x35`: `'$`' sub-command 1, four bytes.
        pub const DOLLAR_1: usize = 0x35;
    }

    /// Kind `0x0e`: a cast, `n*5 + 0x71` bytes.
    pub mod cast {
        /// `S+0x00`: destination x.
        pub const X: usize = 0x00;
        /// `S+0x02`: destination y.
        pub const Y: usize = 0x02;
        /// `S+0x04`: `payload[0x0f]`, `difc`'s radius.
        pub const R: usize = 0x04;
        /// `S+0x0e`: the width `difc` names `wd`, from `payload[0x11]`
        /// (`functions/0x10004670.c:73-74`); a cast is scaled by it.
        pub const WD: usize = 0x0e;
        /// `S+0x18`: the height `difc` names `hd`, from `payload[0x13]`
        /// (`functions/0x10004670.c:75-76`).
        pub const HD: usize = 0x18;
        /// `S+0x22`: `payload[7]`, texture-space u.
        pub const U: usize = 0x22;
        /// `S+0x24`: `payload[9]`, texture-space v.
        pub const V: usize = 0x24;
        /// `S+0x6c`: the first key frame an `'L`' after this `'A`' supplied. It is three
        /// entries past [`cast::COUNT`]'s point array, because the point view's first three
        /// entries are the corners (`functions/0x10006110.c:651-652`).
        pub const KEYS_CONT: usize = 0x6c;
        /// `S+0x5a`: `payload[6]`, the deepest layer.
        pub const MAX_LAYER: usize = 0x5a;
        /// `S+0x5b`: `payload[5]`, which motion graph drives it.
        pub const MOTION: usize = 0x5b;
        /// `S+0x5c`: the key-frame count that sizes the struct.
        pub const COUNT: usize = 0x5c;
        /// `S+0x5d`: key frame 0, stride 5.
        pub const KEYS: usize = 0x5d;
    }

    /// Kind `0x09` and `0x06`: a `'D`' command's shared prefix.
    pub mod command {
        /// `S+0x00`: the rectangle's left.
        pub const RECT: usize = 0x00;
        /// `S+0x08`: the code byte, which overwrites the rectangle's fifth short
        /// (`functions/0x10008170.c:88-91`).
        pub const CODE: usize = 0x08;
        /// `S+0x21`: the b16 parameter codes 1, 2, 0x1f and 0x23 read.
        pub const PARA: usize = 0x21;
    }
}

/// What a caller has to supply for an object this build cannot finish on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    /// An `'A`' cast's four control points, which the plug-in computes in floating
    /// point from the three angles - `docs/records-objects.md`, open question 1.
    CastCorners,
    /// What a `'D`' code does. The kind, rectangle, code and argument are all here;
    /// the behaviour is the next layer's, and `docs/STATUS.md` lists which codes have
    /// been read in the render path.
    CommandMeaning,
    /// The 257-entry table a `'Q`' graph stands for. A blended item whose weights a
    /// graph would remap cannot be finished without it, and the sampler that makes it -
    /// `FUN_1000d130`, which forces every graph point to a curve point and hands the list
    /// to the same routine the `'Q`' renderer uses (`functions/0x1000d130.c:26-51`) - is
    /// not reimplemented here. `docs/draw-path.md` has the call chain, and
    /// [`crate::plan::Weights::remapped`] is the hook a caller that has a table uses.
    MotionTable,
}

/// How a scene is built, for the handful of behaviours that depend on who is asking.
///
/// The plug-in's caller passes a container object and a mode
/// (`functions/0x10004d50.c:38-40`), and several records gate on both. A player has
/// the mode a viewer has and always has a container, so the defaults are the ones that
/// *do* the work; a tool reproducing some other host sets the fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// The dispatcher's seventh argument, which is a fact about the caller and not about
    /// the file. Five records look at it and nothing else does: `'B`' writes its show
    /// flag only at 0 (`dispatcher:305`), `'D`' passes it down so that mode 1 skips the
    /// writes of its own codes (`:331`), `'I`' writes the size only at 0 and 5 (`:473`),
    /// `'S`' skips its label at 1 (`:792`) and `'Z`' selector 1 stores its colour only at
    /// 0 (`:873`).
    pub driver_mode: u8,
    /// Whether the caller had a container to attach objects to. With one, the
    /// plug-in stores it in `H+0x10` - and `FUN_10003d60.c:22` refuses to follow a
    /// key-frame chain through an object that does not have it.
    pub has_container: bool,
    /// Frames per second, for a caller that wants seconds. The file does not say: the
    /// plug-in counts frames and its `SetTimer` interval was never recovered
    /// (`docs/STATUS.md`, open question 2), so the core keeps time in frames and
    /// centiseconds and this exists only so that a caller's timing lives in one
    /// place.
    pub fps: Option<u32>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            driver_mode: 0,
            has_container: true,
            fps: None,
        }
    }
}

impl Policy {
    /// The number of frames in `cs` centiseconds, using [`Policy::fps`] when the
    /// caller supplied one.
    ///
    /// This is the only place the core converts time at all, and it rounds half up the
    /// way the plug-in's own centisecond arithmetic does.
    #[must_use]
    pub fn frames_in(&self, cs: i32) -> Option<i32> {
        let fps = self.fps?;
        i32::try_from(i64::from(cs) * i64::from(fps) / 100)
            .ok()
            .map(|v| if v < 0 { 0 } else { v })
    }
}

/// The plug-in's compiled defaults for an object with nothing to inherit from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Defaults;

impl Defaults {
    /// A vector object's style word, `S+0x02` (`functions/0x10008730.c:61`).
    pub const STYLE_WORD: u16 = 0x0040;
    /// A text object's type byte, `S+0x0d` (`functions/0x10008730.c:73`).
    pub const TEXT_TYPE: u8 = 0x80;
    /// The header-rect seeds `'L`' starts from before it walks its points:
    /// `min = 0x7fff`, `max = -0x7fff` (`functions/0x100088e0.c:29-33`).
    pub const RECT_OPEN_MIN: i16 = 0x7fff;
    /// See [`Defaults::RECT_OPEN_MIN`].
    pub const RECT_OPEN_MAX: i16 = -0x7fff;
    /// The colour the file-open path writes at `show+0x114` before it reads a byte of
    /// the file: white, in `0xrrggbb` order (`functions/0x10004a90.c:31`, `:72`).
    pub const SHOW_COLOUR: u32 = 0xff_ffff;
    /// The byte the same path writes at `show+0x118` (`:32`, `:74`). `'B`' at driver
    /// mode 0 overwrites it with 0 when its second word is odd, so a file's only power
    /// over this byte is to clear the default - which is why [`Document`] keeps a
    /// [`bool`] and calls the default `true`
    /// (`functions/0x10006110.c:305-316`, `docs/STATUS.md`).
    pub const SHOW_FLAG: bool = true;
    /// And `0` at `show+0x11c`, which no record other than `'B`' ever writes
    /// (`functions/0x10004a90.c:33`, `:75`).
    pub const SHOW_ZERO: u8 = 0;
}

/// Writes a native little-endian `u16` into a struct image, doing nothing if it would run
/// past the end - which is how a corrupt object's struct stays the size
/// [`Kind::struct_size`] says it is.
fn put_u16_le(storage: &mut [u8], at: usize, value: u16) {
    let bytes = value.to_le_bytes();
    if let Some(slot) = storage.get_mut(at..at + 2) {
        slot.copy_from_slice(&bytes);
    }
}

/// Writes a native little-endian `i16`. See [`put_u16_le`].
fn put_i16_le(storage: &mut [u8], at: usize, value: i16) {
    put_u16_le(storage, at, value as u16);
}
