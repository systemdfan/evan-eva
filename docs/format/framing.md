# EVA record framing

Status: **confirmed byte-exactly**. All 14 files in `research/samples/` — the 9
`9vae-*.eva` files written by 9VAe, four synthetic files from the difc notes and
the 30 KB real file `M1O47NPI.eva` (3087 records) — are consumed to the last byte
by the rules below; see `tools/dump.py --check`.

Ground truth: `npeva32.dll` Ver. 2.81 (32-bit NPAPI). Line numbers cited as
`dispatcher:NNN` are
[`research/ghidra/decompiled/functions/0x10006110.c`](../research/ghidra/decompiled/functions/0x10006110.c);
`driver:NNN` is `0x10004d50.c`, `open:NNN` is `0x10004a90.c`.

## Header

The plug-in opens the file and validates the product string before reading any
record (`open:33-100`):

| offset | width | field | value |
|---|---|---|---|
| 0 | 1 | magic | `0x23` `'#'` |
| 1 | 1 | name length `n` | 10 in every sample |
| 2 | n | name | must start with `"EVA"` (`strncmp`, 3 bytes); `"EVA-Sharp "` in every sample |

The read itself asks for `n + 2` bytes, so the two bytes after the name are
already in the buffer when record parsing starts. They are the first record's
tag and attribute byte — in practice `'V'` and the major version, which is why
samples look like `23 0a "EVA-Sharp " 56 02 ...` even though `'V'` is a record,
not part of the header. Records therefore start at file offset `n + 2`.

Failure modes are the plug-in's own strings: `File not found.[%s]` and
`not EVA`.

## Record

```
record := tag:u8 attr:u8 payload:LENGTH(tag, attr)
```

The plug-in keeps a two-byte window that always sits on the *next* record's tag
and attribute byte (`dispatcher:70-73`). One driver iteration equals one record
(`driver:52`, `driver:168`). After dispatching a record it calls the byte reader
for `LENGTH + 2` bytes into `doc+0x81a` (`dispatcher:110`): the payload, plus the
next record's tag and attribute byte, which is how the window is refilled. So the
window is the tail of the payload buffer and every attribute byte is read twice —
once as the tail of the previous read, once as the head of this one. There is no
seeking and no length field of its own.

Consequences worth stating:

* A stream is self-delimiting; you can start reading at any record boundary but
  nowhere else.
* `doc+0x81a` always holds the payload *after* the attribute byte. `'P'` proves
  it: the duration is `attr * 0x100 + payload[0]` (`dispatcher:743`), so a payload
  of `fa` with `attr = 0` is 250 centiseconds, not 0.
* A well-formed file ends exactly at the terminator: `file size = 2 + n +
  Σ(2 + LENGTH) + 2`. Trailing bytes mean the writer appended something.

### LENGTH(tag, attr)

From the length pre-switch (`dispatcher:74-108`) and the handler bodies:

| tag | LENGTH | evidence |
|---|---|---|
| `>= 0x61` | 0 — the value *is* the attribute byte | `dispatcher:74,160-161`; handlers use `uVar17` only |
| `'b'` | attribute byte, then an inline resource block | `dispatcher:118-153` |
| `'F'` `'G'` `'U'` | 2 | `dispatcher:92-96` |
| `'P'` | 1 | `dispatcher:100-102` |
| `'R'` | 5 | `dispatcher:103-105` |
| `'X'` | 11 | `dispatcher:106-107` |
| `'L'` | `attr * 4 + 2` | `dispatcher:97-99` (2-byte list position, then `attr` points of `x:u16 y:u16`) |
| everything else | `attr` | `dispatcher:89-91` (`local_230 = attr`) |

So the common encoding is `tag, length, bytes`, with `'L'` as a count-prefixed
form and the lowercase tags as a one-byte-per-record form.

### Terminator

A tag of `0xff` ends the stream: the switch returns `2` to the driver
(`dispatcher:1063-1064`), which stops the loop. The attribute byte is read but
never examined; both bytes are `0xff` in all 14 corpus files
(`python tools/terminator_stats.py` prints the pair per file), because the previous
record pulled them in as its two-byte tail. A reader must accept anything in the
second byte, because the plug-in does.

### Tag `0x00` is resynchronisation, not a record

`dispatcher:77-88`: the window slides one byte forward (`window[0] = window[1]`),
exactly one byte is read to refill it, and the tag is re-dispatched. Effectively
one byte is dropped and the stream realigns one byte later — the plug-in's way of
walking out of a damaged stream. `tools/dump.py` reports where it happened.

### Embedded resource block (`'b'`)

```
62 attr ff ff 4e 00 size:u32be name_and_payload:size
```

Magic `ff ff 'N' 00` is checked byte by byte; a mismatch is a hard error
(`dispatcher:124-125,150-152`). `size` is big-endian (`dispatcher:131-133`) and
the block is copied in chunks of `0x7ff0` (`dispatcher:135-143`). Nothing in the
attribute byte affects the length.

## Bytes and units

* Multi-byte integers are **big-endian**. `FUN_100043a0` (`dispatcher:254`,
  `dispatcher:864`) reads a 16-bit value as `b[i] << 8 | b[i+1]`; `FUN_100043c0`
  reads 32 bits the same way.
* Canvas geometry is in **1/16 pixel units**. The `'I'` record's
  width/height are 16-bit pixels and are scaled by 16 internally, and `'L'`
  vertices such as `1600` are 100 px.
* Values are clamped to `±32000` at several points in the code
  (`dispatcher:751-753`, `0x10008170:175-183`), so 32000 px = 2000 px on screen
  is the practical coordinate range.
* Durations are **centiseconds** (1/100 s): `'P'` `fa` = 250 cs = 2.5 s.

## Format version

`'V'` (`0x56`) carries a 16-bit format level at payload offset 0, stored at
`doc+0x16c`; its `attr` byte is only the payload length (`2`), from the default
`LENGTH = attr` rule. The level is rejected when its high byte exceeds `0x100`,
which returns `-6` (`dispatcher:863-867`).

The rest of the plug-in branches on that level, so a field's meaning can depend
on it. Examples: `'R'` swaps its list position and its source object number —
`p[0]`/`attr` below level 2, `attr`/`p[0]` from level 2 (`dispatcher:773-790`);
`'D'` command codes are remapped when level < 1 (`0x10008170:46-63`); a `'t'`
related fix-up only runs above `0x95` (`driver:123`). Samples here are level 256
(`0x0100`) and 257 (`0x0101`).

## One record per call, one page per `'P'`

The driver loops until `FUN_10006110` returns non-zero (`driver:52-170`):
`2` = end of stream, `1` = the `'P'` record closed a page (`dispatcher:741-757`),
negative = an error, where `-2` is a short read and `-6` an unsupported version
(`dispatcher:1082-1089`). Page duration is stashed at `doc+0x12a4` in centiseconds
and copied into the finished page object by the driver (`driver:159`).

## Reference implementations

`src/eva/reader.py` implements exactly these rules, with no per-tag knowledge
beyond the length table; it is the oracle. `crates/evan/src/framing.rs` is the
same rules in Rust (`MPL-2.0`, `no_std`), and
`crates/evan/tests/golden/framing.tsv` - written from the Python by
`python tools/framing_golden.py` - is what keeps the two from drifting.

`tools/dump.py` prints the record list; `--bytes` adds raw payloads, `--check`
makes the exit code non-zero unless a file both ends on `0xff` and consumes every
byte. `cargo test -p evan-format --test corpus` asserts the same thing, plus that
the records tile the file and re-serialise byte-exactly.
