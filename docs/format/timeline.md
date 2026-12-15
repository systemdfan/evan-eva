# EVA timing: pages, frames, and key-frame pairs

Status: **confirmed** for everything a plan needs — which frame a moment lands on, what
is on it, in what order, and how far between two key frames the picture is. The one
number that is not recovered is where the playhead comes from (§9).

Ground truth: `npeva32.dll` Ver. 2.81, Ghidra 12.2 export. Cites are `alias:NNN` against
the table below, which is the same corpus `docs/draw-path.md` analyses.

| Alias | Function | Role |
|---|---|---|
| `driver` | [`0x10004d50.c`](../../research/ghidra/decompiled/functions/0x10004d50.c) | the read driver: one call per page, makes the nodes |
| `dispatcher` | [`0x10006110.c`](../../research/ghidra/decompiled/functions/0x10006110.c) | the record dispatcher; `'P'` is `dispatcher:741-756` |
| `node` | [`0x1000eba0.c`](../../research/ghidra/decompiled/functions/0x1000eba0.c) | allocates a frame node |
| `attach` | [`0x1000ea60.c`](../../research/ghidra/decompiled/functions/0x1000ea60.c) | puts an object on one of a node's two lists |
| `eval` | [`0x100050a0.c`](../../research/ghidra/decompiled/functions/0x100050a0.c) | the page evaluator |
| `builder` | [`0x1000fac0.c`](../../research/ghidra/decompiled/functions/0x1000fac0.c) | the frame preparer: stamps the clock |
| `pair` | [`0x100101c0.c`](../../research/ghidra/decompiled/functions/0x100101c0.c) | the key-frame pair walk and the weight formula |
| `walker` | [`0x100162b0.c`](../../research/ghidra/decompiled/functions/0x100162b0.c) | the draw walk that reaches a device |
| `walker2` | [`0x10015e10.c`](../../research/ghidra/decompiled/functions/0x10015e10.c) | the other draw walk, same four kinds |
| `blend` | [`0x1000b300.c`](../../research/ghidra/decompiled/functions/0x1000b300.c) | blends one coordinate |
| `colour` | [`0x1000afe0.c`](../../research/ghidra/decompiled/functions/0x1000afe0.c) | blends two bytes of a colour reference |
| `table` | [`0x1000e760.c`](../../research/ghidra/decompiled/functions/0x1000e760.c) | the `'Q'` motion-graph remap of a weight |

The Rust model is `crates/evan/src/plan.rs`; its tests in `crates/evan/tests/plan.rs`
transcribe the same lines.

## 1. A page is a call, and a call makes a node

`'P'` returns 1 and the driver reads any positive result as the end of its own call: it
stores the duration and the page number on a node of the show's chain and hands back to the
host, which calls again for the next page (`dispatcher:741-756`, `driver:63`, `driver:141-161`).
The next call reads into that node (`0x1000eaf0.c:17-28`). So a page is a call, and the node
it fills is what the draw path later walks. The node is allocated by `node:18`, which writes
exactly one field: a duration of 100 at `+0x1c`.

The node's own layout, and the attach routine that decides which of its two lists an object
lands on, are tabulated in `docs/draw-path.md` §3.6.

## 2. Which page's objects, and which page's duration

The exception in `driver:141-161` decides what a whole file means:

```
if (container->number == 0)  node = container;               // re-used, not allocated
else                         node = alloc();  splice after the container
node->duration = doc.duration_of_the_'P'_just_read;          // +0x1c
node->number   = container->number + 1;                      // +0x18
```

The host's own node starts at number 0, so the file's *first* `'P'` stamps its duration on
that node instead of allocating a second one — and the next call's container is still the same
tail, so page 1's objects land on it too. Every `'P'` from the second onwards allocates. With
pages numbered as `scene::Scene` numbers them:

```
frame j  =  the objects page j + 1 created, plus page 0's objects on frame 0
hold j   =  the duration page j carried, which is the 'P that made this node
frames   =  count of 'P records  =  pages - 1
```

Each node therefore carries the duration of the page that filled its predecessor and the
drawings of the page that followed it. Three consequences, all confirmed:

* a file with no `'P'` at all is one frame held for the allocator's 100 (`node:22`);
* the trailing page, which no `'P'` closes and which the plug-in still reads, is where the
  last frame's drawings are;
* an empty page is still a frame — the page record makes the node, not the objects.

The corpus fits the model: no sample creates an object on its first page
(`python tools/page_stats.py`, `objects=0` on every `page 1` line), and the largest is 86
pages / 85 frames. Below level 4 the evaluator zeroes the *last* node's duration
(`eval:69-72`, where `0x1000f210.c:21-23` is just the next-node read) — but no sample is below
level 4, all fourteen are `0x0100`, `0x0101` or `0x0110`, so a file's last page really is held
for its own duration.

## 3. The clock

`builder` walks the node chain once per preparation pass. At the head of each node's
iteration it stamps the running total into the node's first word (`builder:80`); at the tail
it advances that total by the node's duration, **only when the node's gate byte `+0x1b` is 0**
(`builder:162-165`), and writes a carry into `+0x22` (`builder:164`, `builder:167-169`).

So `node+0x00` is the frame's start in centiseconds since the first frame, and a gated frame —
one whose `'D`' code `0x0f`, `0x10` or `0x11` left a non-zero `+0x1b` (`0x10008170.c:244-267`) —
shares the clock with the frame after it and is never what a moment lands on. That is the whole
of the plug-in's timeline arithmetic, and it is why `plan::Timeline` can be computed from the
scene alone.

The frame number at `node+0x18` is 1-based (`eval:54`, `eval:794-795`, `driver:158-160`) and
16-bit, so it wraps at 32 768 frames; `plan::Frame::index` is 0-based and a `usize`, and
deliberately does not reproduce the wrap.

## 4. What is on a frame, in what order

A node has two lists: `+0x0c` the draw list, `+0x10` the side list. `attach` appends to the
tail of the one its `list` argument selects (`attach:31`, `attach:38`, `attach:57`,
`attach:62`), and every walk steps through it on `H+0x14`. The evaluator moves kinds 7, 9,
`0x0c` and `0x0f` out of the draw list at *every* level (`eval:798-831`), and a placeholder
changes list according to the kind its key-frame pair resolved to, not its own
(`eval:802-805`) — which is why the plan resolves pairs before it classifies anything.

The draw path walks the draw list and then, only in animated mode, the side list
(`walker:55-114`, `walker:116-165`), on the same `H+0x14` link. Animated mode means the draw
mode's low byte is 6 (`walker:58`); everywhere else the object is drawn exactly as stored, with
a pair block faked up around it so all three object slots are the object itself
(`walker:69-77`) — no key-frame walk, no visibility test.

**Why some objects are not drawn.** In animated mode the walk skips an object whose header byte
`H+0x24` is non-zero (`walker:59`, and the side list at `walker:118`). Three things write it:
the allocator stores `level < 3` into every new object (`0x10003b50.c:40`), which is 0 at every
level a real file uses; `'z'` sets it (`dispatcher:1058-1061`); and below level 4 the evaluator
overwrites it for every object of every node — 1 exactly when the object has a key-frame partner
on the previous frame and none on the next (`eval:77-89`, with the two partner tests at
`0x1000ebe0.c:21-38` and `0x1000ec30.c:21-38`). That last rule hides the *last* key frame of a
chain, which exists only to be blended toward: the object before it is drawn, interpolated
toward the hidden one. `plan` recomputes the rule instead of trusting the byte, because on an old
file the byte the file set is not what the draw path sees. On the corpus nothing is hidden: no
file is below level 4 and none carries a `'z'` record.

## 5. The pair block

`pair` is the plug-in's entire interpolation state, and it is a five-word block:

| slot | written | holds |
|---|---|---|
| `[0]` | `pair:139` | the object the walk named |
| `[1]` | `pair:39`, `pair:87-95`, `pair:105` | the object the switch draws, weighted by `[4]` |
| `[2]` | `pair:38`, `pair:87-94`, `pair:107` | the object blended toward, weighted by `[3]` |
| `[3]` | `pair:90`, `pair:108`, `pair:135`, `pair:150` | the later weight, clamped `0..=256` |
| `[4]` | `pair:151` | `256 - [3]` |

It walks the key-frame chain backwards through `H+0x0c` and forwards through `H+0x08`,
expecting **one frame per step** in each direction and giving up when a step is not
(`pair:50-75`). The backward walk starts on the object itself, which is why any object that is
not a placeholder always ends up "drawn"; the forward walk starts at `chain_next`. Both walks
step *through* kind-5 placeholders, remembering the last one behind and the first one ahead.
It returns a flag byte:

| flag | meaning | weight |
|---|---|---|
| 1 | drawn side only — `[1]` and `[2]` are the same object | forced to 0 (`pair:85-91`) |
| 2 | later side only — `[1]` and `[2]` are the same, later object | forced to 0 (`pair:93-96`) |
| 3 | a real pair | computed (`pair:100-108`) |
| 0 | only a placeholder, when its chain ran out | **the caller's seed survives** |

Two sides of *different kinds* are not a pair: the plug-in falls back to flag 1 (`pair:99`).
Since flags 1 and 2 put one object in both slots, and blending an object with itself takes the
branch that returns it unchanged (`blend:36-38`), **the seed cannot matter for any object that is
not a real pair** — which is what makes the unresolved offset of §9 harmless.

## 6. The weight

For a flag-3 pair (`pair:100-108`), with the three nodes' stamped start times:

```
earlier = node_of(drawn)+0x00                      // pair:100
span    = (unsigned)(node_of(later)+0x00 - earlier); if (span < 1) span = 1   // pair:101-104
w       = (uint)((earlier * 0xffffff + node_of(named)+0x00 + offset) * 0x100) / span
                                                     // pair:108, then clamped at pair:140-150
```

`0xffffff` is `2^24 - 1`, and the product is a 32-bit `int`, so the first term is congruent to
`-256 * earlier` once the `* 0x100` lands: the formula is
`(named_start + offset - earlier_start) * 256 / (later_start - earlier_start)`, which is what
`plan::Weights::linear` computes with both start times at zero. `plan::Weights::between` keeps
the plug-in's own wrapping form anyway, because two of its consequences are not the obvious
ones: **nothing clamps the numerator**, and the division reads the wrapped numerator as
**unsigned**. An offset that puts the numerator below zero therefore gives no negative weight
but a quotient out of a number near 2^32, and it is the reinterpreted bits the clamp sees —
`pair:140-149` clamps to 0 from below and to 256 above, so
`between(0, 0, -1, 256) == 256` while `between(0, 0, -1, 1) == 0`.

A kind-`0x0e` object overwrites the weight again, for flags 1 and 2 only, with a different
denominator — the *duration* of a node plus a node delta, cast to unsigned
(`pair:111-135`). Two edges follow from that cast and are modelled explicitly: a negative
divisor becomes a huge unsigned number and the weight comes back 0, and an exactly zero divisor
is a division by zero the plug-in would fault on, so the core keeps that division in a checked
helper that answers `None` and leaves the weight the flag wrote alone rather than inventing a
value.

## 7. The blend

`blend` mixes one coordinate (`blend:33-63`):

```
if (drawn == toward) return drawn;               // :36-38 — and no clamp at all
r = [4] * drawn + [3] * toward;                  // :40
r = (r + (r >> 31 & 0xff)) >> 8;                 // :41
clamp r to -32000 ..= 32000                      // :43-45, :54-62
```

`>> 31 & 0xff` adds 255 to a *negative* product before an arithmetic shift, which pulls it back
toward zero: the expression as a whole is truncating `r / 256`, so an exact midpoint falls on
the **drawn** side. That is the opposite of the round-half-up `(a + 1 + b) / 2` the core's
builder uses when it *derives* a point (`mean`, `crates/evan/src/builder.rs`), and a backend that
halves instead of truncating disagrees with the plug-in on half of all frames.

Colours use the same two weights through `colour`, which has exactly two byte lanes — byte 0
and byte 3 — never reads bytes 1 or 2, and clamps a byte below 1 to 0 and one at or above `0xff`
to 255 instead of to 32000 (`colour:25-59`, `colour:60-82`; see `docs/draw-path.md` §5.10 for
what is unresolved about its return value). The kind-3 style merge interpolates one short at
style `+0x17` with the same truncating idiom and caps it at 4000
(`0x100124e0.c:267-280`).

## 8. The `'Q`' motion graph

A graph can replace the weight with a table value. `table` looks the item up by matching the
drawn object's motion record, then uses the *weight as the index*: below 1 → `table[0]`,
above `0xff` → `table[0x100]`, otherwise `table[weight]`, and rewrites both slots
(`table:80-92`). When it finds no record, no owning frame or no matching item it returns the
**pair block itself** (`table:25`, `:29`, `:33`, `:72`, `:96`), so the blend's weight reads are
the block's own `[3]`/`[4]` and the seed survives — outside a motion graph the caller's number
is the number that draws.

The table is built at preparation time from each node's own kind-7 objects
(`builder:139-155`, which calls `0x1000d130.c:26-51`) and keyed on the object's motion record.
Which objects share a record is decided by `H+0x25`: the first object of the file carrying a
number there claims one and every later object of the same number joins it and loses its byte
(`eval:742-778`); below level 4 only, a per-node counter additionally hands each graph's record
to the objects whose `H+0x22` matches it (`eval:593-601`). The core replays both selectors while it
builds a plan, and what it decides is readable as `plan::Item::graph` per object and
`plan::FramePlan::graphs` per frame.

**Open:** nobody in the dump writes `item[1]…item[0x100]`, i.e. the 257 curve values themselves.
`0x1000d130.c:50` calls `FUN_10001c30` and its output buffer `(int)param_1 + 0x1da` cannot be
squared with the 0x20a-byte item (`0x1000d130.c:48-50`), so the sampler is named but not
reimplemented; `scene::Needs::MotionTable` is how the core says so.

## 9. What the caller supplies, and what is not recovered

One integer separates a plan from a still render: how far the playhead is into the frame it is
drawing. Both draw walkers take it as an argument and both hand it to `pair` as the addend of
§6 (`walker:60`, `walker2:98`) — but they seed the block differently:

* `walker:50-51`: `[3] = param_5`, `[4] = 256 - param_5` — the caller's number, raw.
* `walker2:79-84`: `[3] = (param_6 << 8) / max((short)(node+0x1c), 1)` — the same number
  normalised by the node's own duration.

So the two disagree about the *unit* of the argument. The dump has one caller of either,
`0x1000e5e0.c:17`, and it passes 0 — no path in the dump proves which unit a real host passes.
The two readings coincide when the pair is one frame apart and the node's duration is 256 units,
because then §6 reduces to `offset * 256 / duration`; that is why the difference is invisible on
most files. `plan::plan_with` therefore takes the offset as an argument, and a caller passing 0
is "at the earlier key frame", not "half way".

What remains open is upstream of that argument: the `SetTimer` interval that fixes frames per
second is a stub in the dump, and the speed factor at `doc+0x12ae` has no readable reader
(`docs/STATUS.md` items 2 and 7). Everything downstream of a given offset is settled.

## 10. What the core makes of it

| plug-in | core |
|---|---|
| the node chain, prepared by `builder` | `plan::Timeline`, `plan::Frame` |
| a moment on that clock | `plan::Timeline::locate`, `plan::frame_at` |
| the pair block | `plan::Item` — `named`, `drawn`, `toward`, `pair`, `weights` |
| `blend`, `colour` | `plan::Weights::blend`, `blend_point`, `blend_colour` |
| the draw walk | `plan::FramePlan::items`, then `.side`, then `.walked()` |
| `'S`' text, `'D`' commands, the frame itself | `plan::PlayerEvent::{Labelled, Command, FrameShown}` |

The core has no device and no clock, so nothing here is a side effect: what the plug-in does to
a DC becomes an `Item`, and what it does to the *host* becomes a `PlayerEvent` a host may ignore.
The frame's own identity is reported first (`PlayerEvent::FrameShown`) because a host that owns
the clock needs it before it can ask for the next moment.

## 11. What the fourteen files say about the clock

Written by a host rather than by the DLL. `examples/browser/play.mjs --all` walks every sample in the
corpus one centisecond at a time and asks `plan::Timeline::locate` which frame is there, which is the only
question a player that owns its own clock ever gets to ask. Three things fall out, and the third is the one
a host has to get right.

**The windows tile.** On all fourteen files, every frame that is found at all is found at exactly its own
`Frame::start_cs`; no two windows overlap, no gap appears between one and the next, and
`start_cs + hold_cs` is the next window's first centisecond. `Timeline::total_cs` is the sum of the holds,
which is what §3 predicts: `builder:162-165` advances the running total by the duration and nothing else
touches it. Holds run from 10cs to 800cs across the corpus (`M1O47NPI` 10 to 500, `9vae-stamp` 20 to 800,
`difc-nested` 100 to 250).

**Not every frame has a window.** Three files have frames no moment reaches. Two of them are the gated
frames §3 predicts: frame 0 of `9vae-05munch`, and frames 0, 12, 20 and 28 of `M1O47NPI`, which are four of
its 36. The third is not gated: frame 3 of `difc-nested` has no window because the page that would hold it
declares `durationCs = 0`, so five pages come down to four frames and 450cs = 250 + 100 + 100. A gate and a
zero duration reach the same place from two different directions in the same two lines of `builder`, which
is why a host cannot tell them apart from the clock alone.

**A frame nobody lands on is a frame whose events never fire.** `locate` answers with the frame a moment is
inside, so a moment-driven player never turns those frames' `'D`' codes into [`PlayerEvent`]s: the
`'D'` gate that hid the frame also hides everything it asks the host to do. That is not a player's bug and
not a fixable one at that layer: it is the same `frame` verb answering the same question the plug-in asked,
and the frame-number entry point `plan::plan_with` is not on either front door. It is open work
([`docs/STATUS.md`](../STATUS.md)), and it is the reason a host reports a skipped frame from a hole in the
clock rather than from a gap in the frame numbers. A player that counted number gaps would report a loss at
the start of `9vae-05munch` and at every gate in `M1O47NPI`, which is a report that the show broke when it
did exactly what the file said.
