# `evan-format`

The core of [`evan`](../../README.md): framing, records, scene, time and
re-serialisation for EVA (Extended Vector Animation), the vector animation format
Sharp introduced.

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
| [`Writer`] | how to write a stream back: byte-for-byte for records read from a file, field by field for records built here |

Nothing here knows what an object *is*: no scene graph, no key-frame interpolation,
no colour management. Those are the next milestones' questions, and this layer's job
is to hand them bytes they can trust.

Two claims hold it together, and `tests/` checks both against all fourteen samples:
`Body::decode(record).encode()` reproduces the record's own payload, and
`encode_stream(&parse(&bytes))` reproduces the file. All 8 539 of the corpus' records
satisfy the first, which is what lets an editor rewrite one object without disturbing
any other.

## License

MPL-2.0, not the workspace's GPL-3.0-or-later, so that a proprietary player or
editor can link the parser while modifications to these files stay shared. See
`LICENSE` and `../../REUSE.toml`.
