# EVA record dictionary

Every record is `tag:u8 attr:u8 payload:LENGTH(tag,attr)` — see
[framing.md](framing.md) for why, and for the byte order, units and the
terminator. This file is the per-tag reference: what each tag does inside
`npeva32.dll` Ver. 2.81, which payload fields mean what, and where the evidence
is.

Status marks: **confirmed** = read out of the plug-in's handler and consistent
with the corpus; **inferred** = the code path is read but the field's visual
meaning is deduced; **unknown** = the handler is known, the purpose is not.

Evidence shorthand (paths relative to
`research/ghidra/decompiled/functions/`):

| shorthand | file | role |
|---|---|---|
| `disp:NNN` | `0x10006110.c` | the record dispatcher — framing + one case per tag |
| `driver:NNN` | `0x10004d50.c` | record loop, page objects, version fix-ups |
| `open:NNN` | `0x10004a90.c` | opens the file: prologue, list clear-up, compiled defaults |
| `cmds:NNN` | `0x10008170.c` | the `'D'` command builder |
| `frame:NNN` | `0x1000d300.c` | per-frame lookup of `'D'` command objects |

Two variables explain most handlers. After the payload is read, the dispatcher
keeps `attr` in a 16-bit local (`disp:73,160-161`), called `attr` below, and the
payload bytes at `doc+0x81a`, called `p[0]`, `p[1]` … below. `attr` does double
duty: for tags whose `LENGTH = attr` it is the payload size, and for the tags
with a fixed or zero length it is the record's value or list index.

## Kinds of tag

* **Object records** allocate an object, append it to a list, and make it the
  current object: `'@' 'A' 'D' 'F' 'G' 'L' 'Q' 'R' 'T' 'U' 'r' 's' 'u'`.
* **Attribute records** modify the current object only: `'$' '!' 'C' 'E' 'H' 'J'
  'K' 'X' 'a' 'c' 'd' 'e' 'f' 'i' 'o' 'q' 't' 'w' 'y' 'z'`.
* **State records** change the document, page or version: `'B' 'I' 'O' 'P' 'S'
  'V' 'v' 'Z'` and the digits `0`–`9`, which clear the current object.
* **Ignored**: `'#' 'N' 'Y' 'j' 'n' 'x'`, plus every tag with no case in
  `disp:162-1065`. Unknown tags are skipped because their length still comes out
  of `attr`, which is what makes newer files readable by this 1998 plug-in.

The "current object" is `doc+0xeb7`; `FUN_10008730(doc, obj, flag)` sets it, and
tags `'0'`–`'9'` clear it (`disp:177-181`). Attribute records whose object kind
does not match are silently dropped, which is why the corpus contains attribute
records that cannot be doing anything.

All ten of those slots — the six list heads, the four in between — are zeroed once,
when the file is opened (`0x10004a90.c:54-63`). No page record touches the type
lists, and `'P'` clears only `0xeb7` and `0xeb3` (`disp:742,745`), which is why
style inheritance crosses a page boundary while the current object does not.

## Object records

| tag | LENGTH | creates | list | handler |
|---|---|---|---|---|
| `'@'` 0x40 | `attr` | kind `0x0f` | `doc+0xeab` | inline (`disp:253-272`) |
| `'A'` 0x41 | `attr` | kind `0x0e` | `doc+0xea7` | `0x10004670` |
| `'D'` 0x44 | `attr` | kind 9 / 6 / 0xc | `doc+0xe8f` | `cmds:` |
| `'F'` 0x46 | 2 | kind 2 (copy) | `doc+0xe9b` | `0x10004020` |
| `'G'` 0x47 | 2 | kind 5 | selected by `attr` | inline (`disp:359-408`) |
| `'L'` 0x4c | `attr*4+2` | kind 2, or `0x11` | `doc+0xe9b` | `0x100088e0` |
| `'Q'` 0x51 | `attr` | kind 7 | `doc+0xea3` | `0x10007d30` |
| `'R'` 0x52 | 5 | kind 2 (translated copy) | `doc+0xe9b` | `0x100040d0` |
| `'T'` 0x54 | `attr` | kind 3 | `doc+0xe93` | `0x10004290` |
| `'U'` 0x55 | 2 | kind 3 (copy) | `doc+0xe93` | `0x10003e60` |
| `'r'` 0x72 | `attr` | copies style onto the `doc+0xe9b` head | — | `0x10003da0` |
| `'s'` 0x73 | 0 | kind 2 (copy) | `doc+0xe9b` | `0x10004020` |
| `'u'` 0x75 | 0 | kind 3 (copy) | `doc+0xe93` | `0x10003e60` |

`doc+0xe9b` is the vector list, `doc+0xe93` the text list, `doc+0xe8f` the
command list, `doc+0xea3` the `'Q'` list, `doc+0xea7` the `'A'` list,
`doc+0xeab` the `'@'` list.

Object records share one shape in the dispatcher (compare `disp:343-358` with
`disp:987-1001`):

1. `FUN_10003b50(doc, list_head, index)` allocates an object and, when `index`
   is non-zero, splices it against the `index`-th node of that list instead of
   leaving it unlinked (`0x10003b50.c:24-38` walks `index-1` links through
   `+0x1e`, then writes `node+0x08`/`new+0x0c`). `index` is `attr` for
   `'F' 'R' 'U' 's' 'u'` and the b16 at `p[0]` for `'@' 'A' 'D' 'G' 'L' 'Q' 'T'`.
2. The tag's builder fills the object; a non-zero return frees it and aborts the
   record (`disp:288-291,352`).
3. `FUN_1000ea60` links the object into the current page's object chain
   (`doc+0xeb3`), the list head is updated, and `FUN_10008730` makes it current.
   The trailing flag is 1 for "this object is now current" and 0 for the
   value-only forms `'F' 'R' 's' 'U' 'u'` (`disp:356,860,999,1047`).

Because step 1 takes its index from `attr`, a writer controls draw order by
Because step 1 takes its index from `attr`, a writer controls where the new
object lands: `attr = 0` leaves it unspliced, `attr = n` splices it against the
`n`-th object of the type list. What that position buys is
*inheritance*, not draw order — a new object copies its style from the nearest
predecessor of the same kind (`0x10008730.c:29-75`, see
[records-objects.md](../records-objects.md#object-header-0x2e-bytes)). `'s'`
records in `9vae-stamp.eva` use attribute bytes from `0x0f` to `0x36`, which is
only meaningful as such a position.

### `'@'` — id entry (`disp:253-272`) **confirmed**

A kind-`0x0f` object: a 6-byte struct whose b16 at `S+0` comes from `p[2]`,
inserted at the position given by the b16 at `p[0]`. Corpus: always `attr = 4`,
payload four bytes, e.g. `00 00 00 01` / `00 01 00 01`. Nothing in this build
reads a kind-`0x0f` struct, so its purpose is only visible from the ids that
`'A'` and `'D'` look up.

### `'A'` — three-angle animation object (`disp:273-293`) **confirmed** (builder `0x10004670`, 105 lines)

Kind `0x0e`. The record stores an origin, three angles and six scalar
parameters; the builder derives four control points from the angles, and a
following `'L'` extends this object instead of starting a polyline. Byte layout,
the angle-unit switch at level `0x91` and the unresolved floating-point corner
arithmetic are in
[records-objects.md](../records-objects.md#record-a-0x41--three-angle-animation-object).

### `'D'` — scene command (`disp:324-337`, `cmds:`) **confirmed structurally**

`'D'` is the timeline. `cmds:43` loads the four coordinates with
`FUN_10004430` (a big-endian u16 *pair* reader — `0x10004430.c:22-30` consumes 4
bytes and yields 2 values, so 2 there means four coordinates) and `cmds:44`
reads the command byte at `p[10]`:

| offset | width | field |
|---|---|---|
| 0 | 2 | insert index into `doc+0xe8f` (`disp:325-326`) |
| 2 | 2 | `x1` |
| 4 | 2 | `y1` |
| 6 | 2 | `x2` |
| 8 | 2 | `y2` |
| 10 | 1 | `cmd` |
| 11 | `attr-11` | command-specific |

`cmd >= 0x24` is outside the builder's switch (`cmds:45`), so those records
create an object with kind 0 and no sub-struct — `0x10008170.c:305-306`. That is
exactly what the corpus contains 46 times (`cmd 0x24`, 23 payload bytes in
`difc-*` and `M1O47NPI.eva`), so this plug-in ignores those records but still
skips them correctly. Command codes below `0x24`:

| cmd | sub-struct | extra payload | evidence |
|---|---|---|---|
| `0x01 0x02 0x03 0x05 0x07 0x0b 0x0c 0x0d 0x14 0x15 0x18 0x19 0x1b 0x1e 0x1f 0x21 0x23` | kind 9, 0x23 bytes, `+2 = cmd`, `+0..+7 = x1 y1 x2 y2` | level > `0x8f`: `0x01 0x02 0x1f 0x23` take a u16 at `p[11]` into `+0x21`; `0x0d` and `0x1b` take text (below) | `cmds:66-106` |
| `0x04 0x06` | kind 9 referencing an existing object | u16 id at `p[11]`, looked up in the registry at `doc+0x1a4`; `0x04` also reads a u16 at `p[13]` | `cmds:200-231` |
| `0x0a` | kind 0xc, 10 bytes: shorts at `+0`, `+2` and, at **odd** offsets, `+5` and `+7` — the plug-in writes those two with `(short*)(block + 5)`, so the coordinates are not 4-byte aligned | — | `cmds:232-243` |
| `0x0f 0x10 0x11` | none — writes the **container**, so one value per page | `0x0f` → `container+0x1b = 1`, `0x11` → `= 2`; `0x10` → `container+0x1b = 1` (it falls through into `0x0f`'s line) and `container+0x22 = b16 at p[11]` if two bytes follow the code, else `0x10`. All three are skipped in mode 1. Below level 4 the value `2` is also what makes the driver carry this page's label off into its page node (`driver:64-79`) | `cmds:244-267` |
| `0x16 0x17` | kind 6, 0x16 bytes = an instance of the object with the u16 id at `p[11]`, rectangle from `p[2..9]` | | `cmds:268-297` |
| `0x22` | none — sets the object's **kind** to `p[11]` when `< 0x12` | | `cmds:298-302` |

Two codes carry text rather than bytes. `0x0d` parses a decimal number at the
start of the string, multiplies by 100 and clamps to `±32000`, i.e. **seconds to
centiseconds** (`cmds:130-152` — `FUN_100512c0` then a manual `.`-fraction
loop); `0x1b` parses a plain integer the same way (`cmds:160-162`). In both
cases the number is stored at `+0x21` and the rest of the string is interned at
`+9` (`cmds:184-198`). Both skip leading spaces first (`cmds:124-129`).

When level < 1 the codes are remapped before dispatch (`cmds:46-63`): `8 →
0x24`, `9 0x18 0x19 → 6`, `0x17 → 4`, `0x1a 0x1b → 0`.

Corpus histogram over 14 files (212 `'D'` records, `tools/d_commands.py`):
`0x21` ×99, `0x24` ×46, `0x01` ×43, `0x02` ×10, `0x15` ×7, `0x0f` ×4, `0x11` ×1,
`0x0b` ×2.

`0x21` is the only code whose use is visible in this build: `0x1000d300.c:42-57`
walks the per-frame object list (`sub+0x3a + frame*4`) looking for a kind-9
sub-struct whose command byte is `'!'` and copies its four coordinates into the
frame rectangle (`FUN_1000c4a0`). So `0x21` is a **frame/scene bounding box**,
and the coordinates are 1/16 px: `0x21` on `9vae-05munch.eva` reads
`rect=(1520,1280,4876,3676)` = `95,80 … 304,229` px. **inferred** for the other
codes.

### `'F'` / `'s'` — copy an existing vector object (`disp:343-358`, `disp:987-1001`) **confirmed**

Both call builder `0x10004020`. `'F'` has `LENGTH = 2`: `attr` is the list
position and the b16 at `p[0]` is the 1-based number of the object to copy. `'s'`
has `LENGTH = 0` and uses `attr` for both, so `'s 0x2a'` means "copy object 42 and
splice it against the 42nd entry". A copy is a *whole* copy — points, control
points, style block and header rect alike — which is why the corpus reuses `'s'`
hundreds of times to repeat a shape (see
[records-objects.md](../records-objects.md#record-f-0x46-and-s-0x73--copy-of-a-vector-object)).

### `'G'` — open a group of a given type (`disp:359-408`) **confirmed**

`attr` selects which list the object goes into and the type is remembered by a
9-byte sub-struct on a kind-5 object:

| `attr` | target list | seen as |
|---|---|---|
| 2 | `doc+0xe9b` (`'F' 'R' 's' 'L'`) | lines |
| 3 | `doc+0xe93` (`'T' 'U' 'u'`) | text |
| 6, 8, 0xb, 0xc, 0xd, 0x13 | `doc+0xe8f` (`'D'`) | commands |
| 7 | `doc+0xea3` (`'Q'`) | |
| 0xe | `doc+0xea7` (`'A'`) | figures |
| other | `doc+0xeaf = 0` — the record is dropped | |

`doc+0xeaf` is a *pointer to the list head*, which is how later records inherit
the group: `disp:390-407` pushes the new kind-5 object onto whichever list `attr`
selected. An unrecognised `attr` disables the mechanism entirely, so a newer
writer's group types are inert here. The b16 at `p[0]` is only the position in
that list: the case never turns it into a link, so a placeholder is not wired to
whatever object number it carries. The only two writers of `H+0x2a` in the whole
reader are `'!'` (`disp:173`) and the `'L'` continuation (`disp:663`).

### `'L'` — point list (`disp:631-665`) **confirmed**

`LENGTH = attr*4 + 2` (`disp:97-99`): a 2-byte list position, then `attr` points
of `(x,y)` big-endian u16. Normally the builder `0x100088e0` turns the
record into a kind-2 **vector** object in `doc+0xe9b` with `attr` as the point
count. But if the object created just before it (`doc+0xeb3`) is kind `0x0e` — an
`'A'` — the same bytes are appended to *that* object's point array at `S+0x6c`,
`S+0x5c + 1` pairs of them, and a kind-`0x11` continuation object is pushed onto
`doc+0xe9b` and `doc+0xeb3` with `H+0x2a` pointing at the `'A'` object
(`disp:648-664`). That pair is how an `'A'` animation object carries its key
frames; see
[records-objects.md](../records-objects.md#record-l-0x4c--vector-object-polyline--b%C3%A9zier-gon).

### `'Q'` — a curve's box, and what it does to its own points

`'Q'`'s builder is unusual in that it rewrites the record's points on the way in
(`0x10007d30`). The count is `(attr - 2) / 4` and fewer than two makes the
builder return `-1`, which is the dispatcher's destroy-and-stop label
(`disp:766`). Of those `count` points:

| stored | comes from | evidence |
|---|---|---|
| `S+0x00` | `count` as a u16 | `:266` |
| entry 0 | `x` of record point 0, `y` of record point 1 | `:51`, `:55-56` |
| entry `count-1` | `x` of record point 1, `y` of record point 0 — then replaced by `(x_max, y_min)` when the guarantee moved either axis | `:51`, `:57-61`, `:106-107` |
| entries 1 … `count-2` | record points 2 … `count-1`, one place lower, rescaled when the box moved | `:52-54`, `:119-262` |
| flag byte of entries 1 … `count-2` | 1, whether or not anything was rescaled — so it marks an interior point, not a scaled one | `:269-277` |

The box is guaranteed `0x400` on each axis, and the guarantee is taken out of the
far corner: `x_max = max(p1.x, p0.x + 0x400)` and
`y_min = min(p1.y - 0x400, p0.y)`, each clamped to the `±32000` sentinels
(`:58-104`). The rescale measures each interior point from the corner it hangs on
— `x` from `p0.x`, `y` from `p1.y` — multiplies by the new span and divides by the
old, **both without their sign**, so a curve reads the same whichever way its axis
runs; a flat axis has its divisor forced to 1, the quotient is truncated to 16 bits
*before* the corner is added back, and the sentinels are decided on the untruncated
sum (`:139-189`, `:209-259`). The kind byte is set to 7 whatever the record said
(`:268`), and the object goes to `doc+0xea3`.

### `'T'` `'U'` `'u'` `'R'` `'r'`

`'T'` (`disp:832-846`) is the builder record for the `doc+0xe93` list
(`0x10004290`); `'U'`/`'u'` (`disp:847-862`, `disp:1036-1049`) copy a text object
the way `'F'`/`'s'` copy a vector object. `'R'` is the one tag whose two index
sources swap with the format level (`disp:773-790`):

| level | list position | source object number |
|---|---|---|
| `< 2` | `p[0]` | `attr` |
| `>= 2` | `attr` | `p[0]` |

`'R'` then translates the copy: `dx,dy = new point 0 − source point 0` applied to
every point, control point and rect entry (`0x100040d0.c:59-101`), with no
`±32000` clamp. `'r'` (`disp:982-986`) hands `attr` to `0x10003da0` together with
the head of `doc+0xe9b`: it copies only the *style* of object number `attr` onto
the most recently created vector object. `'R'` is by far the most common object
record in the corpus — 1148 of 8539 records over 14 files, `attr = 0` in 1101 of
them, i.e. thousands of translated copies of a handful of shapes.

## Attribute records

All of these are no-ops unless the current object exists, and most check its
kind — kind 2 is a vector object (`'L' 'R' 'F' 's'`), kind 3 a text object
(`'T' 'U' 'u'`), kind `0x0e` an `'A'` animation object. `sub+N` means the
object's struct at `H+0x1a`; per-field byte ranges and defaults are tabulated in
[records-objects.md](../records-objects.md#object-kinds).

| tag | condition | effect | evidence |
|---|---|---|---|
| `'!'` 0x21 | current object set | `u32 p[0]` is a step count: walk that many `+0x1e` links from the current object and store the target at `current+0x2a` — a **jump/repeat link** | `disp:163-176` |
| `'$'` 0x24 | kind 2 | `p[0] == 2`: `sub+0x25 = p[1]`, `sub+0x29 = p[2]`; `== 3`: `sub+0x1d/+0x21`; `== 4`: u16s at `sub+0xb`, `sub+0xd` | `disp:189-212` |
| | kind 3 | `p[0] == 0/1`: 4 bytes into `sub+0x31` or `sub+0x35`; `== 3`: `sub+0x28`, `sub+0x2c`; `== 4`: u16s at `sub+0x3e`, `sub+0x40` | `disp:221-251` |
| | kind 6 | `p[0] == 5` and `sub+0xc == 0`: `sub+0x11 = p[1]` | `disp:214-219` |
| `'C'` 0x43 / `'E'` 0x45 | current object set | `0x10003f40(p, current object, attr, 1 or 2)`. Any object but a kind-`0x11` curve is written directly; a curve is written **through its link at `+0x2a`**, and only when that target is a kind-`0x0e` cast — the guard is the `!= '\x11' \|\| …` short-circuit at `0x10003f40.c:20-21`, and it dereferences the link unchecked. In practice no file reaches that arm: the only kind-`0x11` object a file can create comes from `'L`' in its continuation form, and that branch leaves the cast current instead (`disp:654-663`). Each point's flag byte at `point+2` gets bit 0 (`'C'`) or bit 1 (`'E'`) set where the matching payload bit is set, high bit of `p[0]` being point 0, or cleared for **every** point when `attr == 0`. Kind 7's point 0 and a cast's first three points are exempt from a set | `disp:319-323,338-342`, `0x10003f40.c:15-57` |
| `'H'` 0x48 | kind 3 (text) | `sub+0x0a`, `sub+0x0b = p[0..1]`; `sub+0x19 = clamp(u16 p[2], 2, 400)`; `attr > 4`: `sub+0x17 = clamp(u16 p[4], 2, 4000)`; `attr > 6`: `sub+0x1d`, `sub+0x1f = clamp(…, -100, 2000)`; `attr > 10`: `sub+0x1b = p[10]`; `attr > 12`: `sub+0x0b`, `sub+0x16` from `p[11..12]` — the shape byte is written twice in one record | `disp:409-471` |
| `'J'` 0x4a | kind 3 | `sub+0xd = p[0]`; the remaining `attr-1` bytes become an interned string at `sub+0xe` (old string freed). `attr == 1` frees the string and stores nothing | `disp:504-557` |
| | kind `0xe` | `p[0] < 3` → the string goes to `sub+0x2e + p[0]*4`, a three-slot string array | `disp:558-565` |
| `'K'` 0x4b | kind 2 | u16s `p[0..7]` → control points 0 and 1 (`sub+6/+8`, `sub+0xb/+0xd`); if `attr < 0xc` control point 2 is **derived** as `(cp0 + cp1 + 1) / 2` and point 3 is copied from it; `attr >= 0xc` reads cp2 from `p[8..11]`; `attr > 0xf` reads cp3 from `p[12..15]` | `disp:569-598` |
| | kind 3 | same four control points at `sub+0x39 … +0x4a` | `disp:599-628` |
| `'X'` 0x58 | current object set, kind 2 or 3 | the colour record: `0x100044d0(doc, current object, attr, p)` copies **twelve bytes starting with `attr`** into `sub+0x1a` (kind 2) or `sub+0x25` (kind 3) — three four-byte colour references, `r g b a` in that order: fill 0, fill 1, pen. So `attr` is fill 0's red byte and `LENGTH` 11 covers the other eleven. Below level `0x101` it then copies the first alpha over the second, and zeroes the pen's style byte for a text object | `disp:869-871`, `0x100044d0.c:20-52` |
| `'a'` 0x61 | kind 3 | `sub+0x14 = attr` | `disp:881-892` |
| `'c'` 0x63 | kind 3 | `sub+9 = attr` | `disp:893-895` |
| `'d'` 0x64 | kind 2 | `sub+5 = attr`, and `attr` 6…10 folds into the top bits of `sub+4` (`0x60 0x80 0xa0 0xc0 0xc0`) keeping its low 5 bits; `attr > 10` → 0 | `disp:915-942` |
| | kind 3 | `sub+0x13 = attr`, `attr` 6…10 folds into `sub+0xb` (`3 4 5 6 6`) | `disp:943-963` |
| `'e'` 0x65 | kind 3 | `sub+0x12 = 0` if `attr == 0` else `min(attr, 0xfa)` | `disp:896-906` |
| `'f'` 0x66 | kind 3 | `sub+0xc = attr` | `disp:907-909` |
| `'i'` 0x69, `'y'` 0x79 | current object set | `obj+0x25 = attr` — the only attribute record that ignores kind | `disp:965-970` |
| `'o'` 0x6f | kind 3 | `sub+0x15 = attr` | `disp:910-912` |
| `'q'` 0x71 | current object set | `obj+0x22 = min(attr, 7)` | `disp:971-981` |
| `'t'` 0x74 | kind 2 | level < `0x90`: the low bits of `attr` are re-packed into `sub+4` (bits 2,3,4 kept; if bit 0 or bit 4 is clear, `0xe0` is set). level ≥ `0x90`: `sub+4 = attr` | `disp:1002-1030` |
| `'w'` 0x77 | kind 2 | `sub+2 = attr` (u16, so `attr > 255` is reachable via the 16-bit local) | `disp:1031-1033` |
| `'z'` 0x7a | current object set | `obj+0x24 = 1` | `disp:1058-1062` |

`'a' 'c' 'e' 'f' 'o' 'i' 'q' 't' 'w' 'y' 'z' 'd'` all have `LENGTH = 0`: their
whole argument is the attribute byte, so one record is two bytes. The corpus
shows what that buys: `408` `'t'` records over 14 files, `394` `'s'`, `350`
`'y'`, `346` `'r'`, and `584` `'$'` — the animation is mostly small attribute
records between object records.

## State records

Three structs are in play and the table is easier to read knowing which is which.
`doc` is the plug-in's per-window document, the one that holds the lists at
`0xe8f`–`0xebf`; the driver's caller passes two more to every record
(`driver:52-53`, and `driver:38-45` refuses a call that has no container):

* `show` — the driver's `param_2`, which the loop hands over unchanged for every
  record. The size, the `'v'` byte and the `'Z'` colour land here, so a file that
  says one of those twice keeps the last answer and every page sees it. It is
  *not* the page, and the core keeps its fields on
  [`Scene::document`](../../crates/evan/src/scene.rs).
* `container` — the struct objects are attached to: `show+4` when the driver is
  in mode 1, otherwise the last node of the chain that starts at `show+8`
  (`driver:46-51`, `0x1000eaf0.c:17-28`). It is **one per page**: `'P'` returns 1,
  the driver stores this page's duration and page number on a fresh node of that
  chain and ends the call (`driver:63`, `:141-161`), and the host reads the next
  page with a second call, whose walk lands on the node just added. So the label
  and the `'D'` selector that live here are page statements, and each page starts
  with them at zero.

| tag | effect | evidence |
|---|---|---|
| `'B'` 0x42 | `doc+0x12e0 = u16 p[0]` and `doc+0x12e2 = u16 p[2]` with its **low byte dropped** — the plug-in shifts right 8 and back left. Then, at driver mode 0 only, it writes `show+0x114`, `+0x118`, `+0x11c`; two of those three are values `0x10004a90` wrote when the file was opened (`0x10004a90:72-75`), so the only thing this record decides is `+0x118`: 1 when bit 0 of `p[2]` is clear, 0 when it is set | `disp:294-318` |
| `'I'` 0x49 | driver mode 0 or 5, otherwise nothing at all happens. `show+0x10 = u16 p[0]`, `show+0x12 = u16 p[2]`, each `<< 4` — pixels to 1/16 px. Each axis independently: below `0x11` becomes `0x10`, at or above `0x640` becomes `0x640`. The two level branches look different and compute the same pair | `disp:472-503` |
| `'O'` 0x4f | **load another EVA file.** `p[0]` is a selector, the NUL-terminated name starts at `p[1]`; it is normalised by `0x1001c160`, interned by `0x1000c440` and a 0x1a-byte loader object is created. `9vae-00wara.eva` names `00wara.eva`, `M1O47NPI.eva` names `000.eva` | `disp:667-740` |
| `'P'` 0x50 | **ends this page and this call**: `duration = attr * 0x100 + p[0]` centiseconds, clamped to 32000, stored at `doc+0x12a4`; clears the current object and container slots; returns 1, and the driver reads that as "the page is done" — it puts the duration and the page number on a node of the show's chain and returns to the host, which calls again for the next page. A duration of 0 is a real duration, not "unset" | `disp:741-757`, `driver:63`, `driver:141-161` |
| `'S'` 0x53 | the page's comment/title: frees the string at `container+0x14` and stores `attr` payload bytes as text. Skipped when the driver is in mode 1, because then the container is the host's. The corpus carries 41 of them over 14 files, up to 19 in one file, and no page ever has two — so a second `'S'` on one page is a case no sample exercises (`tools/label_stats.py`) | `disp:791-831` |
| `'V'` 0x56 | format level (see framing.md) | `disp:863-868` |
| `'Z'` 0x5a | driver mode 0 | `p[0] == 1` → `show+0x122..0x124 = p[1..3]`, a 3-byte colour | `disp:872-880` |
| `'v'` 0x76 | level < 2: `doc+0x16c = attr`, the same word `'V'` owns, so on an old file this record *is* the level; otherwise `show+0x55 = attr` and nothing in the draw path was found reading it | `disp:1050-1057` |
| `'0'`–`'9'` | clear the current object | `disp:177-181` |
| `'#'` `'N'` `'Y'` `'j'` `'n'` `'x'` | nothing | `disp:182-188` |

## Ignored tags

`disp:162-1065` has no case for `0x25`–`0x2f`, `0x4d 'M'`, `0x57 'W'`,
`0x5b`–`0x60`, `0x67 'g'`, `0x68 'h'`, `0x6b`–`0x6d`, `0x70 'p'`, `0x7b`–`0x7f` and
`0x80`–`0xfe`. They are consumed with `LENGTH =
attr` and dropped. **This is the format's forward-compatibility mechanism**: a
writer can introduce a tag and old players skip it as long as they can compute
its length. The six bytes `'#' 'N' 'Y' 'j' 'n' 'x'` do have a shared `case`, which
only breaks (`disp:182-188`), so they are skipped the same way; `'b'` has its own
case and is handled as a resource (`disp:118-153`).

## Where this leaves the semantics

The framing and the object graph are confirmed. What is not confirmed is the
*painting*: which kind-2/kind-3 field becomes a GDI pen, brush, or fill rule, and
what the `0x21`-family command codes do at draw time. The draw path is
`0x1000fac0` (walks the page chain, dispatches on kind, calls the GDI helpers
`0x1001a340`/`0x10019f00` which do `CreateSolidBrush`), reached from a
`SetTimer` callback at `0x100228e0` whose containing routine Ghidra never named
— `tools/callgraph.py --window 0x100228e0 0x100228e0` shows the gap. Answering
those needs live tracing, not more pseudocode.
