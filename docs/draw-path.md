# The draw path — per-frame evaluation, the style model, and `FUN_1000fac0`

Analysis of `npeva32.dll` (Ver 2.81) from the Ghidra pseudocode corpus in
[`research/ghidra/decompiled/functions`](../research/ghidra/decompiled/functions).
This document answers two questions:

1. **What is the style/colour model behind the `'X'` record?** — where the bytes land, which
   keyframe wins, how they become GDI objects, and where alpha lives.
2. **What does the per-frame evaluator `FUN_100050a0` do, and how does `FUN_1000fac0` turn its
   work into pixels?**

Every claim cites `functions/0x<addr>.c:<line>` (relative to `research/ghidra/decompiled/`).
Claims are marked **confirmed** (read directly from pseudocode) or **inferred** (my reading of
structure names, magnitudes, and calling conventions). Where the pseudocode cannot settle a
question it goes into [Needs live tracing](#needs-live-tracing), not into the body as fact.

Sibling document: [records-objects.md](records-objects.md) holds the on-disk record layouts and
the per-kind runtime object tables; this document does not repeat them, it references them.

---

## Notation

The pseudocode types almost every pointer as `int`, `short *` or `undefined4 *`, and Ghidra scales
offsets by that type. Offsets below are **byte offsets**; where Ghidra printed a scaled expression
the byte offset is computed from the declared type, and the two genuinely ambiguous cases are
called out in §7.

| Name | Meaning |
|---|---|
| `doc` | the document/context block. Entry points receive it as `param_1`; in the draw path it is reached as `**(int **)(*param_1 + 0x218)` (`functions/0x100114d0.c:28`) or `*(int *)(*param_1 + 0x120)` (`functions/0x100137d0.c:236`). |
| `renderer` | `*(int *)(doc + 0xc)` — the GDI-side block (`doc+0xc` read at `functions/0x10002ee0.c:26`). |
| `page` | a page block, `page+4` = keyframe-record list, `page+8` = frame list (`functions/0x1000eb20.c:21`, `functions/0x100050a0.c:441`). |
| `frame` | a frame block. `frame+0x0c` = primary object list, `frame+0x10` = secondary object list, `frame+0x18` = frame number (`functions/0x100050a0.c:712`, `:715`, `:794`). |
| `H` | an **object header**. `H+0x18` = kind byte, `H+0x1a` = payload/style pointer, `H+0x08`/`H+0x0c` = doubly-linked chain, `H+0x14` = singly-linked chain, `H+0x10` = owning frame (`functions/0x100050a0.c:721`, `:808`-`:815`, `:596`, `:657`). |
| `struct` | the object's point/parameter block, returned by `FUN_1000b840(H, i)` (`functions/0x100050a0.c:299`, `functions/0x1000b840.c:36`-`:55`). |
| `S` | the object's **style record**, `*(int *)(H + 0x1a)` for kinds 2, 3, 9, 0xc (`functions/0x100044d0.c:23`, `functions/0x100050a0.c:301`, `functions/0x10015e10.c:31`). |

Two objects, `A` and `B`, are always handled together: every drawing helper takes a *pair* block
whose `+4` is object A and `+8` is object B (`functions/0x10017040.c:31`,
`functions/0x100132e0.c:42`-`:43`, `functions/0x100137d0.c:91`-`:92`). **Inferred:** A is the
previous keyframe and B the next, because `FUN_10017d70` picks whichever of the two has the
*smaller* frame number as its source (`functions/0x10017d70.c:51`-`:66`).

---

## 1. Answer in brief

**The style/colour model.** A `'X'` record does not create an object — it writes **12 bytes into an
existing object's style record** `S`, at `S+0x1a` for kind 2 (shapes) and `S+0x25` for kind 3 (text)
(`functions/0x100044d0.c:21`-`:30`). Those 12 bytes are three 4-byte *colour references*:

| slot | bytes (kind 2) | bytes (kind 3) | how it is used |
|---|---|---|---|
| colourRef 0 | `S+0x1a`…`S+0x1d` | `S+0x25`…`S+0x28` | the **fill** colour, `CreateSolidBrush` |
| colourRef 1 | `S+0x1e`…`S+0x21` | `S+0x29`…`S+0x2c` | the **second** colour: hatch fill or the sprite colour key |
| colourRef 2 | `S+0x22`…`S+0x25` | `S+0x2d`…`S+0x30` | the **pen**: RGB in bytes 0-2, pen *style* bucket in byte 3 |
| (pen alpha) | `S+0x29` | — | `'X'` forces this byte to 0 for kind 2 (`functions/0x100044d0.c:50`-`:51`) |

Each colourRef is a `COLORREF`-shaped little-endian dword — byte 0 = blue, 1 = green, 2 = red,
byte 3 = alpha — but **the alpha byte is read separately**, never as part of the brush
(`functions/0x100137d0.c:179`-`:185`, `:219`-`:228`). `CreateSolidBrush` is always called on a colour
with the top byte masked off (`functions/0x1001a340.c:39`); `CreatePen` is called on the colour
*with* the top byte, which the pen layer then replaces with `S+0x25`, the style bucket
(`functions/0x100137d0.c:270`, `functions/0x1001a3d0.c:40`-`:47`).

**Alpha is a separate pipeline, and the GDI path never uses it.** Alpha only takes effect when the
object's bitmap is blitted by `FUN_100269d0`, and even there only when the blit's `alpha` byte is
neither 0 nor 255 (`functions/0x100269d0.c:50`-`:53`, `:198`-`:208`). At `alpha == 255` the routine
takes a `bit blt with a colour key` shortcut (`:64`-`:72`); at `alpha == 0` it blits nothing at all
(`:80`-`:92`). The draw path that produces shape and text items reaches `FUN_100114d0`, and the
alpha byte it passes is `*(int *)(renderer + 0x122)` — 255 in the only traced run
(`functions/0x100114d0.c:52`). So shapes and text are composited **opaquely**; the per-keyframe
alpha fields (`local_478`, `local_474`, the third colourRef's byte 3) feed a code path that this
trace never reaches.

**The evaluator.** `FUN_100050a0` is not a tween engine. It is a three-pass **normaliser** over one
page: it rescales every coordinate in place by the page's 13-bit scale factors, resolves per-kind
cross-object fixups, renumbers frames, moves kinds 7/9/0xc/0xf out of the render list into a side
list, applies two "duplicate the first colour" rules, and returns `doc+0x1ac`. It computes no
fractions and draws nothing.

**The builder.** `FUN_1000fac0` re-walks the same tree, allocates a 0x20a-byte **draw item** per
drawable object and chains it at `doc+0x124`, resolving each frame's *(A, B)* keyframe pair while it
goes. Actual rasterisation happens later, in the dispatch chain
`FUN_10010990 → FUN_10011cd0 → FUN_10015e10 / FUN_100162b0 → FUN_10017040 → FUN_100137d0 / FUN_10013dc0 → FUN_100114d0 → FUN_100269d0`.

---

## 2. Frame entry point and pipeline

**Confirmed.** The per-frame entry point is `FUN_10002ee0(doc, page)`:

```
FUN_10002ee0:
  if (page == 0) page = *(uint *)(doc + 0x119c);      // functions/0x10002ee0.c:21-23
  v = FUN_100050a0(doc, page);                        //                                   :24
  FUN_1000fac0(doc);                                  //                                   :25
  renderer = *(int *)(doc + 0xc);                     //                                   :26
  if (renderer != 0)
      FUN_1000feb0(renderer, (short *)(doc + 0x124),
                             (short *)(renderer + 0xc), 1);   //                         :29
  return v;
```

* `FUN_100050a0` returns `*(short *)(doc + 0x1ac)` when it is given the page list head
  (`functions/0x100050a0.c:792`); the same value is returned from the early-out at `:455`.
* `FUN_1000feb0` computes two aspect ratios from `doc+0x124` (a 4-short rect) against
  `renderer+0xc`/`renderer+0x10` and `renderer+0x18`/`renderer+0x14`, picks the smaller one when its
  4th argument is 1, and stores it at `renderer+0x20`, `+0x30`, `+0x40`
  (`functions/0x1000feb0.c:34`-`:90`). **Inferred:** a uniform fit-scale for the composed frame; the
  three writes are all the same value (`:68`, `:71`, `:87`-`:90`).
* The caller of `FUN_10002ee0` is the `SetTimer` callback, whose containing function Ghidra never
  recovered (range `0x100228d2-0x10022970`). See [Needs live tracing](#needs-live-tracing).

**Confirmed.** Two other entry points reach the same draw chain without the evaluator:
`FUN_10002e90` → `FUN_1000fac0` only (`functions/0x10002e90.c:21`, reachable from the exported
`NpevaSetContext` at `functions/0x10002970.c:55`), and the `WM_TIMER`/`WM_RBUTTONDOWN` path
`FUN_10002f30` → `FUN_10004d50` → `FUN_10006110(..., param_7)` → the draw chain via `FUN_10008170`
(`functions/0x10004d50.c:52`, `functions/0x10006110.c:331`).

---

## 3. `FUN_100050a0` — the per-frame evaluator (836 lines)

### 3.1 What it is given, what it returns

**Confirmed.** `int __cdecl FUN_100050a0(int doc, uint page)` (`functions/0x100050a0.c:13`).

* `doc+0x1194 = frame_list_head` (`:441`), read back as `page+8` by `FUN_1000eb20`
  (`functions/0x1000eb20.c:21`) — i.e. **the page block and `doc+0x1194` name the same frame list**.
* `doc+0x1198` is cleared at `:451`; it is a `HANDLE` that `FUN_10004d50` frees with `FUN_10019330`
  and nulls (`functions/0x10004d50.c:162`-`:166`).
* Frame chain = `frame+4`; object chain = `H+0x14` off `frame+0xc`
  (`:449`, `:454`, `:596`, `:780`, `:832`).
* Scale factors: `page+0x10` (x) and `page+0x12` (y), used as 13-bit fractions. The repeated idiom is

  ```
  v = coord * scale;  v = (v + (v >> 0x1f & 0x1fff)) >> 0xd;   // round, then /8192
  clamp to ±32000                                               // :285-:293 and ~60 copies
  ```

  so **scale 8192 = 1.0** and the coordinate range is clamped to ±32000.
  `page+0x12` also acts as a *flag* in the kind-3/4/6/9/0xc guards (`:227`, `:350`, `:412`, `:677`
  region) — the same word is tested for `!= 0` before those branches run.

### 3.2 Pass 1 — per-object normalisation (`:449`-`:703`)

For every object of every frame, keyed on `H+0x18` (`:222` is the same switch in the second
traversal; the switch label is `switchD_1000519c`):

| kind | what the evaluator writes | citation |
|---|---|---|
| 2 (shape) | scales `H+0x02` and every point of `struct` in place | `:293`, `:297`-`:341` |
| 3 (text) | `S+0x21 ← (short)struct+0x21`; `S+0x31 ← S+0x29`; scales every point (`S+0x06`/`S+0x0a` start from `struct+0x06`, `+0x0c`/`+0x0e` from `struct+0x11`, `+0x10`/`+0x12` from `struct+0x16`) | `:301`-`:341` |
| 4 | if `page+0x12 != 0`: the 56-byte gate (`:352`-`:355`, see §3.5) must *not* be at `S+0x33 == 2`; then `S+0x21 ← (short)struct+0x21`, `struct+4 = 2` | `:350`-`:360` |
| 6 | scales `struct+0x02`, `+0x06`, `+0x0a`, `+0x0c` | `:378`-`:394` |
| 7 (`'Q'`) | see §3.4 | `:593`-`:610` |
| 9 | scales `struct+0x02`, `+0x06`, `+0x00`, `+0x04` — **four shorts, i.e. a rect, not a pen width**; then if `struct+8 == 0x1b`: either `struct+4 = 3` and `struct+9 ← FUN_1000c440(doc, &DAT_1006011c)`, or copy `struct+0x21` into the first kind-9 object of the *frame at `H+0x10`* whose style satisfies `0 < byte(S+8) < 3`, and set `struct+4 = 0` | `:611`-`:675` |
| 0xc | `local_38`/`local_34` = `*(int *)(rec + 0x20/0x24)` of the page record `*(int *)(FUN_1000eb20(page) + 8)`; `local_18 = 1` when `rec+0xe` is in `[local_34, local_38)`; gate on `rec+0x10` and `*(short *)(renderer+0x191e+4)`; then scales every point of `struct` | `:421`-`:427`, `:677`-`:702` |
| others | fall through to `switchD_1000519c_caseD_4` unchanged | `:704` |

**Confirmed.** Kind 3's `S+0x31 ← S+0x29` copy is the reason the text draw path reads a colour at
`S+0x31`: it is a duplicate of the style record's field at `S+0x29`
(`functions/0x10012cc0.c` — see §5.4).

### 3.3 Pass 2 — renumber and de-list (`:708`-`:833`)

**Confirmed.**

```
for (frame = page+8; ; frame = frame+4) {
    if (frame == 0) { …pass 3…; return doc+0x1ac; }        // :709-:710, :792
    *(short *)(frame + 0x18) = n++;                         // :794-:795   frame renumbering
    for (H = frame+0x14-list; H; H = H+0x14) {              // :798-:831
        if (H.kind == 5) { resolve through FUN_100101c0; }   // :802-:805
        switch (H.kind) {
        case 7:  unlink from the +8/+0c doubly-linked chain; // :807-:815 (falls through)
        case 9: case 0xc: case 0xf:
            patch head-or-prev+0x14 = H+0x14;                // :819-:824
            FUN_1000ea60(H, prev_side_list_tail, frame, 1);  // :825
            tail = H;                                        // :826
            break;
        default: prev_kept = H;                              // :828-:830
        }
    }
}
```

So **kinds 7, 9, 0xc and 0xf are removed from the frame's primary object list and appended to the
secondary list** (`frame+0x10`, the list the pass-3 sweep falls back to at `:715`), via
`FUN_1000ea60`, which also fills the object's 0x2c-byte frame record (§3.6). Kind 5 objects are
*substituted* by the object stored at `H+0x1a`'s `+4`/`+8` (`FUN_100101c0`,
`functions/0x100101c0.c:38`-`:48`).

### 3.4 Kind 7 (`'Q'`) — the bevy counter

**Confirmed.** `:593`-`:610`:

```
H+0x26 = FUN_10003a00(doc);                         // :594-:595  allocate a record
for (o = frame+0xc; o; o = o+0x14)                  // :596
    if (*(byte *)(o + 0x22) == bevy)                // :597
        *(int *)(o + 0x26) = H+0x26;                // :598
bevy = bevy + 1;                                    // :601
unlink H from its +8/+0c chain;                     // :602-:609
```

`bevy` is the frame-local counter `local_4c`, reset to 0 at `:450`. So a `'Q'` motion graph allocates
one record and **donates it to every object of the same frame whose header byte `H+0x22` equals the
counter**; the `'Q'` object itself is then unlinked (it is never drawn).

The same byte `H+0x22` is written once, in the kind-9 case: `*(byte *)(H + 0x22) = bevy`
(`:416`), immediately after `*(short *)(H + 0x21) = *(short *)(prev + 8)` (`:415`), where `prev` is
the previous kind-9 object of the previous frame (`FUN_1000ebe0`, §3.7).

**Inferred.** `H+0x22` is a *motion-graph slot index* assigned by object type 9, and objects listed
after a `'Q'` inherit its record. `H+0x21` is a keyframe-chain id carried from the previous frame's
matching object; the draw path reads it as `*(int *)(H+0x21) & 0xff00` for the dither-mode test
(`functions/0x10011cd0.c:78`) and writes a dword into the same slot from the resolved style state
(`functions/0x10011cd0.c:226`). The two readings disagree on width; see §7.

### 3.5 The 56-byte scratch table at `doc+0x11a0`

**Confirmed.** `FUN_10006110` builds a table of 8 × 7 bytes while loading a page: on a *start* record
`uVar18 == 1` it clears 8 dwords at `doc+0x11a0` (`functions/0x10006110.c:202`-`:210`); for each of
8 slots, if `*(short *)(param_1 + 0x128 + slot*2) == *(short *)(doc + 0x12a8)` it writes
`*(short *)(rec + 0x18)`, `*(float *)(rec + 0x1c)`, `*(short *)(rec + 0x20)` and one more short into
`doc+0x11a0 + slot*7`, `+1`, `+3`, `+5` (`:213`-`:237`).

The only reader found is the kind-4 gate in the evaluator: it searches the table for the entry whose
byte 2 equals the object's 2nd byte and byte 6 equals the current frame number `sVar7`
(`functions/0x100050a0.c:352`-`:355`).

**Inferred.** `doc+0x12a8` is a page-relative *start frame* (it is assigned from `doc+0x12a6` at
`functions/0x10004a90.c:71`), so the table is "the 8 timed slots of this page: target object byte,
frame number, a float, and a short". Kind 4 objects are the only objects gated by it, which reads as
an audio/caption-style timed slot mechanism. **Not settled by pseudocode.**

### 3.6 The 0x2c-byte per-frame record (the object's keyframe record)

**Confirmed.** `FUN_1000ea60(H, prev, frame, mode)` allocates a 0x2c-byte record (`FUN_10003bc0(doc,
0x2c)`) and fills it (`functions/0x1000ea60.c:42`-`:67`):

| offset | value | note |
|---|---|---|
| `+0x02` | `(byte)mode` | `1` from pass 2, `0` from `FUN_10004d50`'s loop |
| `+0x04` | `H` | the owning object |
| `+0x08` | `prev` | previous record |
| `+0x10` | `0` | cleared |
| `+0x12` | `*(short *)(H + 0x21)` | the object's chain id (§3.4) |
| `+0x14` | `*(short *)(frame + 0x18)` | the frame number written at `:794` |
| `+0x22`, `+0x2a` | `0` | |
| `+0x24` | `*(short *)(H + 8)` | |
| `+0x26` | `*(short *)(H + 0xc)` | |
| return | the record, linked as `prev+0xc` | `:57`, `:62`-`:64` |

When no object is current (`param_3 == 0`) it instead stores `*(short *)(doc + 0x12a4)` at `+0x14`
(`:27`, `:33`) — the page's **duration**, written by `FUN_10006110` at
`functions/0x10006110.c:748`/`:754`.

**Confirmed.** `FUN_10004d50` walks this very list per frame and calls `FUN_10006110` for each
record, with `local_6c = *(int *)(frame + 4)` or `FUN_1000eaf0(frame, 0)`
(`functions/0x10004d50.c:46`-`:53`, `:142`-`:170`), and reads `rec+0x1e`/`rec+0x22` back
(`:148`, `:153`). `FUN_1000f210(page, obj)` returns `*(int *)(rec + 4)` — the *object* — for the
record whose `rec+0x14 - doc+0x12a8 == frame number` (`functions/0x1000f210.c:21`-`:24`).

### 3.7 Pass 3 — colour duplication and group records (`:711`-`:792`)

**Confirmed.** After the frame list is exhausted the evaluator re-walks every frame's object lists
(`frame+0xc`, falling back to `frame+0x10` when empty) and, per object:

```
switch (H[0x18]) {
case 2:   S = *(H + 0x1a);
          if (S && (S[4] & 0xe0) == 0xe0) *(int *)(S + 0x1e) = *(int *)(S + 0x1a);   // :722-:726
case 3:   S = *(H + 0x1a);
          if (S && (S[0xb] & 7) == 7)     *(int *)(S + 0x29) = *(int *)(S + 0x25);   // :728-:732
case 0xe: FUN_1000f260(H, 0xe);                                                          // :734-:735
}
if (FUN_1000ebe0(H) == 0 && H+8 != 0)  unlink H;                                        // :737-:741
if (H+0x26 == 0 && H[0x25] != 0 && H[0x18] != 0) {                                      // :742-:778
    H+0x26 = FUN_10003a00(doc);
    …give the same +0x26 to every later object whose byte H[0x25] matches, and clear theirs…
    H[0x25] = 0;
}
return *(short *)(doc + 0x1ac);                                                        // :792
```

**Confirmed.** Both colour rules key on a flag byte in the **style record header** (`S+0x04` for
kind 2, `S+0x0b` for kind 3) — *not* on a byte inside the 12-byte colour block — and both mean
"colourRef 1 has no value of its own; copy colourRef 0 over it". `FUN_10003df0` (the `'r'` style
copy) copies the header range that includes `S+0x02`…`S+0x05`, the 16-byte colour region
`S+0x1a`…`S+0x29`, and each point's flag byte, which is where those header flags come from
(`functions/0x10003df0.c` — table in [records-objects.md](records-objects.md)).

**Inferred.** The `& 0xe0` / `& 7` shapes are the "value absent" markers of the two formats; the
third colourRef is never defaulted this way, which matches the pen always having a definite colour.

### 3.8 What the evaluator does *not* do

**Confirmed, by absence over all 836 lines:**

* it never calls a drawing or GDI function (its callee set is
  `FUN_1000b840/1000ea60/1000eb20/1000ebe0/1000ec30/1000f260/10003a00/1000c440/10003b30`);
* it never computes a blend fraction;
* it does not touch `doc+0xed7`, `doc+0xfe0` or `doc+0x124`, which are the builder's and the
  renderer's state;
* the only colours it touches are the two duplications at `:725` and `:731`.

The `'D'` command byte `\a`/`\t`/`\f`/`\x0f` handling in the evaluator is the object-kind switch of
§3.3 (`functions/0x100050a0.c:806`-`:830`), **not** a text command: the `'D'` command dispatch during
playback lives in the *record loader* (`functions/0x10006110.c:324`-`:337`, `case 0x44`).

---

## 4. The style block — write side

**Confirmed.** `FUN_100044d0(doc, H, byte attr, byte *payload /* 11 bytes */)`:

```
if (H == 0) return;                                  // functions/0x100044d0.c:20
kind = *(char *)(H + 0x18);
if (kind == 2) base = *(int *)(H + 0x1a) + 0x1a;     // :22-:24   S + 0x1a
else if (kind == 3) base = *(int *)(H + 0x1a) + 0x25;// :25-:30   S + 0x25
else return;                                          // any other kind: the record is dropped
base[0]      = attr;                                  // :31
base[1..10]  = payload[0..9];                         // :32-:43
base[11]     = payload[10];                           // :42
if (*(short *)(doc + 0x16c) < 0x101) {                // :44   level guard
    if (kind == 3) base[11] = 0;                      // :45-:47
    base[7] = base[3];                                // :48   colourRef1.alpha := colourRef0.alpha
}
if (kind == 2) base[0xf] = 0;                         // :50-:52   S+0x29, the pen alpha
```

**Confirmed consequences.**

* `'X'` is a *write to an existing object*, so it has no coordinate and no count of its own: it
  cannot create or move geometry.
* A keyframe without a matching `'X'` keeps whatever the style copy (`'r'` → `FUN_10003da0` →
  `FUN_10003df0`) brought over from the referenced object
  (`functions/0x10003da0.c` — resolves the `param_3`-th object of the `doc+0xe9b` list, 1-based).
* At level < 0x101 the second colour's alpha is *forced* to equal the first colour's alpha, and kind
  3's byte 11 is zeroed. That is a level-gated format fix-up, not a rendering choice.
* `base[0xf]` (`S+0x29`) is zeroed for kind 2 only. It sits 4 bytes past the 12-byte block, in the
  pen sub-block, which is why the pen colour dword read at draw time
  `(S+0x29 << 24) | RGB@S+0x22` normally has a zero top byte before the style byte overwrites it.

---

## 5. The draw path

### 5.1 `FUN_1000fac0` — the draw-list builder (179 lines)

**Confirmed.** `void __cdecl FUN_1000fac0(int doc)` (`functions/0x1000fac0.c:13`).

```
*(int *)(doc + 0xed7)  = 0;                                    // :24
*(undefined4 *)(doc + 0xfe0) = 0;                              // :25
*(short *)(doc + 0x12b2) = -1;                                 // :26
thunk_FUN_100198f0();                                          // :27   clears doc+0xed7 = 0, doc+0xfe0 = 1
for (page = *(doc + 8); page; page = *(page))                  // :29-:31   chain at +0x00
  for (frame = *(page + 8); frame; frame = *(frame + 4))        // :32-:33   chain at +0x04
    for (H = *(frame + 0xc); H; H = *(H + 0x14)) {              // :35, :97, :119
       …
    }
```

Per object:

* A 0x20a-byte **draw item** is allocated with `FUN_10003bc0(doc, 0x20a)` and chained through
  `item+0x1e` / `item+0x202`, with a flag byte at `item+0x206`
  (`:60`, `:74`-`:76`, `:82`, `:156`, `:164`). The head lands in `*(doc+0x124)` (`:57`, `:164`).
* Kind 7 is handled first: `FUN_1000d130(doc, local_20a, H)` copies the motion graph's points into
  `doc + 0x1e2 + struct`, forces the last point's flag to 4, sets `doc+0x57` and
  `doc+0x16f = LAB_100145c0` (`:43`-`:56`).
* Kind 5 objects are substituted by `FUN_100101c0` before their kind is tested
  (`:122`-`:128`, `functions/0x100101c0.c:38`-`:48`).
* Kind 0xc objects are accumulated by `FUN_1000d300(doc, H, &local_3c)` (`:149`).
* Item byte `+0x1b` gates a short accumulator at `item+0x22` (`:64`, `:154`, `:162`).
* `doc+0xed7` is set when a kind-0xc object *or* a kind-2 object with a style is found
  (`:91`-`:94`); `FUN_100198f0` clears it and sets `doc+0xfe0 = 1`
  (`functions/0x100198f0.c:27`-`:31`).

**Inferred.** `doc+0xed7` is a "this frame contains a solid/clip-carrying object" flag; it is the
gate for the main drawing chain (§5.3), so a frame with none of those objects draws nothing at all.

### 5.2 The renderer's per-frame state words

**Confirmed.**

| field | meaning as read by the pseudocode | citation |
|---|---|---|
| `doc+0xed7` | cleared at builder entry, set for kind 0xc / kind 2 with style; the master gate of the draw chain | `0x1000fac0.c:24`, `:91`-`:94`; `0x10010990.c:32`, `:88`; `0x10011cd0.c:217`; `0x100162b0.c:168` |
| `doc+0xfe0` | cleared by `FUN_1000fac0`, set by `FUN_100198f0`; read by the draw chain's tail | `0x1000fac0.c:25`; `0x100198f0.c:29`; `0x100162b0.c:173` |
| `doc+0x12b2` | "previous object's `struct+0x14`", seeded to -1 | `0x1000fac0.c:26`, `:105`, `:162` |
| `doc+0x12b4` / `doc+0x12b8` | the previous object's `struct+0x16` / `struct+0x18` | `0x1000fac0.c:106`-`:112` |
| `doc+0x19b` | when 0, force `local_164 = 3` | `0x10011cd0.c:86`-`:88` |
| `doc+0x199` | must be 1 for the dither override | `0x10011cd0.c:89` |
| `doc+0x12b3` | when non-zero, force `local_164 = 3` | `0x10011cd0.c:91`-`:93` |
| `doc+0x19b`, `doc+0x12b3`, `doc+0x12b4` | also gate the "keep the old surface" test | `0x100114d0.c:36`-`:43` |
| `doc+0x193` | set to 1 by the kind-2 text-fallback and the kind≠2 path | `0x10015e10.c:58`, `:108` |
| `doc+0x19d`, `doc+0x19f`, `doc+0x1a7` | pen width and the two per-frame caps | `0x10015e10.c:143`-`:144`, `0x100162b0.c:98`-`:100` |
| `doc+0x212` | blitter scratch (source pixel / key) | `0x100265d0.c:83`, `0x100269d0.c:136` |
| `doc+0x1d0`…`doc+0x1e0` | the 16.16 blit matrix and its inverse | `0x100269d0.c:156`-`:160` |

### 5.3 The dispatch chain

```
FUN_1000fac0  ──(build item list)──►              functions/0x1000fac0.c
FUN_10010990  ──pair resolution──►                functions/0x10010990.c
   ├─ param_4 == 0 → FUN_100114d0 directly        functions/0x10010990.c:99
   └─ else → FUN_10011cd0 (0x214-byte buffer)     functions/0x10010990.c:91, :103
         ├─ style resolution + kind 0xc           functions/0x10011cd0.c:113-:234
         ├─ FUN_10015e10   (kind 2 and the sprite branch)   functions/0x10011cd0.c:329
         │     └─ FUN_10017040 → FUN_100137d0 / FUN_10013dc0  functions/0x10015e10.c:142
         ├─ FUN_100162b0   (the two-keyframe path)          functions/0x10011cd0.c:171
         │     └─ FUN_10017040 → FUN_100137d0 / FUN_10013dc0  functions/0x100162b0.c:88
         └─ tail: FUN_100114d0 when doc+0xed7 and !doc+0xfe0   functions/0x10011cd0.c:173
                                                + functions/0x100162b0.c:168-:173
FUN_100114d0  ──► FUN_100269d0 (or FUN_100265d0)   functions/0x100114d0.c:47-:52
```

**Confirmed, pair resolution (`FUN_10010990`).** For each frame object `H` (chain `+0x14`) it forms
the pair `local_10 = { 0, H, FUN_1000f210(page, H) }` — the third element is the object stored in the
*keyframe record* for this frame number (`functions/0x10010990.c:36`-`:46`,
`functions/0x1000f210.c:21`-`:24`) — unless byte `H+0x1a+0x45` is set, in which case both pair slots
get `H` itself (`:45`-`:46`). The drawn rectangle is `struct+0x16 … struct+0x1a` (`:65`-`:77`).

**Confirmed, the gate.** `FUN_10011cd0` only draws when
`H.kind == 2 && *(int *)(H_A + 0x24) != 0 && *(int *)(H_A + 8) != 0 && *(int *)(doc + 0xed7) != 0`
(`functions/0x10011cd0.c:217`-`:218`); otherwise it skips straight to the tail
(`functions/0x10011cd0.c:342`).

### 5.4 Read side — colours and the pen

**Confirmed.** The style record is copied into a 46-byte stack block before use
(`FUN_100132e0` copies 11 dwords + 1 word from `H_A+0x1a`; `FUN_10017d70` copies 0x1c dwords + 1 byte
= 113 bytes when the *next* frame's object is the richer source, `functions/0x10017d70.c:44`-`:50`).
All reads below are against that copy, i.e. against `S`.

Kind 2 (`FUN_100137d0`):

| read | use | citation |
|---|---|---|
| `*(int *)(S+0x1a)` | fill `COLORREF` → `CreateSolidBrush` | `:179`, `:187`-`:191`, `:208` |
| `*(int *)(S+0x1e)` | second colour: `CreateHatchBrush` when `local_478` is 0 or 255, else `FUN_1001e170` | `:219`, `:220`-`:234`, `:240` |
| `S+0x1d` | fill alpha → `FUN_100098e0(…, local_478, …)`; 0 or 255 means "no blending" | `:181`-`:185` |
| `S+0x21` | second alpha → `FUN_100098e0(…, local_474, …)` | `:222`-`:227` |
| `S+0x22`…`S+0x24` | pen RGB | `:270` |
| `S+0x25` | pen **style bucket**; replaces byte 3 of the pen colour before `CreatePen` | `:270`, `:272` |
| `S+0x29` | pen alpha (the byte `'X'` zeroes) | `functions/0x100044d0.c:50`; compared at `0x100137d0.c:269` |
| `S+0x19` | a byte mode: `FUN_1001e700` when 1, `FUN_1001ea80` when non-zero | `:242`-`:249` |
| `S+0x18` | a dword; `1`, `2` or `0xb` selects a colour-rewrite mode from `*(int *)(S+0x19)` | `:147`-`:165` |
| `S+0x12`, `S+0x14`, `S+0x1a` | point/control-point table indices | `:83`-`:99` |

Kind 3 (`FUN_10012cc0`, reached from `FUN_10013dc0`, `functions/0x10013dc0.c:83`): fill at `S+0x25`,
second colour at `S+0x29`, the two alpha bytes at `S+0x28`/`S+0x2c`, the box colour at `S+0x31` (the
evaluator's copy, §3.2), the pen colour at `S+0x35`, a pen width byte derived at `S+0x34` from the
average of the two alphas and restored afterwards, and the style byte passed as a literal `0` — text
outlines are always solid (`functions/0x10012cc0.c`, table in
[records-objects.md](records-objects.md)).

The GDI setters:

* `FUN_1001a340` (`renderer = param_1+4`): `DeleteObject` + `CreateSolidBrush(color & 0xffffff)` +
  `CreatePen(0, 1, color)` and stores brush at `renderer+0x181c8`, pen at `renderer+0x181cc`, colour
  at `renderer+0x1823c`, copies at `+0x181f8`/`+0x18234`
  (`functions/0x1001a340.c:33`-`:51`). **The top byte is masked off here.**
* `FUN_1001a3d0`: the same 8 stores but `CreateSolidBrush(color)` **without the mask**
  (`functions/0x1001a3d0.c:40`-`:52`), and `SelectObject(renderer+0x1825c)`
  (`functions/0x1001a3d0.c:34`).
* `FUN_1001e700`: the *real* pen cache — reuses `renderer+0x181d0` while style, width and colour
  (`+0x18353`, `+0x1834f`, `+0x18238`) all match (`functions/0x1001e700.c:32`-`:51`).
* `FUN_1001ea80` / `FUN_1001e170`: the alpha-aware brush+pen pairs
  (`renderer+0x18208`/`+0x1820c`, `+0x1822c`, `+0x18218`/`+0x1821c`, `+0x18244`)
  (`functions/0x1001ea80.c:31`, `:57`; `functions/0x1001e170.c:35`, `:56`, `:62`).

**Confirmed, pen style buckets.** `FUN_1001ea80` switches on
`(byte * -5 + 0x57b) / 0xff` (`functions/0x1001ea80.c:49`-`:55`); the shape byte also arrives
directly from `S+0x25` in the pen loop (`functions/0x100137d0.c:270`). The bucket value is
`floor((1403 - 5·b) / 255)`, so `b ∈ 0..25 → PS_SOLID`, and larger `b` walk through `PS_DASH`,
`PS_DASHDOTDOT`, `PS_DASHDOT`, `PS_DOT` down to `PS_NULL` for `b ∈ 230..255` (GDI `PS_*` are 0…5).
The arithmetic is confirmed; the exact bucket boundaries are **my derivation** of that division.
`FUN_1001e170` uses the neighbouring mapping `b >> 4` (same `PS_*` order,
`functions/0x1001e170.c:53`).

**Confirmed, colour rewrite modes.** `FUN_100098e0` (used by the shape path) and `FUN_10009b50` (used
by the text path, which also updates a palette index at `param_1+0x6c`) apply the same mask set to a
mode word — read in `FUN_100137d0` as `*(int *)(S + 0x19)`:

| test | effect | citation |
|---|---|---|
| `(mode & 0x9000) == 0x1000` | RGB ← 0xffffff, alpha ← 0 | `functions/0x100098e0.c:26`-`:34` |
| `(mode & 0xe000) == 0x200` | blend the two colourRefs' RGB and average their alphas (floor 0x80); **returns 1** | `:35`-`:48` |
| `(char)mode == 0x0e \|\| (mode & 0x6000) == 0x4000` | grey-out | `:51`-`:62` |
| `(mode & 0x6000) == 0x6000` | black / hide | `:63`-`:71` |
| `(mode & 0x8200) == 0x200` | timed variant through `FUN_1000ad20` (and `FUN_1000af90` in the text twin) | `functions/0x100098e0.c:72`; `functions/0x10009b50.c:66` |

The caller uses the return value: `local_474 = 1` switches the second colour from a hatch brush to
`FUN_1001e170` (`functions/0x100137d0.c:220`-`:234`).

### 5.5 The resolved-style state block (`FUN_10011cd0`)

**Confirmed.** `FUN_10011cd0` keeps a ≥0x98-byte style state in `local_a0`/`local_98`:

| offset | content | citation |
|---|---|---|
| `state+0x04` | `*(int *)(H + 0x1e)` — marks the state as belonging to this object | `:228`-`:229` |
| `state+0x14`…`+0x33` | 8 dwords copied from the cached style source `iVar6+0x14` when a kind-0xc object is present, or a kind-2 object with `H+0x21 != 0` | `:192`-`:196` |
| `state+0x22` | the pen width — copied to `H+0x22`… no: to the *drawing* width `sVar2` in `FUN_10015e10.c:55` and `FUN_100162b0.c:82`, and halved for the text path (`FUN_100137d0.c:204` uses `local_8 / 2`) | `0x10011cd0.c:224` |
| `state+0x25` | a byte colour index → `*(renderer + 0x318)` | `:223` |
| `state+0x84` | float → `*(float *)(H + 0x29)` | `:227` |
| `state+0x8c` | byte → `H+0x1d` | `:225` |
| `state+0x90` | dword → `H+0x21` | `:226` |

The style source `iVar6` is cached at `param_3+0x56`, invalidated when
`*(int *)(iVar6 + 0x66) != *(int *)(objA + 0x2a)`, and carries a mode byte at `iVar6+100` (0x64 in
the trace) plus a `-1` "drop this style" test at `iVar6+0x1e`
(`functions/0x10011cd0.c:113`-`:135`). `FUN_1000d300` is what actually consumes the 0xc-kind
keyframe data (`functions/0x10011cd0.c:201`, `functions/0x1000d300.c`).

**Inferred.** `state` is the fully resolved style (colour table index, pen, alpha, and the three
dwords the blitter needs at `+0x14`, `+0x18`, `+0x1c`, which `FUN_10015e10.c:133` and
`:168` pass to `FUN_1001a610`/`FUN_10019b80` as a source rectangle). Mapping its remaining fields
needs a live trace.

### 5.6 The interpolation base

**Confirmed.** `FUN_1000b300(out, ctx, pointA, pointB)` is the point interpolator:

```
if (B == 0) copy A;  if (A == 0) copy B;                 // functions/0x1000b300.c:23-:32
if (a == b) r = a;
else        r = *(int *)(ctx + 0x10) * a + *(int *)(ctx + 0xc) * b;
            r = (r + (r >> 0x1f & 0xff)) >> 8;           // :40-:42, :51-:53  weights /256
clamp:  r < -31999 → -32000 ; r > 31999 → 32000          // :43-:45, :54-:56
```

so **the fraction lives in `ctx+0xc` and `ctx+0x10` as a pair of byte-scaled weights**. The same
`+0xc`/`+0x10` pair is the *object* chain offsets, which is why the printed types are misleading; the
weights are the only values in the draw path read with a `/256` shift. Where those two words are
filled for a frame is not visible in the pseudocode corpus — see
[Needs live tracing](#needs-live-tracing).

**Confirmed.** `FUN_100137d0` walks the two keyframes' point lists **in lockstep**
(`FUN_1000b840` on A and B once per point, `functions/0x100137d0.c:112`-`:124`), redirects control
points into `param_7`'s slot table (`:110`, `:299`, `:308`, `:317`), and writes the interpolated
points into the caller's 16-short buffer (`:324`-`:331`). `FUN_10017040` refuses to interpolate when
only one of the two objects has a style: it calls `FUN_100137d0` only when both `H_A+0x1a` and
`H_B+0x1a` are non-null (`functions/0x10017040.c:31`-`:43`), and seeds the caller's bounds with
`0x7fff/0x7fff/0x8001/0x8001` so an empty result means "no bounds" (`:36`-`:39`).

### 5.7 The blit

**Confirmed.** `FUN_100114d0` picks the destination surface — `renderer+0x128` or `renderer+0x1d0`
when `doc+0x19b`/`doc+0x12b3`/`doc+0x12b4` allow the old surface to be kept — and calls
`FUN_100269d0(surface, rect, key, alpha, obj, 16, matrix)`
(`functions/0x100114d0.c:36`-`:52`). `FUN_100269d0` then:

* `alpha == 255` → `FUN_100265d0(surface, rect, key, obj+0x128, obj+0x12c)` — a colour-keyed blit
  (`functions/0x100269d0.c:50`-`:72`);
* `0 < alpha < 255` → a full path: a 16.16 source rect from `doc+0x1d0…0x1e0` with its inverse
  (`:101`-`:124`), a `FUN_10028450` probe (`:140`), and a per-plane alpha ramp through
  `FUN_10027190`/`FUN_100286e0` (`:201`-`:205`);
* `alpha == 0` → nothing is drawn (`:80`-`:92`).
* `FUN_10027190` is the plane blend: `*(int *)(plane+0x24)` is scaled by `255` or by the runtime
  `alpha` and shifted back 8 (`functions/0x10027190.c:23`-`:38`).
* `FUN_100265d0`'s colour key is `doc+0x212` (`functions/0x100265d0.c:83`) and the blitter's real
  extent limit is `FUN_100264d0(..., 640, 480, ...)` (`functions/0x100265d0.c:33`).

---

## 6. Where the `'A'` angles are

**Confirmed.** The three angles of record `'A'` (kind `0x0e`) are decoded **at load time** into three
radian doubles at `S+0x06`, `S+0x10`, `S+0x1a` of the kind-14 struct, with the level-dependent unit
constants `2.1305288720024957e-06` (degrees × 8192) and `4.363323129861111e-06` (degrees × 4000), and
the four control points are derived from them, rounded and clamped to ±32000
(`functions/0x10004670.c`, full table in
[records-objects.md](records-objects.md#record-a-0x41--three-angle-animation-object)).

**Confirmed, corpus-wide.** The literal `0x2710` (4000) and the literal `4000` appear in **no**
decompiled function as a multiplier — `grep 0x2710` over all 942 files returns nothing, and the only
`4000` occurrences are an unrelated `4000` clamp in `FUN_10006110`
(`functions/0x10006110.c:432`, `:436`). The angle→pixel transform is therefore **not in the recovered
pseudocode**; what the draw path consumes is the *already-transformed* control points.

---

## 7. Open ambiguities in the offset model

Two offset families are genuinely ambiguous in the pseudocode and are called out rather than resolved:

1. `H+0x21` / `S+0x21`. `FUN_100050a0.c:302`, `:359`, `:415`, `:667` treat it as a **short**
   (source `struct+0x21`, destination `S+0x21`), while `FUN_10011cd0.c:78` (`& 0xff00`) and
   `:226` (`*(int *) … = *(int *)`) treat it as a **dword** on the object header. Both readings are
   consistent with a *two-word* field: a per-keyframe id in the high word and a chain id in the low
   word. Untested.
2. The `renderer` block's `+0x20`/`+0x30`/`+0x40` floats written by `FUN_1000feb0` versus the `+0x11c`
   float read by `FUN_10015e10.c:141` and `FUN_100162b0.c:95`. The first is a *fit* scale, the second
   a *per-frame* scale; which one the pixel blit actually uses is not visible without a trace.

---

## 8. Needs live tracing

1. **The `SetTimer` callback body, `0x100228d2-0x10022970`.** Ghidra never recovered the containing
   function, so the *order* of `FUN_10002ee0` vs `FUN_10004d50`/`FUN_10006110` per tick, and the
   source of the `page` argument, are unconfirmed. A disassembler pass over that range (the `rea`
   MCP server) should settle it.
2. **The interpolation weight pair.** Where `ctx+0xc` and `ctx+0x10` (the `/256` weights read by
   `FUN_1000b300.c:40`) are filled for each frame, and how `doc+0x12a4` (the page duration written at
   `functions/0x10006110.c:748`/`:754`, read back at `functions/0x1000ea60.c:27`) turns into them.
   This is the one number needed to reproduce *when* a frame is drawn; nothing in the draw path
   writes it.
3. **`renderer+0x122`** — the alpha byte `FUN_100114d0.c:52` hands to the blitter. It was 255 in the
   single traced run; the question "do objects with non-opaque alpha *ever* reach the alpha blit?"
   hinges entirely on it.
4. **The 56-byte table at `doc+0x11a0`** — the semantics of `*(short *)(rec + 0x18)`,
   `*(float *)(rec + 0x1c)` and `*(short *)(rec + 0x20)` for kind-4 objects (§3.5), and the meaning
   of the `doc+0x128 + 2·slot` frame comparison.
5. **The `& 0xe0` / `& 7` colour-default flags** (`S+0x04` for kind 2, `S+0x0b` for kind 3) — which
   record writes them, and whether they are per-object or per-style-record. The evaluator's two
   duplications are confirmed; the *producers* were not found by a corpus search for `+ 0x04) |=` /
   `+ 0xb) |=` style writes.
6. **The pen style bucket boundaries.** The division `(b * -5 + 0x57b) / 0xff` is confirmed; the
   exact `b` ranges per `PS_*` are my arithmetic and should be checked against a live `GetPen` or a
   crafted `'X'` sweep.
7. **The render-mode word** `*(int *)(S + 0x19)` — it is read as an unaligned dword, while
   `FUN_10013dc0.c:75` reads the same modes from an aligned dword in its own 113-byte copy, and
   `FUN_100090e0.c:30` reads them from byte 0xa0 of the draw item. Whether one 16-bit mode field is
   replicated into all three places, or three distinct fields share a bit layout, needs a trace.
8. **`H+0x22` (the bevy byte) and `H+0x25`/`H+0x26` (the group byte/record)** — the grouping rule at
   `functions/0x100050a0.c:742`-`:778` is confirmed in form, but the record that `FUN_10003a00`
   allocates and everything that later consumes `H+0x26` (other than the shape-copy at
   `functions/0x10017d70.c:116`) is unresolved.
