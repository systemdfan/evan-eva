# `evan-format`

The core of [`evan`](../../README.md): framing, records, scene, time and
re-serialisation for EVA (Extended Vector Animation), the vector animation format
Sharp introduced.

> EVA / Extended Vector Animation is a format introduced by Sharp; this project is an independent implementation and is not affiliated with or endorsed by Sharp.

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
| [`Level`] | what the `'V'` record's format level changes - one predicate per gate in the plug-in, each citing the pseudocode line |
| [`Error`] | the plug-in's own failure modes, including the difference between "cut off" and "not EVA" |

The scene builder, the per-frame evaluator and the writer land on top of these in
later milestones; nothing here knows what an object *is*.

## License

MPL-2.0, not the workspace's GPL-3.0-or-later, so that a proprietary player or
editor can link the parser while modifications to these files stay shared. See
`LICENSE` and `../../REUSE.toml`.
