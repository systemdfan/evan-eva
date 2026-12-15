# `evan-format`

The core of [`evan`](../../README.md): framing, records, scene, time, re-serialisation
and editing for EVA (Extended Vector Animation), the vector animation format Sharp
introduced.

> EVA / Extended Vector Animation is a format introduced by Sharp; this project is an independent implementation and is not affiliated with or endorsed with Sharp.

```rust
let stream = evan_format::parse(&std::fs::read("9vae-00wara.eva")?)?;
for record in stream.records() {
    println!("{record:?}");
}
```

`no_std + alloc`, `forbid(unsafe_code)`, **no dependencies**. The lack of
dependencies is the point: the crate builds unchanged for
`wasm32-unknown-unknown`, and a parser for hostile bytes stays small enough to
audit.

## What is here

| Module | What it answers |
|---|---|
| [`framing`] | the `LENGTH` table, the `#` header, `0x00` resynchronisation, the `0xff` terminator, `'b'` inline resources |
| [`Body`] | what the bytes after a record's attribute byte *are* - every tag the corpus uses, and no more |
| [`Level`] | what the `'V'` record's format level changes - one predicate per gate in the plug-in, each citing the pseudocode line |
| [`Error`] | the plug-in's own failure modes, including the difference between "cut off" and "not EVA" |
| [`Builder`], [`scene`] | what the records build: the six object lists, style inheritance, what was dropped and why |
| [`plan`] | one frame: the pair walk, the integer blend, the display list, and the `PlayerEvent`s a host must act on |
| [`Writer`] | how to write a stream back: byte-for-byte for records read from a file, field by field for records built here |
| [`edit`] | how to change a file: splice records in, over, or out at a byte offset, and check that the result still walks. [`edit::spec`] is the same patch as text, one line per change, and [`edit::invert`] is the patch that takes the result back |

Six functions, six questions, and none of them has an effect:

```
bytes    -> Stream          framing
Stream   -> Scene           objects
(Scene, n) -> FramePlan     one frame
Scene    -> bytes           the file again
(bytes, patch) -> bytes     the file with records spliced in, over or out
(bytes, patch) -> patch     the patch that takes that file back
```

Two claims hold the reading together, and `tests/` checks both against all fourteen
samples: `Body::decode(record).encode()` reproduces the record's own payload, and
`encode_stream(&parse(&bytes))` reproduces the file. All 8 539 of the corpus' records
satisfy the first, which is what lets an editor rewrite one record without disturbing
any other - and `tests/edit.rs` uses that to check the splice, taking every one of
those records out and back in again and asking `edit::invert` for the patch that puts
them back (`docs/format/editing.md`).

What this layer does not know is the plug-in's side of the boundary: no window, no
clock, no decoded picture, and no wall-clock frame rate, because the `SetTimer` interval
was never recovered. `plan` hands back centiseconds and a `PlayerEvent` enum instead,
and `docs/STATUS.md` says what is still missing to turn them into a player.

## License

MPL-2.0, not the workspace's GPL-3.0-or-later, so that a proprietary player or
editor can link the parser while modifications to these files stay shared. See
`LICENSE` and `../../REUSE.toml`.
