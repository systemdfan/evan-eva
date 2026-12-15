# The draw path — the `'X'` style/colour model, `FUN_100050a0`, and `FUN_1000fac0`

Analysis of `npeva32.dll` (Ver 2.81) from the Ghidra pseudocode corpus in
[`research/ghidra/decompiled/functions`](../research/ghidra/decompiled/functions)
(942 written functions; `decompile-index.json` → `target_sha256`
`9f654c49c15da36a33d007064af13aa851058d94ccb38a158442ad36dee0a4c7`).

It answers two questions:

1. **What is the style/colour model behind the `'X'` record?** — where the bytes land, which
   keyframe wins, how they become GDI objects, and where alpha lives.
2. **What does `FUN_100050a0` do, and how does `FUN_1000fac0` turn its work into pixels?**

Every claim cites `functions/0x<addr>.c:<line>` (relative to `research/ghidra/decompiled/`) and was
checked against the text **currently on disk**. Claims are marked **confirmed** (read directly from
pseudocode) or **inferred** (my reading of structure names, magnitudes, calling conventions). What
pseudocode cannot settle is listed in [Needs live tracing](#needs-live-tracing) rather than asserted
here. Read [Corpus snapshot](#corpus-snapshot) first — the corpus was regenerated during this
analysis and some earlier findings had to be withdrawn.

Sibling document: [records-objects.md](records-objects.md) holds the on-disk record layouts and the
per-kind runtime object tables; this document references them instead of repeating them.

---

## Notation

Ghidra types almost every pointer as `int`, `short *` or `undefined4 *` and scales offsets by that
type. All offsets below are **byte offsets**; where Ghidra printed `*(x *)(ptr + 0x1a)` the offset is
already a byte offset, and where it printed `ptr[2]` the byte offset is `2 * sizeof(*ptr)`.

| Name | Meaning |
|---|---|
| `doc` | the document block; entry points receive it as `param_1`. |
| `renderer` | `*(int *)(doc + 0xc)` — the GDI-side block (`functions/0x10002ee0.c:26`). |
| `page` | page block: `page+4` = keyframe-record list (`page+8` copied in at `functions/0x100050a0.c:64`-`:66`), `page+8` = frame list, `page+0x10`/`+0x12` = x/y scale shorts. **The `+4`/`+8`/`+0x10`/`+0x12` layout is the reader's `param_2`** — `FUN_10004350` calls `FUN_10004d50(doc, page, 0)` (`functions/0x10004350.c:23`) and `'I'` writes that same `+0x10`/`+0x12` pair, so this is the block the record layer calls the `show` (`docs/format/records.md`); it also carries `'B'`'s `+0x114`–`+0x11c` and `'Z'`'s `+0x122`. |
| `frame` | frame **node**: `frame+0x00` = its start on the file's own clock, `frame+0xc` = primary object list, `frame+0x10` = secondary list, `frame+0x18` = frame number, `frame+0x1c` = duration, `frame+0x1e` = draw-item list head, `frame+0x24`/`+0x28` = the frame's kind-9/kind-0xc object, `frame+0x1b` = gate byte; full table in §3.6 (`functions/0x100050a0.c:712`, `:715`, `:794`; `functions/0x1000fac0.c:80`, `:94`, `:119`, `:130`, `:136`, `:147`, `:162`). |
| `H` | object header: `H+0x18` = kind byte, `H+0x1a` = style pointer, `H+0x08`/`+0x0c` = doubly-linked chain, `H+0x14` = singly-linked chain, `H+0x10` = owning frame (`functions/0x100050a0.c:90`, `:92`, `:808`-`:815`, `:596`, `:657`). |
| `struct` | one **point record** of the object: `FUN_1000b840(H, i)` returns the i-th, **stride 5 bytes** — x at +0, y at +2, flag byte at +4 — first point at `S+0x2a` (kind 2, `functions/0x1000b840.c:25`), `S+2` (kind 7, `:66`), `S+0`/`S+5` (kind 0xc, `:71`-`:74`), `S+0x5d` (kind 0xe, `:79`); coordinates are clamped to ±32000 (`functions/0x1000b300.c:43`-`:56`). |
| `S` | the object's **style record** = `*(int *)(H + 0x1a)` (`functions/0x100044d0.c:23`, `functions/0x1000f260.c:22`, `functions/0x100137d0.c:49`-`:50`). |

Two objects are always drawn as a pair: `FUN_100137d0` reads object A from `param_4+4` and object B
from `param_4+8` (`functions/0x100137d0.c:47`-`:50`), and `FUN_10017d70` uses the one with the
*smaller* frame number as the style source (`functions/0x10017d70.c:51`-`:53`). **Inferred:** A and B
are the previous and next keyframe of the object.

---

## 1. Answer in brief

**The style model.** `'X'` creates nothing: it writes **12 bytes into an existing object's style
record** `S` — at `S+0x1a` for kind 2 (shapes), `S+0x25` for kind 3 (text/boxes) — and silently does
nothing for any other kind (`functions/0x100044d0.c:20`-`:30`). The 12 bytes are three 4-byte
*colour references*:

| slot | kind 2 | kind 3 | role |
|---|---|---|---|
| colourRef 0 | `S+0x1a`…`S+0x1d` | `S+0x25`…`S+0x28` | the **fill** colour (`CreateSolidBrush`) |
| colourRef 1 | `S+0x1e`…`S+0x21` | `S+0x29`…`S+0x2c` | the **second** colour (hatched/2-colour fill) |
| colourRef 2 | `S+0x22`…`S+0x25` | `S+0x2d`…`S+0x30` | kind 2: the **pen** (RGB in bytes 0-2, byte 3 = the pen *style bucket*, §5.7) · kind 3: the **text** colour (§5.4) |
| extra pen byte | `S+0x29` | — | pen colour byte 3; `'X'` zeroes it for kind 2 |
| box colour | — | `S+0x31`…`S+0x34` | the drop-box/shadow fill; its alpha byte is swapped for the mean of the two fill alphas while drawing (§5.4) |
| pen colour | — | `S+0x35`… | kind 3 reads its pen colour here, not from colourRef 2 |

Each colourRef is a `COLORREF` plus a fourth byte, and **byte 0 is red**: the plug-in hands the group to
`CreateSolidBrush` after a shuffle that keeps bytes 0, 1, 2 in the same bit positions
(`functions/0x1001a340.c:20`-`:27`, and `functions/0x1001a3d0.c:20`-`:28` is the same shuffle with the
fourth byte left in place), and a `COLORREF` is `0x00BBGGRR` — so byte 0 = red, 1 = green, 2 = blue,
3 = alpha. `difc` agrees (`research/prior-art/difc/struct.html:43`, "use windows' define, [0]:r(ed),
[1]:g(reen), [2]:b(lue), [3]:a(lpha)"), which is also what `body::Colour` stores. An earlier revision of
this line had bytes 0 and 2 the other way round; the pen-style bucket of §5.7 is what made the mistake
look plausible, because it overwrites byte 2 whichever channel that is.
**Alpha never travels with the brush**: `CreateSolidBrush` is fed a colour whose top byte
has been masked off, and the alpha bytes (`S+0x1d`/`S+0x21` for kind 2, `S+0x28`/`S+0x2c` for kind 3)
are read separately (`functions/0x1001a340.c:20`, `functions/0x100137d0.c:183`).

Two *other* bytes in the style record header drive everything else:
`S+0x04` (kind 2) and `S+0x0b` (kind 3). They are anchor/frame flags, they are recomputed by
`FUN_100050a0`, and specific bit patterns in them mean "this colour slot is unset — inherit the one
before it" (`functions/0x100050a0.c:722`-`:733`).

**Alpha vs opacity.** Alpha only matters on the *hatched / two-colour* path. `FUN_1001ea80` bails out
immediately when the fill, second-colour and pen alpha bytes are all `0xff`
(`functions/0x1001ea80.c:64`-`:66`), and the caller only selects that path when at least one of the
two fill alphas is not `0xff` (`functions/0x100137d0.c:179`-`:188`). Fully opaque shapes go through
`FUN_1001a340`/`FUN_1001a3d0` + `FUN_10019f00` (`functions/0x100137d0.c:227`-`:228`,
`functions/0x10013dc0.c:26`).

**Between keyframes.** The two keyframes of an object stay two objects; nothing is materialised until
draw time. The draw walker finds the pair with `FUN_100101c0`, which walks the object's own chain one
node per step and computes a weight from the two nodes' stamped start times, and geometry
(`FUN_1000b300`) and colour (`FUN_1000afe0`) are then blended with **the same two byte-scaled weights**
`ctx+0x0c` / `ctx+0x10` — which, when the object is not inside a `'Q'` motion graph, *are* the pair
block's own `[3]`/`[4]`, seeded by the caller from its playhead offset. Inside a motion graph that
weight is used as an index into a 257-entry table and replaced (§5.8-§5.10). The pair block, the weight
formula and what each of its four flags means is in [timeline.md](format/timeline.md).

**The evaluator.** `FUN_100050a0` is not a tween engine. It releases the previous frame's handle,
publishes `page+8` into `page+4`, runs a **legacy pass that only executes for format level < 4**
(which rebuilds each object's bounding box, centre, anchor flags and motion-graph links in place),
then renumbers the frames, applies two colour-inheritance rules, allocates group records, and moves
kinds 7 / 9 / 0xc / 0xf out of the render list. It computes no fractions and draws nothing.

**The builder.** `FUN_1000fac0` re-walks the same tree, stamps each node's start time into its first word
while accumulating the durations of the ungated ones (`functions/0x1000fac0.c:80`, `:162`-`:165`), per
frame captures the current kind-3 text colours into `doc+0xfdc`/`doc+0xfe0` and `doc+0xed7`, allocates a
0x20a-byte **draw item** for each kind-7 (motion-graph) object, records the frame's kind-9 and kind-0xc
objects, and stamps `doc+0x10 = GetTickCount()/10`.

---

## 2. Frame entry point

**Confirmed.** `FUN_10002ee0(doc, page)` (`functions/0x10002ee0.c:13`-`:33`):

```
if (page == 0) page = *(uint *)(doc + 0x119c);                 // :21-:23
v = FUN_100050a0(doc, page);                                   // :24
FUN_1000fac0(doc);                                             // :25
renderer = *(int *)(doc + 0xc);                                // :26
if (renderer != 0)
    FUN_1000feb0(renderer, (short *)(doc + 0x124),
                           (short *)(renderer + 0xc), 1);      // :29
```

`FUN_1000feb0` computes two aspect ratios from `doc+0x124` (a 4-short rect) against
`renderer+0xc`/`+0x10` and `renderer+0x18`/`+0x14`, takes the smaller when its 4th argument is 1, and
writes it to `renderer+0x20`, `+0x30`, `+0x40` (`functions/0x1000feb0.c:34`-`:90`). **Inferred:** a
uniform fit-scale for the composed frame.

The caller of `FUN_10002ee0` is the `SetTimer` callback, whose containing function Ghidra never
recovered (see [Needs live tracing](#needs-live-tracing) #1).

---

## 3. `FUN_100050a0` — the page evaluator (836 lines)

### 3.1 Prologue

| line(s) | what happens |
|---|---|
| `:55`-`:58` | if `doc+0x1198` is not a live `HANDLE`, return `FUN_10003b30(doc, 0xfff7)` (an error/alloc path). |
| `:59`-`:60` | `FUN_10019330(doc+0x1198)`; `doc+0x1198 = 0` — the previous frame's handle is released. |
| `:61`-`:63` | `if (page == 0) return *(short *)(doc + 0x1ac)`. |
| `:64`-`:66` | `*(int *)(page + 4) = FUN_1000eb20(page)` — and `FUN_1000eb20` simply returns `page+8` (`functions/0x1000eb20.c:21`), so `page+4` and `page+8` name the same frame list. |
| `:65` | `level = *(short *)(doc + 0x16c)` — the format level (`FUN_100044d0` compares the same word with `0x101`). |
| `:67` | **the legacy pass is gated on `level < 4`**; `:68` walks the frames (chain `+4`), `:73`/`:75` walk `frame+0xc` with chain `H+0x14`. |

### 3.2 The legacy pass (`level < 4`, `:68`-`:707`)

Per object it (a) computes a "has a neighbour in the previous/next frame" byte, (b) bails if the
object has no style, then (c) switches on the kind.

```
local_4c = 0;                                       // :74   frame-local bevy counter
uVar10 = FUN_1000ebe0(H) ? 0 : (FUN_1000ec30(H) ? 1 : 0);
*(byte *)(H + 0x24) = uVar10;                        // :77-:89
psVar15 = *(short **)(H + 0x1a);                     // :90   S
if (S == 0) goto caseD_4;                            // :91
switch (H[0x18]) {                                   // :92
```

**Confirmed.** `FUN_1000ebe0` / `FUN_1000ec30` return the object's *previous* / *next* frame partner:
they follow `H+0x10` (the owning frame) and compare `frame+0x18` numbers, requiring exactly ±1
(`functions/0x1000ebe0.c:24`-`:38`, `functions/0x1000ec30.c:24`-`:38`).

| kind | lines | what the pass writes into `S` |
|---|---|---|
| 2 | `:93`-`:243` | seeds a bbox `local_30/local_2e = 0x7fff`, `local_2c/local_2a = -0x7fff` (`:94`-`:98`); loads the width short `psVar15[1]` (bytes 2-3), scales it by `page+0x10` (`:99`-`:110`); then walks every point with `FUN_1000b840`, scaling x by `page+0x10` and y by `page+0x12` with the rounding idiom below and folding each point into the bbox (`:193`-`:217`); then, from `switch (byte(S+0x05))` (`:218`), writes the centre into `S+0x0b`/`S+0x0d`/`S+0x08`/`S+0x0e` (`:219`-`:240`) and **ORs anchor bits into `byte(S+0x04)`** — `0x20` at `:242`, `0x40` at `:248`/`:256`, `0xc0` at `:285`/`:293` — with the write-back at `:297`. |
| 3 | `:235`-`:303`, `:304`-`:550` | the same box/centre maths, then `*(int *)(S + 0x31) = *(int *)(S + 0x29)` (`:306`), point scaling (`:307`-`:347`), and a **recomputation of the frame-mode byte `byte(S+0x0b)`**: it is read with `& 0x68` (`:393`) and ORed with `0x10` (`:396`), `1` (`:427`), `2` (`:435`, `:443`), `7` (`:465`), `6` (`:473`, `:481`), `0x27` (`:489`) or `0x80` (`:492`); `byte(S+0x0a)` gets/clears bit 6 at `:385`/`:388`. |
| 4 | `:244`-`:303` | centre/anchor writes shared with kind 2/3. |
| 6 | `:551`-`:590` | scales the rect shorts at `struct+0x00/0x02/0x04/0x06` by `page+0x10`/`+0x12`. |
| 7 (`'Q'`) | `:593`-`:610` | see §3.4. |
| 9 | `:611`-`:675` | `*(short *)(H+0x21) = *(short *)(prev+8)` and `*(byte *)(H+0x22) = local_4c` (`:415`-`:416` inside case 2's tail region; see §7 for the ambiguity), scales four shorts of `struct` (a rect), then if `struct+8 == 0x1b`: either `struct+4 = 3` and `struct+9 = FUN_1000c440(doc, &DAT_1006011c)`, or copy `struct+0x21` into the first kind-9 object of the frame at `H+0x10` whose style satisfies `0 < byte(S+8) < 3` and set `struct+4 = 0` (`:650`-`:675`). |
| 0xc | `:677`-`:702` | scales every point of `struct` (both coordinates) and falls into `switchD_1000519c_caseD_4` (`:704`). |

**Confirmed, the scale idiom** (used ~12 times, e.g. `:195`-`:213`, `:307`-`:347`, `:552`-`:573`,
`:681`-`:698`):

```
v = coord * *(short *)(page + 0x10 /*x*/ or 0x12 /*y*/);
v = (v + (v >> 0x1f & 0x1fff)) >> 0xd;        // divide by 8192, rounding negatives up
clamp to ±32000
```

so the page scale words are 13-bit fractions with **8192 = 1.0**, and coordinates are clamped to
±32000 in place.

### 3.3 The unconditional tail (`:708`-`:833`)

```
for (frame = page+8; ; frame = frame+4) {                       // :708-:711, :832
    if (frame == 0) {  …colour sweep…; return doc+0x1ac; }      // :710, :792
    *(short *)(frame + 0x18) = n++;                             // :794-:795  frame renumbering
    for (H = frame+0xc list; H; H = H+0x14) {                   // :798-:831
        if (H.kind == 5) { FUN_100101c0(...); H = substituted; }// :802-:804
        switch (H.kind) {
        case 7:   unlink H from its +8/+0c chain;               // :807-:815 (falls through)
        case 9: case 0xc: case 0xf:
            patch (frame+0xc | prev+0x14) = H+0x14;             // :819-:824
            FUN_1000ea60(H, side_list_tail, frame, 1);           // :825
            side_list_tail = H;                                 // :826
            break;
        default: prev = H;                                      // :828-:830
        }
    }
}
```

So **kinds 7, 9, 0xc and 0xf leave the frame's primary list** and are appended to a side list; the
sweep at `:712`-`:715` reads that side list (`frame+0x10`) whenever `frame+0xc` is empty, which
confirms the two-list model. Kind 5 objects are replaced by the object stored in their `H+0x1a`
record (`functions/0x100101c0.c:38`-`:48`).

### 3.4 The colour sweep, run after the last frame (`:711`-`:792`)

```
for each frame, for each object of frame+0xc (or frame+0x10 if empty):
    switch (H[0x18]) {
    case 2:  S = *(H + 0x1a);
             if (S && (S[4] & 0xe0) == 0xe0) *(int *)(S + 0x1e) = *(int *)(S + 0x1a);   // :722-:727
    case 3:  S = *(H + 0x1a);
             if (S && (S[0xb] & 7) == 7)     *(int *)(S + 0x29) = *(int *)(S + 0x25);   // :728-:733
    case 0xe: FUN_1000f260(H, 0xe);                                                      // :734-:735
    }
    if (FUN_1000ebe0(H) == 0 && H+8 != 0)  unlink H;                                    // :737-:741
    if (H+0x26 == 0 && H[0x25] != 0 && H[0x18] != 0) {                                  // :742-:778
        H+0x26 = FUN_10003a00(doc);
        …give the same +0x26 to every later object whose H[0x25] matches, clearing theirs…
        H[0x25] = 0;
    }
return *(short *)(doc + 0x1ac);                                                          // :792
```

**Confirmed.** Both colour rules key on the **style-record header byte** (`S+0x04` for kind 2,
`S+0x0b` for kind 3), *not* on a byte inside the 12-byte colour block, and both mean "colourRef 1 is
unset — duplicate colourRef 0 into it". `FUN_1000f260(H, kind)` is not an action: it resolves the
object behind `H` with `FUN_1000f600(H, 1)`, checks its kind byte, and returns its style pointer —
and here the return value is discarded (`functions/0x1000f260.c:13`-`:23`).

**Confirmed, and this is the important half.** Those flag bytes are *produced* by the legacy pass in
the same function: `byte(S+0x04)` is read `& 0x1f` and written back with `| 0xc0` — bits 5, 6, 7 all
set, i.e. exactly `(& 0xe0) == 0xe0` — at `:285`/`:293`/`:297`; `byte(S+0x0b)` is rebuilt bit by bit
at `:393`-`:492` including `| 7` at `:465` (i.e. `(& 7) == 7`). **The colour-inheritance decision is
made by the evaluator from the object's own anchor/frame geometry, not by the `'X'` record.**

### 3.5 Kind 7 (`'Q'`) — the bevy counter (`:593`-`:610`)

```
H+0x26 = FUN_10003a00(doc);                          // :594-:595   allocate a record
for (o = frame+0xc; o; o = o+0x14)                   // :596
    if (*(byte *)(o + 0x22) == bevy)                 // :597
        *(int *)(o + 0x26) = H+0x26;                 // :598
bevy = bevy + 1;                                     // :601
unlink H from its +8/+0c chain;                      // :602-:609
```

A `'Q'` motion graph allocates one record and donates it to every object of the same frame whose
header byte `H+0x22` equals the frame-local counter `local_4c` (`:74`, `:416`), then unlinks itself —
it is never drawn. The byte `H+0x22` itself is assigned only in the kind-9 case (`:416`), right after
`*(short *)(H+0x21) = *(short *)(prev+8)` (`:415`) where `prev` is the previous frame's kind-9
partner. **Inferred:** `H+0x22` is a motion-graph slot index and `H+0x21` a keyframe-chain id. This record is
also the write side of the draw-time lookup: `FUN_1000e760` matches `H+0x26` against the draw item's
`+0x206` to find the interpolation weights for the object (§5.9).

### 3.6 The frame node, and the routine that puts objects on it

**Corrected 2026-12-15.** An earlier version of this section described `FUN_1000ea60` as a
0x2c-byte "per-frame record" builder and tabulated offsets read off it. It builds nothing:
the routine allocates nothing, and the only 0x2c-byte allocation in the dump is the frame
node itself. What §3.6 was trying to reach is two things, and both are now confirmed.

**Confirmed, the node.** `FUN_1000eba0(doc)` allocates 0x2c bytes and writes one field — a
duration of 100 at `node+0x1c` (`functions/0x1000eba0.c:18`-`:22`). That is the whole of the
initialisation; every other field is stamped later, by the driver that made the node
(`functions/0x10004d50.c:141`-`:161`: its number and its duration) or by the builder
(`functions/0x1000fac0.c:80`, `:83`-`:84`, `:129`-`:137`, `:161`-`:173`: its clock, the two carried
object slots, the gate carry, the prepared byte and the tail link). A node that no `'P'` ever stamped keeps the
100, which is `plan::DEFAULT_HOLD_CS`. The fields the core reads:

| offset | width | holds | written |
|---|---|---|---|
| `+0x00` | int | this node's start on the file's own clock, in centiseconds | `functions/0x1000fac0.c:80` |
| `+0x04` | ptr | next node — `FUN_1000f210` *is* this read (`functions/0x1000f210.c:21`-`:23`) | the chain |
| `+0x08` | ptr | previous node, the link the walk to the tail follows | `functions/0x1000eaf0.c:18`-`:28` |
| `+0x0c` | ptr | head of the **draw list** | `FUN_1000ea60`, below |
| `+0x10` | ptr | head of the **side list** | `FUN_1000ea60`, below |
| `+0x14` | ptr | last node of the run | `functions/0x1000fac0.c:161`, `:173` |
| `+0x15` | byte | "prepared" | `functions/0x1000fac0.c:172` |
| `+0x18` | short | the frame number, 1-based — and 16-bit, so it wraps | `functions/0x100050a0.c:794`-`:795`, `functions/0x10004d50.c:158`-`:160` |
| `+0x1b` | byte | the gate, left by `'D`' codes `0x0f`/`0x10`/`0x11` | `functions/0x10008170.c:244`-`:267` |
| `+0x1c` | short | the duration, default 100 | `functions/0x1000eba0.c:22`, `functions/0x10004d50.c:159` |
| `+0x1e` | ptr | head of the kind-7 draw-item list, chained at `item+0x202` | built `functions/0x1000fac0.c:139`-`:155`, its items' `+0x206` cleared each pass `:85`-`:91` |
| `+0x22` | short | the gate carry | `functions/0x1000fac0.c:164`, `:167` |
| `+0x24`, `+0x28` | ptr | this node's kind-9 object (style byte 8 = `0x0b`) and kind-`0x0c` object, **carried forward** from the previous node when this one has neither | carry in `functions/0x1000fac0.c:83`-`:84`, found `:129`-`:137` |

`crates/evan/src/plan.rs` is the model these became; `docs/format/timeline.md` is the prose.

**Confirmed, the attach routine.** `FUN_1000ea60(obj, anchor, parent, list)` links one object
into one of a node's two lists (`functions/0x1000ea60.c:20`-`:70`):

```
if (obj == 0) return;                                       // :20
if (parent == 0) parent = obj->parent;                       // :21-:23  so it doubles as a move
obj->parent = parent;                                        // :24      obj+0x10
head = (list == 0) ? parent+0xc : parent+0x10;                // :31, :38, :57, :62
if (anchor == 0)   append at the tail, or become the head;    // :25-:52
else if (anchor == -1) insert at the head;                    // :55-:65
else               insert directly after anchor;              // :67-:69
```

Siblings link through `obj+0x14`, the link every walk in the draw path steps on
(`functions/0x100162b0.c:55`-`:114`). `list` is the argument that decides draw list or side
list, so §3.3's moves of kinds 7, 9, `0x0c` and `0x0f` are this routine with `list` non-zero,
and a placeholder changes list by being re-attached under the list its key-frame pair resolved
to (`functions/0x100050a0.c:802`-`:805`).

`doc+0x12a4` is the page duration, written by the loader at `functions/0x10006110.c:748`/`:754`
and copied onto the node at `functions/0x10004d50.c:159`.

### 3.7 What the evaluator does *not* do

**Confirmed, by absence over 836 lines:** it calls no GDI or drawing routine; it computes no blend
fraction; it never touches `doc+0xed7`, `doc+0xfe0` or `doc+0x124`; and the only colours it writes
are the two duplications at `:725` and `:731`.

---

## 4. The style block — write side

**Confirmed.** `FUN_100044d0(doc, H, byte attr, byte *payload /* 11 bytes */)`:

```
if (H == 0) return;                                    // functions/0x100044d0.c:20
kind = *(char *)(H + 0x18);
if (kind == 2)      base = *(int *)(H + 0x1a) + 0x1a;  // :22-:24   S + 0x1a
else if (kind == 3) base = *(int *)(H + 0x1a) + 0x25;  // :25-:30   S + 0x25
else return;                                            // any other kind: the record is dropped
base[0]     = attr;                                     // :31
base[1..10] = payload[0..9];                            // :32-:43
base[11]    = payload[10];                              // :42
if (*(short *)(doc + 0x16c) < 0x101) {                  // :44   level gate
    if (kind == 3) base[11] = 0;                        // :45-:47
    base[7] = base[3];                                  // :48   colourRef1.alpha := colourRef0.alpha
}
if (kind == 2) base[0xf] = 0;                           // :50-:52   S+0x29, the pen colour byte 3
```

Consequences, all **confirmed**:

* `'X'` writes to an existing object, so it carries no coordinates and no point count; it cannot move
  or create geometry, and a keyframe without an `'X'` keeps whatever the style copy brought over
  (`'r'` → `FUN_10003da0` → `FUN_10003df0`, which copies only `S+0x02`…`S+0x05`, the 16-byte region
  `S+0x1a`…`S+0x29`, and each point's flag byte — see
  [records-objects.md](records-objects.md)).
* At level < 0x101 the second colour's alpha is *forced* equal to the first's and kind 3's byte 11 is
  zeroed: a level-gated format fix-up, not a rendering choice.
* `base[0xf]` (= `S+0x29` for kind 2) is zeroed for kind 2 only, which is why the pen colour dword read
  at draw time normally has a zero top byte.

---

## 5. The draw path

### 5.1 `FUN_1000fac0` — the builder (179 lines)

**Confirmed** (`functions/0x1000fac0.c`). At entry: `doc+0x158 = 0`, `doc+0x1328 = 0`,
`*(int *)(doc+0xed7) = 0`, `doc+0xfe0 = 0` (`:39`-`:43`). The walk is
`doc+8` (chain `+0`) → item `+8` (chain `+4`) → `frame+0xc` (chain `H+0x14`)
(`:40`, `:73`, `:79`, `:94`-`:95`, `:175`).

Per frame:

1. Every existing draw item gets its `+0x206` flag cleared (`:85`-`:91`).
2. If this page is the **current** page (`param_1[3]`, i.e. `doc+0xc`) and `doc+0xed7 == 0`, it scans
   the frame for the first **kind 3 object whose style has `byte(S+0xb) & 0x80`** and then copies
   `doc+0xed7 = *(int *)(S+0x51)`, `doc+0xfdc = *(int *)(S+0x2d)` (colourRef 2),
   `doc+0xfe0 = *(int *)(S+0x25)` (colourRef 0), `doc+0xfe4 = byte(S+0xa)`,
   `doc+0xfe5 = *(int *)(S+0xc)`, `doc+0xfe9 = *(short *)(S+0x10)` (`:92`-`:111`).
   **Confirmed:** this is where the kind-3 colour references leave the object and become document-wide
   state — the "current text colour" pair.
3. Kind `0xe` objects: resolve their style and clear `*(int *)(S + 0x46)` (`:112`-`:115`).
4. Over the **side list** `frame+0x10` (`:119`): kind 5 is substituted via `FUN_100101c0` (`:122`-`:124`);
   kind `0xc` is recorded as the frame's kind-0xc object (`frame+0x28`, `:129`-`:131`); kind 9 whose
   style byte 8 is `0x0b` is recorded as the frame's kind-9 object (`frame+0x24`, `:134`-`:137`);
   and each **kind 7** object gets a 0x20a-byte draw item from `FUN_10003bc0(doc, 0x20a)`, chained at
   `item+0x202` with head `frame+0x1e`, and is folded into it by `FUN_1000d130` (`:139`-`:155`).
   `FUN_1000d130` emits the object's polyline into the renderer's point array, stores the item at
   `state+0x15c` and links `item+0x206 = *(H+0x26)`
   (`functions/0x1000d130.c:28`-`:51`; see §5.9 for why that field is the interesting one).
5. The clock: `local_38` is stamped into `frame+0x00` at the head of each node's iteration (`:80`) and
   advanced here — `local_38 += *(short *)(frame+0x1c)` only when `byte(frame+0x1b)` is 0, with
   `*(short *)(frame+0x22) = carry` (`:162`-`:169`). So one pass over the tree turns the durations into
   the per-node start times the weight formula is computed from (§5.9), and a gated frame shares the
   clock with the frame after it.
6. `frame+0x15 = 1` and `frame+0x14 = last item` (`:172`-`:173`).

When the page list runs out: `*(uint *)(doc + 0x10) = thunk_FUN_100198f0()` where
`FUN_100198f0 = GetTickCount() / 10` (`:61`-`:62`, `functions/0x100198f0.c:13`-`:19`) — a **10 ms tick
stamp for the frame** — plus `doc+0x96 = 0`, `doc+0x164 = 0`, `doc+0x168 = 0`,
`*(short *)(doc+0x12b2) = -1` (`:63`-`:69`).

**Confirmed, related accessors.** `FUN_1000d300(out_rect, a, b, index, flag)` computes a frame's
bounding rectangle: it copies `a+0xc`/`a+0x10` into the out rect, or takes `b+0x22`/`b+0x24`, and — if
`*(int *)(b + 0x3a + 4*index)` resolves to a kind-9 object whose style byte 8 is `0x21` — expands the
rect through `FUN_1000c4a0` with that style's first four shorts
(`functions/0x1000d300.c:23`-`:65`).

### 5.2 The dispatch chain, as recovered

```
FUN_1000e760  fills the draw context: ctx+0x0c = w, ctx+0x10 = 0x100 - w    functions/0x1000e760.c:91-:92
FUN_10015e10  per-object kind dispatcher (switch on H+0x18)                 functions/0x10015e10.c:103
   ├─ kind 2   ─► FUN_10017040  filled shapes                               functions/0x10015e10.c:105
   ├─ kind 3   ─► FUN_10016960  text / frames / boxes                       functions/0x10015e10.c:108
   ├─ kind 6   ─► FUN_10016d80                                              functions/0x10015e10.c:111
   ├─ kind 9   ─► gate on (mode & 0xff) == 6 and style byte 8 = 0x14 / 0x1f functions/0x10015e10.c:114-:146
   └─ kind 0xe ─► FUN_10011cd0                                              functions/0x10015e10.c:149
FUN_100162b0  the same switch for the other surface (same four kinds)       functions/0x100162b0.c:79-:95
FUN_10011cd0  kind 0xe: the image/sprite arm
   ├─ keeps a per-object style cache at obj+0x56, invalidated when          functions/0x10011cd0.c:113-:117
   │  cache+0x66 != obj+0x2a (also cleared at :132)
   ├─ frame rectangle via FUN_1000d300                                     functions/0x10011cd0.c:187
   ├─ the surface slot word at state+0x11e: read 1, written 2               functions/0x10011cd0.c:107, :110
   └─ and finally calls the dispatcher again                                functions/0x10011cd0.c:329

FUN_10017040 (kind 2)
   ├─ refuses to draw unless both objects carry a style                     functions/0x10017040.c:31-:35
   ├─ seeds bounds with 0x7fff/0x7fff/0x8001/0x8001                        functions/0x10017040.c:36-:39
   ├─ FUN_100132e0 — copies both style records (46 bytes) into the draw     functions/0x100132e0.c:42-:53
   │   struct and collects the point runs
   └─ FUN_100137d0 (filled shapes) / FUN_10013dc0 (outlined shapes)         functions/0x10017040.c:41-:43
         ├─ FUN_1000b300  per-point interpolation                           functions/0x100137d0.c:76
         ├─ FUN_1000afb0  per-point emit into renderer+0x1e4              functions/0x100137d0.c:81
         ├─ FUN_1000ca70  edge/visibility flags from the point run          functions/0x100137d0.c:143
         ├─ FUN_100098e0 / FUN_10009b50  render-mode colour rewrite         functions/0x100137d0.c:170, :231
         ├─ FUN_1001ea80  two-colour + pen (alpha path)                     functions/0x100137d0.c:184
         ├─ FUN_1001e170  quad/vertex path                                  functions/0x100137d0.c:222
         └─ FUN_10019f00  two-colour polygon fill (opaque path)             functions/0x100137d0.c:227

FUN_10016960 (kind 3)
   ├─ skips the object when byte(S+0x0b) & 0x80                             functions/0x10016960.c:66
   ├─ FUN_100124e0 merges the two keyframes' style records into one         functions/0x10016960.c:67
   │  0x55-byte frame-local style (same offsets)                            functions/0x100124e0.c:46-:51
   ├─ FUN_10012cc0 draws with that merged style                             functions/0x10016960.c:118
   └─ text colour from colourRef 2 (`S+0x2d`) of *both* keyframes,          functions/0x10016960.c:123-:129
      lerped by FUN_1000afe0, mode-rewritten, then FUN_10014f20
GDI leaf setters: FUN_1001a340, FUN_1001a3d0, FUN_1001e700    functions/0x1001a340.c, …
```

**Confirmed, `FUN_10017040`'s gate:** it reads `iVar1 = *(int *)(objB+0x1a)` only if `objB` is kind 2,
and calls the interpolator only when *both* objects have a style
(`functions/0x10017040.c:31`-`:35`). So an object that lost its `'X'` between keyframes is not drawn as
an interpolation of nothing.

**Confirmed, the kind-9 arm** (`functions/0x10015e10.c:114`-`:146`) is the only one that changes the
surface slot: it needs `(mode & 0xff) == 6`, resolves the object's style with
`FUN_1000f260(obj, 9)`, and for style byte 8 = `0x14` ends in `FUN_10010450(param_2, style+9, param_3)`
writing `param_8+0x38`, for style byte 8 = `0x1f` in `FUN_1000f210(param_2, param_3)` (the next-node read
of §3.6) with `-1` when nothing is found (`functions/0x10015e10.c:139`-`:143`). Both branches first call
`FUN_100167e0` and then set `state+0x11e = 2` and `FUN_10022430(state, 1)` (`functions/0x10015e10.c:115`-`:124`).

**Not recovered:** the function that walks the page/frame list and calls `FUN_1000e760` + the
dispatcher for each object, and the final pixel blit. See [Needs live
tracing](#needs-live-tracing) #2.

### 5.3 Read side, kind 2 (`FUN_100137d0`)

**Confirmed.** Objects come in a pair (`param_4+4` = A, `param_4+8` = B) and their styles are read at
`+0x1a` (`functions/0x100137d0.c:47`-`:50`). The point loop walks both objects in lockstep through
`FUN_1000b840`, interpolates each point with `FUN_1000b300`, emits it with `FUN_1000afb0` into the
renderer's point array at `renderer+0x1e4` (Ghidra `param_1[0x79]`; 5 bytes per point, the flag byte
written by `FUN_1000afb0` at record `+4`, `functions/0x1000afb0.c:17`), and copies the first four points
into `param_8` as the control/bounds set (`:55`-`:113`). Four control-point indices are redirected out
of the point stream into `param_7` when the second colour is unset —
`if ((byte(S_B+4) & 0xe0) == 0 || == 0xe0)` (`:61`-`:75`) — i.e. **the same "colour 1 is unset" flag
changes which points are treated as control points** (`iVar15 = *psVar6` = A's `struct+0`).
`FUN_1000b840` is what makes those extra indices resolvable: for kind 2, once `i` reaches the point
count it returns four extra records at bytes `S+6`, `S+0xb`, `S+0x10`, `S+0x15` — but only when
`byte(S+4) & 0xec` is a nonzero multiple of 0x20 (`functions/0x1000b840.c:24`-`:46`), i.e. the same
anchor-flag byte the evaluator writes in §3.2 and the colour rule reads in §3.4.

| read | line | use |
|---|---|---|
| `*(ushort *)(S+0x02)` | `:126` | the pen width, unless the timed mode applies |
| `(param_5 & 0x8200) == 0x200` | `:115`-`:123` | timed width: `FUN_1000ad20()`, clamped to 32000 above `0x7d01` |
| `max(width, *param_10) * 5`, capped by `FUN_1000ad20()` | `:130`-`:142` | the second width (`*param_12`) |
| `byte(S+0x02) & 0xe` | `:154`-`:160` | a shape flag passed to `FUN_10001c30` as "closed" |
| `byte(S+0x1e) >> 5`, with `7 → 0` | `:164`-`:167` | the **hatch / two-colour style index** of colourRef 1 |
| `FUN_100098e0(S+0x1a, S+0x1e, mode)` | `:168`-`:171` | render-mode rewrite of the two fill colours **in the style record** |
| `(byte(S+0x29) << 24) \| dword(S+0x22)`, then `FUN_10009b50` on it | `:172`-`:178` | the **pen colour**, mode-rewritten, written back byte by byte to `S+0x22`…`S+0x24` and `S+0x29` |
| `byte(S+0x1d) != -1 \|\| byte(S+0x21) != -1` | `:183` | the alpha guard (see below) |
| `FUN_1001ea80(renderer, count, [S+0x1a], [S+0x1e], hatch, points, pen, byte(S+0x25), width, …)` | `:184`-`:186` | the **alpha / hatched** path; `byte(S+0x25)` is colourRef 2's byte 3 and is used as the pen *style bucket* |
| `local_1c = flags & 3` + a 28-byte vertex array → `FUN_1001e170` | `:191`-`:223` | the quad path when `flags & 3 != 0` |
| `FUN_10019f00(renderer, count, [S+0x1a], [S+0x1e], hatch, …)` | `:227`-`:228` | the **opaque** two-colour fill, taken when `FUN_100098e0` returned 1 (blended) |
| `FUN_10009b50(S+0x22, S+0x22, mode)` | `:231` | the pen block is mode-rewritten once more on the way out |

`mode` is `param_5`, the render mode threaded down the chain; it is also tested at `:115`
(`& 0x8200 == 0x200`) and at `:162`-`:163` (`param_5 > -1 && (param_5 & 0x9000) != 0x1000 &&
(S+0x1e byte & 0xe0) != 0`) — i.e. the whole colour block is skipped in the white-out mode and when
colourRef 1 has no high bits at all.

### 5.4 Read side, kind 3 (`FUN_10012cc0`)

**Confirmed.** `param_3` is the style record — but not the object's own: `FUN_10016960` first merges
the two keyframes' records into a frame-local 0x55-byte style block (`functions/0x10016960.c:67`).
That merge takes object A's record wholesale — 21 dwords plus one byte, `functions/0x100124e0.c:46`-`:51`
— then overwrites individual fields from B's record (`functions/0x100124e0.c:52`-`:60`) and writes one
interpolated short at `+0x17` using the same `/256` weight pair, capped at 4000
(`functions/0x100124e0.c:267`-`:280`). So **every offset below means the same byte in the record and in
this copy** (all the colour offsets here are < 0x55). The outer switch is on the frame-mode byte:

```
switch (*(byte *)(S + 0xb) & 0xa7) {            // functions/0x10012cc0.c:40
case 1…7:                                        // :41-:47   outline/frame styles
case 0x21…0x27:                                  // :101-:107 shadow/box variants
}
```

| read | line | use |
|---|---|---|
| `(mode & 0x9000) == 0x1000` | `:49`, `:108`, `:155` | white-out → skip the whole element |
| `FUN_1001a3d0(renderer, *(uint *)(S+0x25))` | `:52` | the brush/pen come from **colourRef 0 at `S+0x25`** |
| `FUN_10019ed0(renderer, 0..3, …)` | `:53`-`:56`, `:90`-`:94`, `:142`-`:146` | draw the four frame edges |
| `param_1 = byte(S+0xb) & 7; if (7) 0` | `:57`-`:59` | the **hatch index lives in the same byte** as the frame style (low 3 bits), with `7` meaning solid — the same value the evaluator's `(& 7) == 7` rule uses to mean "inherit" |
| `FUN_100098e0(S+0x25, S+0x29, mode)` | `:61` | render-mode rewrite of colourRef 0 / colourRef 1 |
| `FUN_10019f00(renderer, 4, [S+0x25], [S+0x29], hatch, …)` | `:63`-`:64` | the blended (2-colour) fill; returns 1 from `FUN_100098e0` |
| `(byte(S+0xb) & 0x88) != 8` → `FUN_1001e7d0(…, [S+0x25], [S+0x29], hatch, …)` | `:70`-`:72` | the plain two-colour frame path |
| `(mode & 0x8200) == 0x200` | `:75`-`:83`, `:127`-`:139` | timed pen width via `FUN_1000ad20()`, clamped at `0x7d01`/32000 |
| `puVar1 = S+0x35; FUN_10009b50(puVar1, puVar1, mode)` | `:95`-`:96`, `:147`-`:148` | **the pen colour for kind 3 is at `S+0x35`**, not in colourRef 2 |
| `FUN_1001ea80(renderer, …, [S+0x25], [S+0x29], hatch, …, [S+0x35], 0 /*style bucket*/, width, 1, …)` | `:97`-`:99` | text/box outlines are **always solid** (bucket literal `0`) |
| `puVar2 = S+0x31; FUN_100098e0(puVar2, puVar2, mode)` then `FUN_100148e0`/`FUN_100147b0` | `:111`-`:120`, `:157`-`:161` | the **box / shadow colour at `S+0x31`** |
| `sVar9 = short at byte 0x34; byte 0x34 = (byte 0x28 + byte 0x2c) / 2; … ; byte 0x34 = sVar9` | `:110`-`:122` | the box colour's **alpha byte is temporarily replaced by the average of the two fill alphas** (`S+0x28`, `S+0x2c` = colourRef 0/1 byte 3) and restored afterwards |
| `(mode & 0xff) == 6 \|\| 7` → colour index `-(uint)byte(S+9)`, else `*(uint *)(S+8)` | `:166`-`:170` | the text colour index, then `FUN_10014f20(renderer, rect, index, S, …, dword(S+0xc), short(S+0x10), …)` draws the string (`:172`-`:173`) |
| `(byte(S+0xb) & 0x90) == 0x10` | `:155` | "draw the box" |

So kind 3's colourRef 2 (`S+0x2d`) is *not* the pen. It has two jobs: the builder copies it to
`doc+0xfdc` as a document-level colour (`functions/0x1000fac0.c:100`), and `FUN_10016960` uses it as
the **text colour**, lerping `A.(S+0x2d)` toward `B.(S+0x2d)` with the frame's weight pair through
`FUN_1000afe0` before passing it to `FUN_1001a3d0`/`FUN_10014f20`
(`functions/0x10016960.c:123`-`:129`, and a second, conditional text pass at `:131`-`:136` gated by
`byte+1 & 0x80 == 0` and `byte+2 & 0x40 != 0`). The *pen* colour for kind 3 lives at `S+0x35`.

**Confirmed, the guard on both kind-3 entries.** `FUN_10012cc0` starts with
`FUN_10012ca0(state, style)` and returns when it is false (`functions/0x10012cc0.c:36`-`:38`,
`functions/0x10016960.c:121`); that helper is one line —
`*(char *)(style + 0x16) == *(char *)(state + 0x1328)` (`functions/0x10012ca0.c:16`) — and
`state+0x1328` is the byte the builder resets to 0 at the top of every frame
(`functions/0x1000fac0.c:41`). **Inferred:** `S+0x16` is a "page/layer tag" and only objects matching the
page being drawn are rendered.

### 5.5 Render-mode colour rewrites

**Confirmed.** Both helpers mutate the two 4-byte colour references **in place** and are driven by the
same mask set. `FUN_100098e0(byte *ref0, byte *ref1, uint mode)` is used by both kind paths;
`FUN_10009b50` is the pen/text variant and returns nothing.

| test | effect | `FUN_100098e0` | `FUN_10009b50` |
|---|---|---|---|
| `(mode & 0x9000) == 0x1000` | both refs → white (0xff,0xff,0xff) with alpha 0 — the **white-out** mode | `functions/0x100098e0.c:22`-`:31` | `functions/0x10009b50.c:30`-`:44` |
| `(mode & 0xe000) == 0x2000` | **blend**: both refs get the channel average; `ref0.alpha = max(0x80, (a0+a1)/2)`; the only mode that makes `FUN_100098e0` return 1 | `functions/0x100098e0.c:32`-`:50` | `functions/0x10009b50.c:19`-`:29` (`ref0.alpha = 0x80`; if `(char)mode == 0x0a`, both refs → mid grey 0x80) |
| `(char)mode == 0x0e \|\| (mode & 0x6000) == 0x4000` | **grey-out**: `gray = ((B0 + 2·(G0+G1) + B1)·3 + R0 + R1) / 20` written to all channels of both refs | `functions/0x100098e0.c:51`-`:60` | `functions/0x10009b50.c:45`-`:54` |
| `(mode & 0x6000) == 0x6000` | **black or hidden**: each ref becomes `0xff000000` (opaque black) if its alpha is already `0xff`, else `0` (fully transparent) — then returns | `functions/0x100098e0.c:61`-`:73` | `functions/0x10009b50.c:55`-`:67` |

**Confirmed, and worth stating:** with the two refs equal (which the blend step guarantees) the grey
formula reduces to `0.3·B + 0.6·G + 0.1·R` — the Rec.601-style luminance weights, applied to the summed
pair and divided by 20. The `0xe`/`0x0a` byte values are single modes, the masks are separate bit
fields; both are checked, in the order above.

### 5.6 Alpha, and why nothing in this path is translucent

**Confirmed.** `FUN_1001ea80(renderer, int *count, uint fill, uint second, int hatch, short *points,
uint pen, byte style_bucket, int width, char, char)`
(`functions/0x1001ea80.c:13`-`:15`) starts with:

```
if (fill_alpha == -1 && second_alpha == -1 && pen_alpha == -1) return;   // :64-:66
```

i.e. when all three alpha bytes are `0xff` this alpha-aware routine draws nothing at all — the
opaque case is handled elsewhere. It then takes the currently selected brush with
`GetCurrentObject(renderer + 0x18200, 7)` and looks it up through `FUN_10020530`, returning if that
fails (`:67`-`:71`), so this path is keyed on the *surface's* brush, not on a freshly created GDI
object.

The caller mirrors the condition from the other side: the alpha path is only entered when at least one
of `byte(S+0x1d)`/`byte(S+0x21)` is not `-1` (`functions/0x100137d0.c:183`), and `FUN_100098e0`
normalises alphas to `0x80`..`0xff` in the blend mode (`functions/0x100098e0.c:33`-`:37`).
**Inferred:** translucency therefore appears only for objects whose `'X'` carries an alpha byte other
than 255 *and* a mode word with bits 13-15 = `0x2000`; ordinary shapes are drawn opaque.

### 5.7 The GDI setters and the pen cache

**Confirmed.**

* `FUN_1001a340(renderer, uint colour)` (`functions/0x1001a340.c:13`-`:35`): rebuilds `color` from the
  **low three bytes only** (`:20` — the byte shuffle that drops `param_2 >> 0x18`), `DeleteObject`s the
  previous brush/pen at `renderer+0x181c8`/`+0x181cc`, then
  `CreateSolidBrush(color)` + `CreatePen(0, 1, color)` and stores brush `+0x181c8`, pen `+0x181cc`,
  colour `+0x1823c`/`+0x18240`, and copies at `+0x181f8`/`+0x181fc`.
* `FUN_1001a3d0` (`functions/0x1001a3d0.c:13`-`:36`) is identical **except** that its byte shuffle
  (`:20`-`:21`) keeps all four bytes — so the alpha byte survives into the `COLORREF` here.
* `FUN_1001e700(renderer, style, width, COLORREF)` (`functions/0x1001e700.c:13`-`:30`) is the pen
  cache: it reuses `renderer+0x181d0` while `+0x1834f` (width), `+0x18353` (style) and `+0x18238`
  (colour) all match, otherwise `FUN_1002a800` + `CreatePen(style, width, colour)`.
* Pen style buckets, `FUN_1001ea80.c:72`-`:95` and identically `FUN_1001e170.c:65`-`:80`:

  ```
  switch ((style_bucket * -5 + 0x57b) / 0xff) {
      case 0: → 5    case 1: → 2    case 2: → 3    case 3: → 4    case 4: → 1
      default: → 0   (and width = param_9 only in this branch, :90)
  }
  ```

  with `CreatePen`'s colour rebuilt as `(bucket<<24)|(bucket<<16)|(b1<<8)|b0`
  (`:92`-`:95`), i.e. **the bucket byte overwrites colour bytes 2 and 3**.
  The bucket is `floor((1403 - 5·b)/255)`; the ranges below are **my arithmetic** on that division, and
  the returned integers against GDI's `PS_SOLID=0, PS_DASH=1, PS_DOT=2, PS_DASHDOT=3,
  PS_DASHDOTDOT=4, PS_NULL=5`:

  | style byte `b` | bucket | GDI style |
  |---|---|---|
  | 0 … 25 | ≥5 (default) | `PS_SOLID` |
  | 26 … 76 | 4 | `PS_DASH` |
  | 77 … 127 | 3 | `PS_DASHDOTDOT` |
  | 128 … 178 | 2 | `PS_DASHDOT` |
  | 179 … 229 | 1 | `PS_DOT` |
  | 230 … 255 | 0 | `PS_NULL` |

  `b = 0` (what `'X'` leaves in a plain solid pen) is solid, and the maximum byte erases the pen
  entirely; kind 3 always passes bucket `0` (`functions/0x10012cc0.c:98`, `:149`), so text and box
  outlines can never be dashed.

### 5.8 The interpolation base

**Confirmed.** `FUN_1000b300(out, ctx, pointA, pointB)`:

```
if (B == 0) copy A;      if (A == 0) copy B;                      // functions/0x1000b300.c:23-:32
if (a == b) r = a;
else        r = *(int *)(ctx + 0x10) * a + *(int *)(ctx + 0xc) * b;
            r = (r + (r >> 0x1f & 0xff)) >> 8;                     // :40-:42, :51-:53   weights /256
clamp: r < -31999 → -32000 ; r > 31999 → 32000                     // :43-:45, :54-:56
```

so the blend fraction is carried as a **pair of byte-scaled weights** at `ctx+0x0c` / `ctx+0x10`, and
the `out` record is `{x, y, flag}` with the flag copied from the source point when only one side
exists (`:24`-`:25`). Note what `ctx` is: the callers pass a scratch array *and* the pair block, and
`FUN_1000e760` returns whichever of the two it ends up using (§5.9), so on the common path `ctx+0x0c`
and `ctx+0x10` **are the pair block's own `[3]` and `[4]`** — one structure, read by both.

### 5.9 Where the weight pair comes from — the pair block, the `'Q'` table, and the caller's offset

**Confirmed.** `FUN_1000e760(state, ctx, pair, flag)` is the only writer of `ctx+0x0c`/`ctx+0x10`
(`functions/0x1000e760.c:91`-`:92`):

```
obj   = *(pair + 4)                       object A of the pair                     // :23
rec   = *(int *)(obj + 0x26)              the motion-graph record, §3.4/§3.5       // :27
frame = *(int *)(obj + 0x10)              owning frame                             // :31
if (rec == 0 || frame == 0)  return pair                       // weights untouched  // :24-:34
if (flag == 0):                                                                       // :35
    walk frame+0x10 (chain +0x14) for a kind-7 object with o+0x26 == rec               // :36-:43
    FUN_1000d130(state, scratch_524B, thatObject)                                      // :45
    idx = ctx[3];  idx < 1 → 0 ; idx > 0xff → 0x100                                    // :52-:58
    w   = *(short *)(scratch + 2*idx)                                                  // :59
else:
    walk frame+0x1e — the draw-item list of §5.1, chain item+0x202 —
    for an item whose item+0x206 == rec                                                // :65-:70
    idx = ctx[3];  idx < 1 → w = *(short *)item                                        // :82
           else    → w = *(short *)(item + 2*min(idx,0x100))                            // :85-:88
ctx[3] = w ;  ctx[4] = 0x100 - w                         →  ctx+0x0c, ctx+0x10         // :91-:92
```

So the interpolation fraction is a **table lookup for objects inside a motion graph, and the caller's
own number for everything else** — and which of the two it is is decided by whether the walk above the
snippet found an item, not by a mode bit. The mechanism, now that both call sites are read together:

* `FUN_1000e760` returns `param_3`, the **pair block itself**, whenever it finds no record, no owning
  frame or no matching item (`functions/0x1000e760.c:25`, `:29`, `:33`, `:72`, `:96`); only when it does
  find one does it copy the block into the scratch array (`:47`-`:51`, `:74`-`:79`), overwrite
  `scratch[3]`/`scratch[4]` with the table's value (`:91`-`:92`) and return the scratch. Since the blend
  reads `ctx+0x0c`/`ctx+0x10` (§5.8), on the no-table path it is reading `block[3]`/`block[4]`, which is
  what the draw walker seeded. **The open question this section used to carry — which caller argument
  lands on `+0x0c` — is answered: the pair block's third word, seeded by the draw walker.**
* `FUN_100162b0` seeds `block[3] = param_5`, `block[4] = 256 - param_5`, straight from its own argument
  (`functions/0x100162b0.c:50`-`:51`) — and hands the same `param_5` to `FUN_100101c0` as the addend of
  the weight formula (`:60`), so one integer plays both roles there.
* `FUN_10015e10` normalises first: `block[3] = (param_6 << 8) / max((short)(node+0x1c), 1)`
  (`functions/0x10015e10.c:79`-`:84`), the playhead offset over the node's own duration, and passes the
  raw `param_6` to `FUN_100101c0` (`:98`). So the two walkers disagree about the *unit* of the number
  they are handed — one takes a 0..256 weight, the other a centisecond offset — and the dump has one
  caller of either, `FUN_1000e5e0.c:17`, which passes 0. Settling which unit the real host passes needs
  the live trace (#2), and `plan::plan_with` takes the offset as an argument for exactly that reason.
* Either way the seed only *matters* where nothing overwrote it: every flag but 0 rewrites `block[3]`
  inside the pair walk (`functions/0x100101c0.c:90`, `:108`, `:135`, `:150`), and flag 0 needs an
  object with an empty `+0x1a` and no chain, which in practice means a placeholder whose pair ran out.

The two seedings agree numerically whenever the pair is exactly one frame apart and the node's duration
is 256 units, because then `FUN_100101c0`'s own formula reduces to `offset * 256 / duration`
(`functions/0x100101c0.c:100`-`:108`) — which is why the divergence has never been noticed.

`flag` at the kind-2/kind-3 call site of `FUN_10015e10` is `(param_4 & 0xff) == 6`, i.e. the text render
mode (`functions/0x10015e10.c:102`); `FUN_100162b0` passes 1 unconditionally (`functions/0x100162b0.c:65`),
so the surface that reaches a device always takes the draw-item arm of the lookup.

**Confirmed, the same table is used for the merged style.** The kind-3 merge interpolates one short at
style `+0x17` with the *same* truncating idiom — `(r + (r >> 0x1f & 0xff)) >> 8`, no `+128` rounding term
anywhere — and caps the result at 4000 (`functions/0x100124e0.c:267`-`:280`).

**Confirmed, the item is the table.** `FUN_1000d130(state, item, kind7obj)` is the only writer of the
0x20a-byte item: it requires kind 7 with a non-zero `H+0x1a` (`functions/0x1000d130.c:26`), copies the
object's point list into the renderer's point array with flag byte 4 on the first and last point
(`:28`-`:46`), builds the edge flags with `FUN_10001c30` (`:50`), stores the item at `state+0x15c`
(`:48`), installs `state+0x16f = &LAB_100145c0` (`:49`) and links
`item+0x206 = *(int *)(H + 0x26)` (`:51`) — the field the builder clears every frame
(`functions/0x1000fac0.c:85`-`:91`) and the field `FUN_1000e760` matches on. `FUN_1000e420` frees the
same items (`FUN_10003a80(state, item, 0x20a)`) together with the 0x2c frame node of §3.6
(`functions/0x1000e420.c:34`-`:40`, `:54`), which confirms both sizes and the `+0x202` chain. Nobody in
the corpus writes `item[1]…item[0x100]`, so the table's producer is still open — #3.

### 5.10 Colours interpolate with the same weights — in two byte lanes

**Confirmed.** `FUN_1000afe0(ctx, colourRefA, colourRefB)` (`functions/0x1000afe0.c:15`) blends bytes of
the two keyframes' colour references with the *same* weight pair the geometry uses — `w` from `ctx+0x10`,
`256−w` from `ctx+0x0c` — and with the *same* truncating division, `(r + (r >> 0x1f & 0xff)) >> 8`, not a
round-to-nearest (`:29`-`:31`). What it does not do is lerp a whole colourRef: the function has exactly
two byte lanes, byte 0 of each argument (`:25`, `:39`, `:48`) and byte 3 (`:60`, `:72`, `:79`), and bytes
1 and 2 are never read. The clamps are byte clamps, not the ±32000 of §5.8: a result below 1 becomes 0
and one at or above `0xff` becomes 255 (`:34`-`:36`, `:46`-`:57`), and equal bytes skip the arithmetic
(`:25`-`:27`, `:39`-`:41`).

Two consumers, both kind 3: the text pass, which calls it on `A.(S+0x2d)` and `B.(S+0x2d)` — colourRef 2
of each keyframe — and puts the returned `char` straight into the colour handed to the render-mode
rewrite and the brush (`functions/0x10016960.c:123`-`:129`, again at `:131`-`:134`); and the style merge,
which calls it four times, once per colourRef at `S+0x1a`, `+0x1e`, `+0x22`, `+0x26`
(`functions/0x100132e0.c:92`, `:97`, `:100`, `:103`), storing `CONCAT31(extraout_var, result)` each time —
the blended byte in position 0, the upper three left as Ghidra's unmapped `extraout_var`.

**Ambiguous, flagged not resolved:** Ghidra could not map the output variable of `FUN_1000afe0` — the
file carries `/* WARNING: Variable defined which should be unmapped: param_1 */` at
`functions/0x1000afe0.c:13` and the writes appear as `param_1._0_1_ = …`. It returns one `char`, so what
the byte-3 lane's value is *used for* has to be settled by a trace (#4); that the *same* two weight slots
drive colour as drive geometry, and that no byte at all between the two lanes is interpolated, are both
certain. `plan::Weights::blend_colour` therefore blends byte 0 and byte 3 and copies bytes 1 and 2 from
the drawn colour — the reading the pseudocode supports — while the alpha claim stays **inferred**, not
confirmed.

---

## 6. Where the `'A'` angles go

**Confirmed.** `FUN_10010990` is the three-angle consumer. It writes a 0x22-byte block: two shorts
from `param_4+0x6c`/`+0x6e` (`functions/0x10010990.c:33`-`:35`), then a **double angle** at `+6` from
`fpatan` — or the caller's own double when a computed short is `< 0x10` (`:36`-`:47`) — then
`+14`/`+16` and `+24`/`+26`: two further angles, each expressed *relative to the first* and each
wrapped into ±π by ±2π loops of up to 255 iterations, with the wrap direction chosen from the sign of
`param_5` (`:48`-`:116`). So the three angles are never used as absolute orientations: the second and
third are normalised against the first, and the sign of `param_5` picks the rotation sense.

**Confirmed, corpus-wide.** The literal `0x2710` (4000) appears in **no** decompiled function. The
literal `4000` appears seven times and **only ever as a bound, never as a multiplier**: as a clamp in
the record loader (`functions/0x10006110.c:432`, `:436`) and in the kind-3 style merge
(`functions/0x100124e0.c:270`, `:277`), and as a 2…4000 count limit in the four curve-segment helpers
(`functions/0x10020e40.c:51`, `functions/0x10020f90.c:62`, `functions/0x100211e0.c:161`,
`functions/0x100214f0.c:98`, `functions/0x100216a0.c:166`). Nothing in the draw path divides or
multiplies by 4000, so the angle units cannot be recovered downstream — they are fixed at decode time.
The degree→radian conversion happens once, at decode time, in the `'A'` builder, whose level-dependent
unit constants are `4.363323129861111e-06` (= π/180/4000) and `2.1305288720024957e-06`
(= π/180/8192); see
[records-objects.md](records-objects.md#record-a-0x41--three-angle-animation-object). What the draw path
sees are already-transformed control points plus these normalised angles.

---

## 7. Open ambiguities in the offset model

Two families are genuinely ambiguous in the pseudocode; they are flagged rather than resolved.

1. **`H+0x21` / `S+0x21`.** `functions/0x100050a0.c:415` and `:667` treat a *short* at this offset on
   an object header and on a style record respectively; the width field in `FUN_100137d0.c:126` is a
   `ushort` at style-record `+0x02`, and `functions/0x1000ea60.c:52` copies `H+0x21` into record `+0x12`.
   Consistent with a two-word field (chain id + keyframe id), not proven.
2. **`psVar15 + N` vs `*(T *)((int)psVar15 + N)`.** Ghidra prints both forms in the same function;
   the first is scaled by `sizeof(short)`, the second is a byte offset. `functions/0x100050a0.c:96`
   (`*(byte *)(psVar15 + 2) & 0x1f`) therefore means byte **4**, and `functions/0x100050a0.c:393`
   (`*(byte *)((int)psVar15 + 0xb) & 0x68`) means byte **0xb** — which is exactly the split between the
   kind-2 and kind-3 flag bytes used elsewhere in this document. Every byte offset quoted here was
   re-derived from the printed type.

---

## 8. Corpus snapshot

The corpus was **regenerated while this analysis was in progress**: every file under
`research/ghidra/decompiled/functions/` carries a modification time between 17:19:24 and 17:19:47 on
2026-12-14, and the new `decompile-index.json` records 1135 selected functions with 942 `written`, 191
`external`, 2 `failed`. The regenerated output is not textually identical to what was analysed earlier
in the session, and the following earlier findings were **withdrawn** because they cannot be
re-produced in the current text:

* `0x100114d0`, `0x100265d0`, `0x100269d0`, `0x10027190`, `0x10009e90`, `0x10019b80`, `0x1001a610` are
  no longer function starts; the whole range `0x10024c90`-`0x1002761f` is now recovered as one function
  `FUN_10024c90`, so the blitter layer (colour-keyed vs alpha-blended blits, the 16.16 source matrix,
  the per-plane alpha table) could not be re-verified and is **not claimed here**.
* `0x10002970` and `0x10002e90`/`0x10022690` are likewise no longer starts: `0x10002970` now falls
  inside `FUN_10002940` (`0x10002940`-`0x100029bc`), and the exported `Npeva*` names do not appear in
  the current index at all. The export table therefore needs a fresh recovery pass.
* `0x10010990`, `0x10011cd0`, `0x100198f0` and `0x1000f260` have different bodies than in the earlier
  snapshot; §5.2, §5.5 of this document and §6 describe the **current** text.
* The claim that kind-3 text drawing read a colour at `S+0x35` through `FUN_10013dc0` was wrong:
  `FUN_10013dc0` is the *outlined-shape* companion of `FUN_100137d0` (`functions/0x10013dc0.c:26`-`:69`),
  and the kind-3 reads live in `FUN_10012cc0` (§5.4).
* The renderer fields at `+0x18208`/`+0x1820c`/`+0x18218`/`+0x1821c`/`+0x1822c`/`+0x18244` and the
  ≥0x98-byte style-state block described in an earlier draft are **not present** in the current
  `FUN_1001ea80`/`FUN_1001e170`/`FUN_10011cd0` and are dropped.

If the earlier snapshot is still wanted, the export must be re-run with the profile that produced it;
`target_sha256` of the current corpus is quoted at the top of this document so the two can be told apart.

---

## 9. Needs live tracing

1. **The `SetTimer` callback.** Ghidra recovers only `FUN_100228b0` ending at `0x100228d2`, and the
   region around `0x10022690`/`0x100228d2`-`0x10022970` has no function. The order of
   `FUN_10002ee0` relative to `FUN_10004d50`/`FUN_10006110` per tick, and the source of the `page`
   argument (`doc+0x119c`), are unconfirmed. A disassembler pass over that range should settle it.
2. **The frame walk and the final blit.** `FUN_1000fac0` builds the `frame+0x1e` item lists and
   `FUN_10015e10`/`FUN_100162b0` draw per object, but no recovered function walks the page/frame list
   into them, and no recovered function writes pixels: the only candidate region
   (`0x10024c90`-`0x1002761f`, §8) was recovered as one blob.
3. **Who fills the table.** §5.9 establishes the mechanism — the frame offset arrives in `block[3]`, and
   for an object inside a motion graph it is used as an *index* into the kind-7 draw item, which supplies
   `w`/`256−w` — and it settles (a), which argument seeds it: `functions/0x100162b0.c:50`-`:51` and
   `functions/0x10015e10.c:79`-`:84`, the two draw walkers, in two different units. What is left:
   (b) who writes `item[1]…item[0x100]`, i.e. the motion-graph curve itself — `FUN_10001c30`, called at
   `functions/0x1000d130.c:50`, whose output buffer `(int)param_1 + 0x1da` Ghidra cannot square with the
   0x20a-byte item (`functions/0x1000d130.c:48`-`:50`); and (c) how `doc+0x12a4` (the page duration,
   `functions/0x10006110.c:748`/`:754`), `doc+0x12ae` and the `GetTickCount()/10` stamp in `doc+0x10`
   (`functions/0x1000fac0.c:61`) turn wall-clock time into the offset and pick the frame pair. (b) and (c)
   are the two numbers needed to reproduce *when* a frame looks part-way between keyframes; everything
   downstream of a given offset is settled.
4. **`FUN_1000afe0`'s return value.** It has exactly two byte lanes — byte 0 (`functions/0x1000afe0.c:25`,
   `:39`, `:48`) and byte 3 (`:60`, `:72`, `:79`) — and returns one `char`, so bytes 1 and 2 of a colourRef
   are never interpolated. Whether the byte-3 computation reaches anything is what Ghidra's unmapped
   output variable (§5.10) hides; the one call site followed so far keeps only the returned byte
   (`functions/0x10016960.c:123`-`:126`), as a colour index.
5. **`FUN_1000ad20()`** — read as the timed pen width (`functions/0x100137d0.c:116`,
   `functions/0x10012cc0.c:76`) with a `0x7d01`/32000 clamp. Its unit and origin are unverified.
6. **The render-mode word** (`param_5` / `param_10`). Confirmed only as a threaded argument and by its
   bit tests; which record or call site produces a given mode (and why the byte tests `== 0x0e`/`== 0x0a`
   coexist with the `0x6000`/`0x9000`/`0xe000` bit fields) needs a trace.
7. **The legacy pass (`level < 4`) per-kind details.** §3.2 lists the anchors verified by line; the full
   per-kind behaviour of `functions/0x100050a0.c:92`-`:702` — especially which of the OR-chains into
   `byte(S+0x04)` and `byte(S+0x0b)` correspond to which recorded anchor setting — needs both a trace
   and a re-read of that block.
8. **The pen style bucket boundaries.** The switch and division are confirmed; the `b` ranges in §5.7
   are my arithmetic and should be checked with a crafted `'X'` sweep.
9. **`H+0x22`/`H+0x25`/`H+0x26`.** Narrowed by §5.9: `H+0x26` is matched against `item+0x206` at draw
   time (`functions/0x1000e760.c:27`, `:68`; `functions/0x1000d130.c:51`), so it is the motion-graph
   link. Still open: what `FUN_10003a00` allocates for it, and the meaning of the grouping rule at
   `functions/0x100050a0.c:742`-`:778`.
