# Sharp EVA records and the objects they build

Status: **byte layouts confirmed from the decompiled builders**; a few derived
values (marked *unresolved*) are modelled but not pinned down.

Ground truth: `npeva32.dll` Ver 2.81, Ghidra pseudocode under
`research/ghidra/decompiled/`. Record framing, the length table, byte order and
the version gate are covered in [docs/format/framing.md](format/framing.md) and
are **not** re-derived here.

Every claim cites the pseudocode that establishes it, as
`functions/0x<address>.c:<line>` relative to `research/ghidra/decompiled/`.

## Notation

* `payload[N]` = byte `N` of the record payload, i.e. `doc + 0x81a + N`
  (`functions/0x10006110.c:110`). `attr` = the record's attribute byte.
* `b16` / `b32` = big-endian 16-/32-bit integer
  (`functions/0x100043a0.c:16`, `functions/0x100043c0.c:16`); both are read into
  signed fields where the receiver uses them as signed.
* `S+n` = offset `n` inside the object's *struct* (the block at
  `header+0x1a`); `H+n` = offset inside the 0x2e-byte object *header*.
  The allocation splits these two apart: `functions/0x1000e8a0.c:21,57-61`.
* Every object created by a record is linked in twice. The dispatcher prepends
  it to the per-type list (`doc+0xe8f/0xe93/0xe9b/0xea3/0xea7/0xeab`) through
  `H+0x1e`, and `FUN_10003b50` counts `position` objects along that same type
  list and splices the new object in behind it via `H+0x08`/`H+0x0c`
  (`functions/0x10003b50.c:24-37`). Positions are **1-based**; position 0, or a
  position past the end, leaves the object unspliced — it still exists and still
  joins the type list (`functions/0x10003b50.c:24,34`). Both the index read from
  the payload and the `attr` byte serve as that position, depending on the
  record. The `'L'`-after-`'A'` continuation is the one object that skips the
  positional insert entirely.
* Point arrays are always `struct { b16 x; b16 y; u8 flag; }`, stride 5:
  `functions/0x10004480.c:20-31` fills `x`,`y` and leaves `flag` alone, and
  `functions/0x1000b840.c` returns `base + 5*i` for each kind that has points.
* Coordinates are 1/16-pixel units, clamped to ±32000.
* `L` = the format level at `doc+0x16c`.

---

## Scope

Covered here: `'A'`, `'L'`, `'T'`, `'Q'`, `'R'`, `'F'`, `'s'`, `'U'`, `'u'`,
`'C'`, `'E'`, `'r'` (the record builders), plus the attribute and style records
`'X'`, `'$'`, `'K'`, `'J'`, `'H'`, `'a'`, `'c'`, `'d'`, `'e'`, `'f'`, `'o'`,
`'t'`, `'w'`, `'q'`, `'i'`, `'y'`, `'z'` that write into the objects they create.

Not covered: `'!'` (0x21, retargets `H+0x2a`), `'B'` (0x42), `'D'` (0x44,
commands), `'G'` (0x47), `'I'`, `'O'`, `'P'`, `'S'`, `'V'`, `'Z'` (0x5a: when
`payload[0] == 1`, `payload[1..3]` is copied to `+0x122…+0x124` of the plug-in
context, `functions/0x10006110.c:872-879`), `'b'` (embedded resource), `'@'`
(0x40), `'v'` (0x76). `'V'`, `'I'`, `'P'`, `'O'` and `'b'` are in
[docs/format/framing.md](format/framing.md). `'g'` (0x67) and `'l'` (0x6c)
reach no case at all and are dropped by the `default:` branch
(`functions/0x10006110.c:177-180`).

---

## Record 'A' (0x41) — three-angle animation object

Builder `FUN_10004670`, called with `attr` as the payload length
(`functions/0x10006110.c:273-286`). Creates kind `0x0e`. `LENGTH = attr` = 33
in every observed file.

| offset | width | field | meaning |
|---|---|---|---|
| 0 | 2 | b16 | list position of the new object (1-based) |
| 2 | 1 | `n` | point count; struct size = `n*5 + 0x71` |
| 3 | 2 | b16 | subfile id, looked up in the `'O'` list — see constraints |
| 5 | 1 | byte | → `S+0x5b` |
| 6 | 1 | byte | → `S+0x5a` |
| 7 | 2 | b16 | → `S+0x22` |
| 9 | 2 | b16 | → `S+0x24` |
| 0x0b | 2 | b16 | origin x → `S+0x00` |
| 0x0d | 2 | b16 | origin y → `S+0x02` |
| 0x0f | 2 | b16 | → `S+0x04` |
| 0x11 | 2 | b16 | → `S+0x0e` |
| 0x13 | 2 | b16 | → `S+0x18` |
| 0x15 | 4 | b32 | angle 0 → double at `S+0x06` |
| 0x19 | 4 | b32 | angle 1 → double at `S+0x10` |
| 0x1d | 4 | b32 | angle 2 → double at `S+0x1a` |

Evidence: `functions/0x10004670.c:45-47` (size from `payload[2]`), `:53-54`,
`:63-66` (`payload[5]`,`[6]` → `S+0x5b`,`S+0x5a`; `payload[7]` → `S+0x22`),
`:67-76` (`payload[9]`,`0xb`,`0xd`,`0xf`,`0x11`,`0x13`), `:77-79` (three
angles), `functions/0x10006110.c:274` (position from `payload[0]`).

Derived constraints:

* Angle unit depends on the level: `L < 0x91` multiplies the b32 by
  `2.1305288720024957e-06` = `(π/180)/8192` (1/8192 degree); `L >= 0x91` uses
  `4.363323129861111e-06` = `2π/1440000` (0.00025 degree, 1 440 000 units per
  turn). Evidence: `functions/0x100043f0.c:17-21`. Cross-check: the `'A'` at
  offset 8528 of `research/samples/M1O47NPI.eva` (level 0x0101) carries
  `00 05 7e 40` = 360 000 → 90°.
* The four control points at `S+0x5d`, `S+0x62`, `S+0x67`, `S+0x6c` are not on
  disk; they are computed from the origin and the three angles
  (`cos`/`sin` of the angles taken pairwise-summed), each clamped to ±32000.
  Evidence: `functions/0x1000f420.c:33-111` (called from
  `functions/0x10004670.c:169`), point bases from
  `functions/0x1000b840.c:77-80`. The exact sign pattern is *unresolved*
  (Ghidra mis-orders the `__ftol`/`extraout_ST1` pairs).
* At `L < 0x92` a pre-pass runs first: `functions/0x10004670.c:80-168` builds a
  scratch copy plus six clamped shorts and calls `functions/0x10010990.c:33-47`,
  which re-reads `S+0/+2` and, when a computed value is ≥ 0x10, replaces the
  stored pair with `atan2` results. Its effect on the saved bytes is
  *unresolved*.
* `payload[3]` is compared against every `'O'` entry id (`entry+0x14` minus
  `doc+0x12a8`, the running id counter of
  `functions/0x10006110.c:735-736`); the found pointer is never used.
  Evidence: `functions/0x10004670.c:55-62` — dead lookup, meaning unknown.
* Allocation failure returns `-1`; the dispatcher then destroys the object
  (`functions/0x10006110.c:281-291`).
* `'L'` immediately after `'A'` extends this object instead of creating a
  polyline — see record `'L'`.

## Record 'L' (0x4c) — vector object (polyline / bézier gon)

Builder `FUN_100088e0`; `LENGTH = attr*4 + 2`, `attr` = point count `n`
(`functions/0x10006110.c:97-99,631-646`). Creates kind `2`.

| offset | width | field | meaning |
|---|---|---|---|
| 0 | 2 | b16 | list position (1-based) in the vector list |
| 2 + 4i | 2 | b16 | point *i* x |
| 4 + 4i | 2 | b16 | point *i* y |

Evidence: `functions/0x100088e0.c:20` (`n*5 + 0x2a`), `:26` (`S+0 = n`),
`:28` (points into `S+0x2a`, stride 5, flags left 0),
`functions/0x10006110.c:632-635` (position from `payload[0]`).

Derived constraints and side effects:

* `S+0x25` is forced to 0 (the last byte of the `'X'` style block):
  `functions/0x100088e0.c:27`.
* The header rect is seeded open (`H+0=H+2=0x7fff`, `H+4=H+6=-0x7fff`) and then
  extended with every point, so `H+4/H+6` are `max(x,y)+1`, clamped ±32000:
  `functions/0x100088e0.c:29-41` with `functions/0x1000c890.c:21-51`.
  Iteration runs from the last point backwards; irrelevant to the result.
* Style: `FUN_10008730` looks for the nearest same-kind predecessor through the
  `H+0x0c` chain (`functions/0x10003d60.c:18-34`); if that finds nothing it
  scans forward through the type list for the first object of the same kind
  (`functions/0x10008730.c:51-56`). If *that* also finds nothing the defaults
  `S+2 = 0x0040`, `S+4 = 0`, `S+5 = 0` are written; otherwise the predecessor's
  style is copied (`functions/0x10008730.c:57-69` via
  `functions/0x10003df0.c:24-49`).
* `attr = 0` produces a valid 0x2a-byte struct with no points and an empty rect
  (`functions/0x100088e0.c:34`, the `-1 < sVar2` guard).
* **Continuation form.** If the most recently created object (`doc+0xeb3`) has
  kind `0x0e`, `'L'` does not build a polyline: it appends `S+0x5c + 1` point
  pairs from `payload[2]` into the *'A' object's* struct starting at `S+0x6c`
  (overwriting its control point 3), then allocates a kind `0x11` object whose
  `H+0x2a` points at that 'A' object and prepends it to the vector list
  (`functions/0x10006110.c:633-665`, `:651-652`). This branch never calls
  `FUN_10003b50`, so `payload[0]` is ignored and no positional insert happens
  (`functions/0x10006110.c:654-663`). Those `n+1` points occupy
  `S+0x6c … S+0x70+5n`, exactly up to the last byte of the struct's `5n + 0x71`
  bytes (`functions/0x10004670.c:47`), so the only on-disk requirement is
  `attr >= n + 1` — the record must really carry the `4n + 4` bytes it is asked
  to read.

## Record 'T' (0x54) — text object

Builder `FUN_10004290`, `LENGTH = attr` (`functions/0x10006110.c:832-845`).
Creates kind `3` (struct size 0x55, `functions/0x10004290.c:28`).

| offset | width | field | meaning |
|---|---|---|---|
| 0 | 2 | b16 | list position (1-based) in the text list |
| 2 | 2 | b16 | corner 1 x |
| 4 | 2 | b16 | corner 1 y |
| 6 | 2 | b16 | corner 2 x |
| 8 | 2 | b16 | corner 2 y |
| 10 | attr-10 | bytes | name, NUL-terminated or truncated |

Evidence: `functions/0x10004290.c:32` (two b16 pairs from `payload[2]`),
`:33` (rect), `:34-54` (name scan and clamp), `:57-74` (string copy),
`functions/0x10006110.c:833-834` (position from `payload[0]`).

Derived constraints:

* Name length = `min(strlen, attr - 10)`; the builder NUL-terminates its copy,
  and the record itself need not contain a NUL
  (`functions/0x10004290.c:36,44-54,74`). Sample: `T attr=0x0c … 81 9a` at
  offset 6333 of `M1O47NPI.eva` has a 2-byte name with no terminator.
* The name lands at `S+0x51` (not `S+0xe`, which `'J'` uses)
  (`functions/0x10004290.c:62`); its length is written twice, as byte `S+8` and
  byte `S+9`, so the u16 at `S+8` reads `len | len<<8`
  (`functions/0x10004290.c:55-56`).
* `H+0..7` is *not* set from the corners; the normalized rect of the two
  corners goes into the struct at `S+0..7` (`min x, min y, max x, max y`,
  `functions/0x1000c5c0.c:16-36`).
* A fresh kind-3 object with no same-kind predecessor gets `S+0xd = 0x80`
  (`functions/0x10008730.c:71-75`).

## Record 'Q' (0x51) — boxed point list

Builder `FUN_10007d30`, `LENGTH = attr`, `n = (attr - 2) >> 2` points
(`functions/0x10006110.c:758-771`, `functions/0x10007d30.c:42-47`). Creates
kind `7` (struct size `n*5 + 2`).

| offset | width | field | meaning |
|---|---|---|---|
| 0 | 2 | b16 | list position (1-based) in the `'Q'` list |
| 2 | 2 | b16 | `x0` |
| 4 | 2 | b16 | `y0` |
| 6 | 2 | b16 | `x1` |
| 8 | 2 | b16 | `y1` |
| 10 + 4i | 2 | b16 | interior point *i* x (`i = 0 … n-3`) |
| 12 + 4i | 2 | b16 | interior point *i* y |

Evidence: `functions/0x10007d30.c:51-54` (two pairs from `payload[2]`, then
`n-2` pairs from `payload[10]`), `:55-56,59,61` (corner placement), `:266-268`
(`S+0 = n`, kind 7), `:269-277` (interior flags).

Derived constraints:

* `(x0,y0)` and `(x1,y1)` are a **diagonal**, not two consecutive vertices:
  point 0 = (`x0`, `y1`) and point `n-1` = (`x1'`, `y0'`) where
  `x1' = max(x1, clamp(x0 + 1024))` and `y0' = min(clamp(y1 - 1024), y0)`.
  So the box must be at least 1024 units (64 px) wide and tall, and is grown if
  not. Evidence: `functions/0x10007d30.c:58-107` (the two clamps and the
  `CONCAT22` store), `:106` (the "did a clamp bite?" test).
* If either clamp bites, every interior point is linearly rescaled from the
  original span onto the corrected one, in x and y independently, each result
  clamped ±32000: `functions/0x10007d30.c:108-262` (`(p - base) * out / in + base`,
  with the divisor forced to ≥ 1, `:130-131`).
* `n < 2` (i.e. `attr < 10`) is a hard error: the builder returns `-1` and the
  dispatcher destroys the object (`functions/0x10007d30.c:43-45`,
  `functions/0x10006110.c:765-766`). Note the division `>> 2` truncates, so
  `attr` values 10…13 all mean `n = 2`.
* Flag byte = 1 for points `1 … n-2`; points 0 and `n-1` keep flag 0
  (`functions/0x10007d30.c:269-277`, first flag at `S+0xb`, stride 5).
* Sample cross-check: `Q attr=0x0e … f5 6f 10 2d fd 6e 18 2c fc 27 18 29`
  (offset 7567 of `M1O47NPI.eva`) → `n = 3`, `x0=-2705, y0=4141, x1=-578,
  y1=6188`; neither clamp bites (`x0+1024 < x1`, `y1-1024 > y0`), so
  point 0 = (-2705, 6188), point 1 = (-985, 6185) with flag 1, point 2 =
  (-578, 4141).

## Record 'R' (0x52) — translated copy of a vector object

Builder `FUN_100040d0`, `LENGTH = 5` (`functions/0x10006110.c:103-105,773-789`).
Creates kind `2`.

| offset | width | field | meaning |
|---|---|---|---|
| 0 | 1 | index | source object number, when `L >= 2` |
| 1 | 2 | b16 | new point 0 x |
| 3 | 2 | b16 | new point 0 y |

Evidence: `functions/0x100040d0.c:68` (one b16 pair from `payload[1]` into the
new `S+0x2a`), `functions/0x10006110.c:774-785` (`L < 2` uses `attr` for both
the list position and the source number; `L >= 2` uses `attr` as position and
`payload[0]` as source number).

Derived constraints:

* Source numbering is 1-based over the vector list's `+0x1e` chain
  (`functions/0x100040d0.c:28-42`); the source must be kind `2` with a non-NULL
  struct, else `-1` (`:43-51`).
* Translation `dx,dy = new point0 − source point0`
  (`functions/0x100040d0.c:69-70`); it is added to points `1…n-1` (whose flag
  byte is copied verbatim, `functions/0x100040d0.c:76-79`), to all four control
  points (`S+6/8`, `S+0xb/0xd`, `S+0x10/0x12`, `S+0x15/0x17`) and to all four
  header rect entries (`functions/0x100040d0.c:85-100`). The bulk copy covers
  `S+0x00…S+0x2c` — the 0x2a-byte style header plus point 0's `x,y` — and
  point 0's flag byte at `S+0x2e`, all untranslated; point 0's `x,y` are then
  overwritten from `payload[1]` and `payload[3]`
  (`functions/0x100040d0.c:59-68`).
* No clamping to ±32000 happens here — `dx`/`dy` may carry a coordinate past
  the range other builders enforce.

## Record 'F' (0x46) and 's' (0x73) — copy of a vector object

Builder `FUN_10004020`, `'F'` `LENGTH = 2` (`functions/0x10006110.c:92-96`),
`'s'` `LENGTH = 0` (one-byte record, `functions/0x10006110.c:74,160-161`).
Creates kind `2`.

| record | offset | width | field | meaning |
|---|---|---|---|---|
| `'F'` | 0 | 2 | b16 | source object number (1-based) |
| `'s'` | — | — | attr | source object number *and* list position |

Evidence: `functions/0x10006110.c:343-351` (`'F'`: position = `attr`, source =
b16 from `payload[0]`), `:987-993` (`'s'`: `attr` for both),
`functions/0x10004020.c:26-38` (1-based walk of `doc+0xe9b`).

Derived constraints: the whole struct is copied byte-for-byte — coordinates,
control points and the style block alike — and the header's 8-byte rect is
copied too (`functions/0x10004020.c:49-69`). Source must be kind `2` with a
struct, else `-1` (`functions/0x10004020.c:40-48`).

## Record 'U' (0x55) and 'u' (0x75) — copy of a text object

Builder `FUN_10003e60`, `'U'` `LENGTH = 2`, `'u'` one-byte
(`functions/0x10006110.c:92-96,847-861,1036-1048`). Creates kind `3`.

| record | offset | width | field | meaning |
|---|---|---|---|---|
| `'U'` | 0 | 2 | b16 | source object number (1-based) |
| `'u'` | — | — | attr | source object number *and* list position |

Evidence: `functions/0x10003e60.c:24-36` (walk of `doc+0xe93`),
`functions/0x10006110.c:853-855` (`'U'` source from `payload[0]`).

Derived constraints: the source numbering walks the text list's `H+0x1e` chain,
1-based (`functions/0x10003e60.c:24-37`). The source must be kind `3`, have a
struct, **and** have a non-NULL name at `S+0x51` — a text object without a name
cannot be copied (`functions/0x10003e60.c:38-49`). The 0x55-byte struct is
copied whole and then the three pointer slots are zeroed
(`functions/0x1000cfe0.c:19-28`), after which all three strings (`S+0x51`,
`S+0x4d`, `S+0x0e`) are freshly duplicated (`functions/0x10003e60.c:50-67`). In
the header only the **bounding rect** `H+0…H+7` is taken from the source —
`functions/0x10003e60.c:55-59` is `*param_3` and `param_3[1]` of an
`undefined4 *`, which are the rect's two words — while the chain links at
`H+0x08`/`H+0x0c` keep whatever the splice wrote. The vector copy does the same
thing (`functions/0x10004020.c:62,68-69`), so a copy of a box is a box at the
same place, which is what makes `'R`' the record that moves one.

## Record 'C' (0x43) and 'E' (0x45) — per-point flag bitmap

Builder `FUN_10003f40`, `LENGTH = attr`, mask 1 for `'C'` and 2 for `'E'`
(`functions/0x10006110.c:319-322,338-341`). Modifies the current object in
place; it creates nothing.

| offset | width | field | meaning |
|---|---|---|---|
| 0 | attr | bitmap | bit *k*, MSB-first: 1 → set the flag bit, 0 → clear it |

Evidence: `functions/0x10003f40.c:34-56` (`uVar2 = 0x80`, tested against
`*param_1`, shifted right, `param_1++` after 8 bits).

Derived constraints:

* `attr = 0` (empty payload) means "all points": the flag bit is *cleared* on
  every point, with no bitmap read and no kind-dependent skipping
  (`functions/0x10003f40.c:22-32`).
* With a bitmap, the first three points are exempt depending on kind: for kind
  `7` point 0, for kind `0x0e` points 0, 1 and 2; the exempt points consume no
  bit, so bit 0 still belongs to the first drawable point
  (`functions/0x10003f40.c:40-43`).
* The flag byte is offset `+4` of each 5-byte point
  (`functions/0x10003f40.c:28,46,49` with `functions/0x1000b840.c:25,66,79`).
* Which points exist at all is `FUN_1000b840`'s business: for kind `2` it is the
  `count` vertices, plus the four control points as indices `count … count+3`
  when the shape byte selects them; for kind `3` it is *only* the four control
  points, indices 0…3, and only when `S+0x0b & 7` is 1…6
  (`functions/0x1000b840.c:22-62`).
* Target: the current object (`doc+0xeb7`), or — only when the current object
  is kind `0x11` and its `H+0x2a` target is kind `0x0e` — that target
  (`functions/0x10006110.c:320,339`; `functions/0x10003f40.c:20-21`).
* There is **no** check that the bitmap covers every point: with `attr` bytes
  the reader keeps walking past `payload[attr]` (into the record's own tail
  bytes) until either the point list ends or the payload buffer ends. A writer
  should supply `ceil(points/8)` bytes.

## Record 'r' (0x72) — copy style onto the newest vector object

Builders `FUN_10003da0` + `FUN_10003df0`, one-byte record
(`functions/0x10006110.c:982-985`).

| offset | width | field | meaning |
|---|---|---|---|
| — | — | attr | source object number (1-based) in the vector list |

Derived constraints: destination is always the *head* of the vector list, i.e.
the object created most recently
(`functions/0x10006110.c:983-984`). `attr <= 0` is an error
(`functions/0x10003da0.c:21-36`). Only style travels — the u16 at `S+2`, bytes
`S+4` and `S+5`, the 16-byte block `S+0x1a…S+0x29`, and each point's flag byte,
bounded by the *destination's* point count; no coordinate, no point count, no
rect (`functions/0x10003df0.c:24-49`). Both structs must exist
(`functions/0x10003df0.c:26`).

## Record 'X' (0x58) — style block

Handler `FUN_100044d0`, `LENGTH = 11`, applied to the current object
(`functions/0x10006110.c:869-871`).

| offset | width | field | meaning |
|---|---|---|---|
| (attribute byte) | 1 | byte | copied to block byte 0 |
| 0 | 11 | bytes | copied to block bytes 1…11 |

The 12-byte block is written at `S+0x1a` for kind `2` and `S+0x25` for kind
`3`; other kinds are left untouched
(`functions/0x100044d0.c:20-43`).

Derived constraints and version gates:

* For kind `2` the byte at `S+0x29` is always zeroed
  (`functions/0x100044d0.c:50-52`) — three bytes past the 12 bytes `'X'` writes,
  and the last byte of the 16-byte region `S+0x1a…S+0x29` that `'r'` copies.
  `'L'` separately zeroes `S+0x25`, i.e. block byte 11, at creation
  (`functions/0x100088e0.c:27`).
* `L < 0x101`: block byte 7 is overwritten with block byte 3, and for kind `3`
  block byte 11 is forced to 0 (`functions/0x100044d0.c:44-49`).
* The meaning of the 12 bytes is unknown: nothing in the record-reading path
  reads them back, they are only copied, patched by `'$'` and fixed up by the
  version gates above. Each byte's range is 0…255.
* Writer habit, **not** a format rule (measured over all 592 `'X'` records in
  `research/samples/`): block bytes 0…3 equal bytes 4…7 in 475 of them, bytes
  8, 9 and 10 are equal in 479, byte 11 is 0x00 or 0xff in 590, and the
  attribute byte equals `payload[0]` in only 396. A reader must not rely on any
  of it.

## Record '$' (0x24) — sub-command style patches

Inline handler, `LENGTH = attr`, applied to the current object
(`functions/0x10006110.c:189-252`). `payload[0]` selects the sub-command.

| payload[0] | kind | layout | writes |
|---|---|---|---|
| 2 | 2 | `payload[1]`, `payload[3]` | `S+0x25`, `S+0x29` |
| 3 | 2 | `payload[1]`, `payload[3]` | `S+0x1d`, `S+0x21` |
| 4 | 2 | b16 `payload[1]`, b16 `payload[3]` | `S+0xb`, `S+0xd` (control point 1) |
| 0 | 3 | `payload[1..4]` (4 bytes) | `S+0x31…S+0x34` |
| 1 | 3 | `payload[1..4]` (4 bytes) | `S+0x35…S+0x38` |
| 3 | 3 | `payload[1]`, `payload[3]` | `S+0x28`, `S+0x2c` |
| 4 | 3 | b16 `payload[1]`, b16 `payload[3]` | `S+0x3e`, `S+0x40` (control point 1) |
| 5 | 6 | `payload[1]` | `S+0x11`, only when `S+0xc == 0` |

Evidence: `functions/0x10006110.c:197-210` (kind 2), `:223-251` (kind 3),
`:214-218` (kind 6). Sub-commands 6…255 do nothing; the field meanings are
unknown (byte ranges 0…255, b16 ranges per big-endian read).

## Record 'K' (0x4b) — control points

Inline handler, `LENGTH = attr`, current object only
(`functions/0x10006110.c:569-630`).

Kind `2` target:

| offset | width | field | meaning |
|---|---|---|---|
| 0 | 2 | b16 | control point 0 x → `S+6` |
| 2 | 2 | b16 | control point 0 y → `S+8` |
| 4 | 2 | b16 | control point 1 x → `S+0xb` |
| 6 | 2 | b16 | control point 1 y → `S+0xd` |
| 8 | 2 | b16 | control point 2 x → `S+0x10` (only when `attr >= 0xc`) |
| 10 | 2 | b16 | control point 2 y → `S+0x12` (only when `attr >= 0xc`) |
| 12 | 2 | b16 | control point 3 x → `S+0x15` (only when `attr > 0xf`) |
| 14 | 2 | b16 | control point 3 y → `S+0x17` (only when `attr > 0xf`) |

Evidence: `functions/0x10006110.c:573-576,587-596`.

Kind `3` target: the same eight fields at `S+0x39/0x3b`, `S+0x3e/0x40`,
`S+0x43/0x45`, `S+0x48/0x4a` (`functions/0x10006110.c:600-605,617-626`).

Derived constraint: when `attr < 0xc` control point 2 is *derived*, not read —
`cp2 = (cp0 + cp1 + 1) / 2` componentwise, and control point 3 plus its flag
are copied from control point 2 (`S+0x15…S+0x18 = S+0x10…S+0x13`,
`S+0x19 = S+0x14`) (`functions/0x10006110.c:577-585`). The kind-3 form is the
analogous copy at `S+0x43…S+0x4c` (`functions/0x10006110.c:607-615`), except
that its second average is written as `(S+0x40 + 1 + S+0x3b) / 2`, i.e. `cp1.x`
with `cp0.y` — probably Ghidra mixing up two `short` loads, but a writer that
must match byte-for-byte should treat `attr < 0xc` on a text object as
unresolved. Across the samples 204 `'K'` records have `attr = 0x10` and exactly
one has `attr = 0x08`, so the derived form is barely exercised. Sample:
`K attr=0x10 len=16` at offset 6464 of `M1O47NPI.eva` uses the full 16-byte form.

## Record 'J' (0x4a) — type byte and strings

Inline handler, `LENGTH = attr`, current object
(`functions/0x10006110.c:504-567`). Payload layout differs by target kind:

| target | offset | width | field | meaning |
|---|---|---|---|---|
| kind 3 | 0 | 1 | byte | → `S+0xd` (type byte; default 0x80). Written whether or not a string follows |
| kind 3 | 1 | attr-1 | bytes | name → `S+0x0e`; when `attr < 2` the old string is freed and the slot left NULL |
| kind `0x0e` | 0 | 1 | index 0…2 | selects slot `S+0x2e + 4*index`; any other index stores nothing |
| kind `0x0e` | 1 | attr-1 | bytes | string stored into that slot |

Evidence: `functions/0x10006110.c:507-522` (kind 3, `attr < 2`),
`:525-557` (kind 3, copy + free of the old string), `:558-565` (kind `0x0e`,
`index < 3` guard). Other kinds fall through doing nothing
(`functions/0x10006110.c:508,539,558`). The string is copied into a local buffer of
`attr-1` bytes and NUL-terminated before duplication
(`functions/0x10006110.c:526-538`). The value range of the type byte is
0…255, meaning unknown; sample `J attr=0x01 len=1 80` sets 0x80.

## Record 'H' (0x48) — text metrics

Inline handler, `LENGTH = attr`, **only when the current object is kind `3`**
(`functions/0x10006110.c:409-471`).

| offset | width | field | written to | clamp |
|---|---|---|---|---|
| 0 | 1 | byte | `S+0x0a` | none |
| 1 | 1 | byte | `S+0x0b` (shape byte) | none |
| 2 | 2 | b16 | `S+0x19` | 2 … 400 |
| 4 | 2 | b16 | `S+0x17` | 2 … 4000, only when `attr > 4` |
| 6 | 2 | b16 | `S+0x1d` | −100 … 2000, only when `attr > 6` |
| 8 | 2 | b16 | `S+0x1f` | −100 … 2000, only when `attr > 6` |
| 10 | 1 | byte | `S+0x1b` (u16) | only when `attr > 10` |
| 11 | 1 | byte | `S+0x0b` again | only when `attr > 12` |
| 12 | 1 | byte | `S+0x16` | only when `attr > 12` |

Evidence: `functions/0x10006110.c:413-466`. Note the two writers of `S+0x0b`:
a long `'H'` overwrites the shape byte that its own `payload[1]` set, and
`'d'` replaces its low three bits. Field meanings unknown (ranges as listed); samples at
offsets 6368 (`attr=0x0d`) and 6429 (`attr=0x06`) of `M1O47NPI.eva`.

## One-byte attribute records

These records carry no payload (`LENGTH = 0` in the length table of
[docs/format/framing.md](format/framing.md)), so `attr` *is* the value. Each one
patches the current object (`doc+0xeb7`) or, for `'q'`, `'i'`, `'y'`, `'z'`, its
header.

| tag | target | field | constraint | evidence |
|---|---|---|---|---|
| `a` | kind 3 | `S+0x14` byte | 0…255, unknown | `functions/0x10006110.c:890-892` |
| `c` | kind 3 | `S+0x09` byte | 0…255, unknown | `functions/0x10006110.c:893-895` |
| `e` | kind 3 | `S+0x12` byte | `attr == 0 → 0`; `attr >= 0xfa → 0xfa` | `functions/0x10006110.c:896-906` |
| `f` | kind 3 | `S+0x0c` byte | 0…255, unknown | `functions/0x10006110.c:907-909` |
| `o` | kind 3 | `S+0x15` byte | 0…255, unknown | `functions/0x10006110.c:910-912` |
| `d` | kind 2 | `S+0x05` = `attr`; for `attr` 6,7,8,9,10 the top three bits of `S+0x04` become 3,4,5,6,6 (low five bits kept) | `attr > 10` writes 0 to `S+0x05` and leaves `S+0x04` alone | `functions/0x10006110.c:915-941` |
| `d` | kind 3 | `S+0x13` = `attr`; for `attr` 6,7,8,9,10 the low three bits of `S+0x0b` become 3,4,5,6,6 (other bits kept) | same `attr > 10` rule | `functions/0x10006110.c:943-961` |
| `t` | kind 2 | `S+0x04` byte | `L >= 0x90`: `= attr` verbatim. `L < 0x90`: `(attr & 0xe)`, plus `0xe0` when bit 4 is clear or bit 0 is set | `functions/0x10006110.c:1002-1029` |
| `w` | kind 2 | `S+0x02` u16 | `= attr`; the samples use 0, 16, 48, 64, 96, 128, 160 | `functions/0x10006110.c:1031-1033` |
| `q` | header | `H+0x22` byte | `attr < 8` else 7 | `functions/0x10006110.c:971-980` |
| `i`, `y` | header | `H+0x25` byte | 0…255, unknown | `functions/0x10006110.c:965-969` |
| `z` | header | `H+0x24 = 1` | value ignored | `functions/0x10006110.c:1058-1061` |

`'a'`, `'c'`, `'e'`, `'f'`, `'o'` share one block that requires kind `3` and
does nothing otherwise (`functions/0x10006110.c:881-888`); `'d'` is a separate
block that accepts kind `2` or kind `3` and ignores every other kind
(`functions/0x10006110.c:915-963`); `'t'` and `'w'` require kind 2
(`functions/0x10006110.c:1004-1006`). `H+0x22` and `H+0x25` are inherited by
every newly created object from the object that was current before it
(`functions/0x10008730.c:29-47`), and `'d'`'s two shapes are the same code path
that the "previous object" style copy reuses
(`functions/0x10008730.c:68`).

`'#'` (0x23), `'N'`, `'Y'`, `'j'`, `'n'`, `'x'` are parsed and ignored
(`functions/0x10006110.c:182-188`); digits `0x30`–`0x39` clear the current
object (`functions/0x10006110.c:177-179`); `'P'` also clears it
(`functions/0x10006110.c:742-745`).

---

## Object kinds

### Object header (0x2e bytes)

Allocated zeroed for every object (`functions/0x1000e8a0.c:21`), with the struct
allocated separately and linked at `H+0x1a`
(`functions/0x1000e8a0.c:57-62`).

| offset | width | field | meaning |
|---|---|---|---|
| H+0x00 | 2 | b16-s | bounding rect min x; `FUN_1000c890` only ever *lowers* it, from a seed of 0x7fff |
| H+0x02 | 2 | b16-s | bounding rect min y, same |
| H+0x04 | 2 | b16-s | bounding rect max x, from a seed of −0x7fff; extended as `coord + 1`, clamped ±32000 (`functions/0x1000c890.c:21-51`) |
| H+0x06 | 2 | b16-s | bounding rect max y, same |

Only `'L'` actually computes this rect: it is the sole caller of
`FUN_1000c890` in the whole corpus (`functions/0x100088e0.c:38`). `'R'`
translates the four entries by `dx,dy` (`functions/0x100040d0.c:96-100`) and
`'F'`/`'s'` copy them verbatim (`functions/0x10004020.c:62,68-69`); `'T'`,
`'Q'`, `'A'` and `'U'`/`'u'` leave all four at the allocated 0.
| H+0x08 | 4 | ptr | sibling chain link, counterpart of `H+0x0c`: the positional insert writes `node+0x08 = new` and `new+0x0c = node`, where `node` is the object at that 1-based position of the type list, and touches nothing else in the chain (`functions/0x10003b50.c:24-37`) |
| H+0x0c | 4 | ptr | predecessor in that chain; the style an object inherits is the nearest predecessor of the same kind, stopping at a kind-5 boundary (`functions/0x10003d60.c:18-34`) |
| H+0x10 | 4 | ptr | parent / container (`functions/0x1000ea60.c:20-24`) |
| H+0x14 | 4 | ptr | next sibling in the parent's child chain, whose head sits at `parent+0x0c` (or `parent+0x10` for the second flag) (`functions/0x1000ea60.c:29,44-51,67-69`) |
| H+0x18 | 1 | kind | see the table below (`functions/0x1000e8a0.c:59,84`) |
| H+0x1a | 4 | ptr | struct (`count`/`n` prefixed or fixed size) |
| H+0x1e | 4 | ptr | next object of this type (`functions/0x10006110.c:643-644`) |
| H+0x22 | 1 | byte | inherited flag, clamped ≤ 7 by `'q'` |
| H+0x24 | 1 | byte | set to 1 by `'z'`, and by the builder when `L < 3` (`functions/0x10003b50.c:40`) |
| H+0x25 | 1 | byte | inherited flag, written by `'i'`/`'y'` |
| H+0x2a | 4 | ptr | self-pointer (`functions/0x1000e8a0.c:61`), retargeted by `'!'` to a sibling (`functions/0x10006110.c:163-175`) and by an `'L'`-after-`'A'` continuation to the `'A'` object (`functions/0x10006110.c:663`) |

Meanings of `H+0x22`, `H+0x24`, `H+0x25` are not established by the builders:
byte values 0…255, unknown.

### kind → struct

Sizes come from the allocator (`functions/0x1000e8a0.c`) and the destructor,
which is the authoritative size at release time
(`functions/0x1000f7c0.c`). Point accessors:
`functions/0x1000b840.c`.

| kind | created by | struct size | shape |
|---|---|---|---|
| 0x00 | `FUN_10003b50` placeholder | none | raw header only (`functions/0x1000e8a0.c:27-29`) |
| 0x02 | `'L'`, `'R'`, `'F'`, `'s'` | `count*5 + 0x2a` | vector object |
| 0x03 | `'T'`, `'U'`, `'u'` | 0x55 | text object |
| 0x05 | `'G'` | 9 | list placeholder (`functions/0x10006110.c:396-402`) |
| 0x06 | out of scope | 0x16 | refcount at `S+0`, shared block pointer at `S+8` (`functions/0x1000f7c0.c:98-106`) |
| 0x07 | `'Q'` | `count*5 + 2` | boxed point list |
| 0x09 | out of scope | 0x23 | strings at `S+9`, `S+0xd`; a type u16 at `S+8` of 4 or 6 means "no strings" (`functions/0x1000f7c0.c:112-145`) |
| 0x0c | out of scope | 10 | two points at `S+0` and `S+5` (`functions/0x1000b840.c:69-76`) |
| 0x0e | `'A'` | `byte(S+0x5c)*5 + 0x71` | three-angle animation object |
| 0x0f | `'@'` | 6 | id holder: b16 at `S+0` from `payload[2]`, inserted at the b16 `payload[0]` (`functions/0x10006110.c:253-271`) |
| 0x10 | (not a record) | none | allocated with kind byte overwritten to 5 (`functions/0x1000e8a0.c:75-80`) |
| 0x11 | `'L'` after `'A'` | none | continuation object; `H+0x2a` → the `'A'` object |
| 0x12 | out of scope | external | points come from `FUN_100219e0` (`functions/0x1000b840.c:82-84`) |
| 0x13 | out of scope | external | destructor and point access both go through a function pointer at `H+0` (`functions/0x1000f7c0.c:199-216`, `functions/0x1000b840.c:85-87`) |

Kind `0x02` — vector object (`functions/0x100088e0.c`,
`functions/0x1000b840.c:22-47`):

| offset | width | field | meaning |
|---|---|---|---|
| S+0x00 | 2 | b16 | point count |
| S+0x02 | 2 | u16 | style word, default 0x0040 (`functions/0x10008730.c:61`), written by `'w'` |
| S+0x04 | 1 | byte | shape byte: bits 5–7 select the control points; `& 0xec` ∈ {0x20,0x40,0x60,0x80,0xa0,0xc0} means shape 1…6 and adds points `count … count+3` to the point view; written by `'t'`, and `'d'` replaces bits 5–7 with 3,4,5,6 or 6 |
| S+0x05 | 1 | byte | written by `'d'` (0 when `attr > 10`) |
| S+0x06 | 5 | point | control point 0 (x, y, flag at `S+0x0a`) |
| S+0x0b | 5 | point | control point 1 (flag at `S+0x0f`) |
| S+0x10 | 5 | point | control point 2 (flag at `S+0x14`) |
| S+0x15 | 5 | point | control point 3 (flag at `S+0x19`) |
| S+0x1a | 16 | block | style region: the 12 `'X'` bytes at `S+0x1a…S+0x25`, then `S+0x29` forced 0; `'$'` 2 patches `S+0x25`/`S+0x29`, `'$'` 3 patches `S+0x1d`/`S+0x21`, `'$'` 4 rewrites control point 1; `'r'` copies the whole region |
| S+0x2a | 5·count | points | vertices, x, y, flag; `'$'`/`'C'`/`'E'`/`'r'` touch flags |

Kind `0x03` — text object (`functions/0x10004290.c`,
`functions/0x1000b840.c:48-63`, `functions/0x1000f7c0.c:45-91`):

| offset | width | field | meaning |
|---|---|---|---|
| S+0x00 | 8 | rect | normalized min x, min y, max x, max y from `'T'`'s two corners |
| S+0x08 | 2 | u16 | name length (both bytes written with the same value by `'T'`) |
| S+0x0a | 1 | byte | from `'H'` `payload[0]` |
| S+0x0b | 1 | byte | shape byte: `& 7` in 1…6 exposes the four control points; `'H'` writes it whole, `'d'` replaces its low three bits with 3…6 |
| S+0x0c | 1 | byte | from `'f'` |
| S+0x0d | 1 | byte | type byte, default 0x80 (`functions/0x10008730.c:73`), from `'J'` |
| S+0x0e | 4 | ptr | name string (`'J'`; freed and re-set on inherit) |
| S+0x12 | 1 | byte | from `'e'`, clamped 0…0xfa |
| S+0x13 | 1 | byte | from `'d'` |
| S+0x14 | 1 | byte | from `'a'` |
| S+0x15 | 1 | byte | from `'o'` |
| S+0x16 | 1 | byte | from `'H'` when `attr > 12` |
| S+0x17 | 2 | b16-s | from `'H'` `payload[4]`, clamped 2…4000 |
| S+0x19 | 2 | b16-s | from `'H'` `payload[2]`, clamped 2…400 |
| S+0x1b | 2 | u16 | from `'H'` `payload[10]` when `attr > 10` |
| S+0x1d | 2 | b16-s | from `'H'` `payload[6]`, clamped −100…2000 |
| S+0x1f | 2 | b16-s | from `'H'` `payload[8]`, clamped −100…2000 |
| S+0x25 | 12 | block | `'X'` block (bytes `S+0x25…S+0x30`); `'$'` 3 writes `S+0x28`/`S+0x2c`, i.e. block bytes 3 and 7 |
| S+0x31 | 4 | bytes | `'$'` sub-command 0 (meanings unknown, 0…255 each) |
| S+0x35 | 4 | bytes | `'$'` sub-command 1 (meanings unknown, 0…255 each) |
| S+0x39 | 5 | point | control point 0 (flag `S+0x3d`) |
| S+0x3e | 5 | point | control point 1 (flag `S+0x42`) |
| S+0x43 | 5 | point | control point 2 (flag `S+0x47`) |
| S+0x48 | 5 | point | control point 3 (flag `S+0x4c`) |
| S+0x4d | 4 | ptr | string slot (freed at teardown; `'U'`/`'u'` duplicate it) |
| S+0x51 | 4 | ptr | name from `'T'`; must be non-NULL for `'U'`/`'u'` |

Kind `0x07` — `'Q'` point list (`functions/0x10007d30.c`): `S+0` count, points
at `S+2` (stride 5), interior flags = 1.

Kind `0x0e` — `'A'` object (`functions/0x10004670.c`,
`functions/0x1000b840.c:77-81`, `functions/0x1000f7c0.c:149-195`):

| offset | width | field | meaning |
|---|---|---|---|
| S+0x00 | 2 | b16 | origin x (`'A'` `payload[0x0b]`) |
| S+0x02 | 2 | b16 | origin y (`payload[0x0d]`) |
| S+0x04 | 2 | b16 | `payload[0x0f]`, unknown |
| S+0x06 | 8 | double | angle 0 in radians, from `payload[0x15]` |
| S+0x0e | 2 | b16 | `payload[0x11]`, unknown |
| S+0x10 | 8 | double | angle 1, from `payload[0x19]` |
| S+0x18 | 2 | b16 | `payload[0x13]`, unknown |
| S+0x1a | 8 | double | angle 2, from `payload[0x1d]` |
| S+0x22 | 2 | b16 | `payload[7]`, unknown |
| S+0x24 | 2 | b16 | `payload[9]`, unknown |
| S+0x2e | 4 | ptr | string slot 0 (`'J'` index 0) |
| S+0x32 | 4 | ptr | string slot 1 |
| S+0x36 | 4 | ptr | string slot 2 |
| S+0x5a | 1 | byte | `payload[6]`, unknown |
| S+0x5b | 1 | byte | `payload[5]`, unknown |
| S+0x5c | 1 | byte | point count `n`; drives the struct size and the `'L'` continuation |
| S+0x5d | 5 | point | control point 0 (computed) |
| S+0x62 | 5 | point | control point 1 (computed) |
| S+0x67 | 5 | point | control point 2 (computed) |
| S+0x6c | 5·(n+1) | points | control point 3 followed by `n` appended points from a following `'L'` |

The point view of a kind-`0x0e` object is `n + 4` entries from `S+0x5d`
(`functions/0x1000b840.c:78-79`); `'C'`/`'E'` skip the first three
(`functions/0x10003f40.c:43`).

---

## Open questions

1. **`'A'` control-point arithmetic.** `functions/0x1000f420.c:33-111` and
   `functions/0x10004670.c:91-166` are built on `fcos`/`fsin`/`__ftol` with
   Ghidra's `extraout_ST0/ST1` register modelling; the operand pairing is not
   recoverable from the pseudocode, and several computed corners collapse to
   the same expression. What is certain: the corners come from the origin plus
   the three stored angles, each is `round`ed and clamped ±32000, and only the
   four computed control points, `S+0x5d…S+0x70`, are written. A numeric model
   needs the DLL at runtime.
2. **`FUN_10010990` at `L < 0x92`** (`functions/0x10004670.c:80-168`,
   `functions/0x10010990.c:33-47`): the same x87 problem, plus it stores
   `atan2` results over a pair of b16 fields when a value is ≥ 0x10. Whether
   that changes saved geometry, or only in-memory state, is unknown.
3. **`'A'` `payload[3]` id lookup is dead** (`functions/0x10004670.c:55-62`):
   the matched `'O'` entry is discarded. Either a removed feature or a
   validation whose result Ghidra dropped.
4. **`'Q'` interior remapping** (`functions/0x10007d30.c:108-262`): read as a
   linear rescale onto the clamped box, but the sign-flipping branches
   (`iVar16 < 0` selects `iVar4 - iVar15`) suggest the writer also accepts
   reversed corners; not exercised by the samples.
5. **Flag bytes** `H+0x22`, `H+0x24`, `H+0x25`: written by `'q'`, `'z'`, `'i'`,
   `'y'`, inherited by every new object, range 0…255 (`H+0x22` clamped ≤ 7).
   Their effect on rendering is elsewhere in the DLL.
6. **`'X'` block semantics**: 12 bytes copied verbatim, one byte forced zero
   for kind 2 (`functions/0x100044d0.c:50-52`), two level-dependent fix-ups.
   Which byte is pen, colour, width or texture is not visible in the loader; the
   writer habits noted under record `'X'` hint at two 4-byte groups and a
   3-byte group, but nothing in the loader confirms it.
7. **`'$'` sub-command numbering is not parallel** between kinds 2 and 3: kind
   2's 2/3/4 and kind 3's 0/1/3/4 touch structurally similar slots (block byte
   3, block byte 7, control point 1) under different numbers, and kind 3's
   sub-commands 0 and 1 write eight bytes *past* the 12-byte `'X'` block, at
   `S+0x31` and `S+0x35` (`functions/0x10006110.c:223-251`). Either the block is
   really 20 bytes or these are separate fields.
8. **Angle constants** `2.1305288720024957e-06` and `4.363323129861111e-06`
   (`functions/0x100043f0.c:18,21`) are recognised as `(π/180)/8192` and
   `2π/1440000`, but the reason for the `L >= 0x91` switch (and which writers
   emit which unit) is unconfirmed beyond the samples being level 0x0100/0x0101.
9. **Kinds 0x06, 0x09, 0x0c, 0x12, 0x13** are never created by a record in this
   scope; their producers (and kind `0x10`'s aliasing to kind 5) still need a
   builder.
