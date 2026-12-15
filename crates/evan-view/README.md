# `evan-view`

The layer [`evan`](../../README.md) prints from: the text a person reads at a terminal, the JSON a
program parses, the SVG a browser draws, and the claims `check` makes about a file - all four
rendered from one walk of one scene, with no access to a file, a clock or a screen.

> EVA / Extended Vector Animation is a format introduced by Sharp; this project is an independent implementation and is not affiliated with or endorsed with Sharp.

```rust
use evan_format::plan::{plan_at, Timeline};
use evan_view::svg::Svg;

let stream = evan_format::parse(&std::fs::read("difc-zoom.eva")?)?;
let mut builder = evan_format::Builder::new(stream.level().unwrap_or(evan_format::Level(0x0100)),
                                            Default::default());
for record in stream.records() {
    builder.push(record);
}
let scene = builder.finish();
let timeline = Timeline::new(&scene);
let found = timeline.locate(40).expect("the show runs longer than 40cs");
let plan = plan_at(&scene, &found);
println!(
    "{}",
    Svg::default().render(&scene, &plan, scene.document.size)
);
```

[`evan_format`] answers what a file *is*; this crate answers what it *looks like* and what a host
should be told about it. That is why [`evan-cli`] and [`crates/evan-wasm`] are both thin: neither
has a word of its own about what a scene means, and a page and a terminal cannot describe two
different readings of one file.

## What is here

| Module | What it answers |
|---|---|
| [`text`] | the reports a person reads - the reading, the pages, the records, one moment - in the words the plug-in's own numbers deserve |
| [`json`] | the same facts for a program: `file`, `dump`, `record`, `plan`, and the small `bytes`/`point` writers every document is built from |
| [`svg`] | one moment as a drawing, in the format's own unit, with what is not recovered marked instead of guessed |
| [`check`] | whether this build's own claims about the file came true, as a report and as a document |
| [`edit`] | one patch as both doors report it: what was asked, what the bytes cost, what the result walks as, the way back it prints, and what it leaves undecided |

## Two rules

* **Still no floating point.** A render backend is where a project usually starts multiplying by a
  scale factor, and the plug-in never did: its coordinates are integers in sixteenths of a pixel, so
  every pixel coordinate has an exact finite decimal expansion and [`coordinate`] emits that. A
  backend scaling with `f32` would disagree with this one in the last digit of a third of the points
  in a file, and a test could not tell which of them was wrong.
* **Bytes stay bytes.** Text bodies are Shift-JIS and no cp932 table is compiled in here, so a
  rendering names the bytes rather than guessing at them: [`preview`] for a person, [`hex`] for a
  machine. A viewer that *can* decode cp932 substitutes its own text at the last step, from the
  `data-*` attributes [`svg`] carries.

## One sentence, once

`text::reading` is the only place the sentence about *how a file was read* is written, and
[`json::file`] and [`json::dump`] carry the same fact as a `"read"` object. [`check`] is the same
argument at a larger size: it moved here from `evan-cli` after the two front doors had each grown a
list of claims and those lists had drifted - one counting a scene with no frames and a level read by
assumption, the other not - so a file was clean at a terminal and refused in a page. `Check::problems`
is the exit status and the `"ok"` field, one rule; `Check::notes` is what the file asked for that
this build cannot do, and it changes neither.

## What this crate deliberately has no

One dependency, `evan-format`, and no `std`: the crate is `no_std + alloc`, so the same code that
serves a terminal is compiled into a wasm module. No file paths, no clock, no font metrics, no
terminal detection, no drawing surface - every public function takes core types and returns a
`String`. `--svg`'s `width` and `height` are the only numbers in the output measured in pixels;
everything else is in sixteenths, because that is the unit the file stores and the only one a reader
of the drawing can check against the file.

38 tests in `tests/` - 13 in `reports.rs`, which makes all three renderings of one plan and
compares the counts, 8 in `check.rs`, which tests the claims against files, and 17 in `edit.rs`,
which pins the one report a patch gets against the files it was made about, the way back printed
under it, and the two shapes of patch that have none - plus 15 unit tests inside the crate and 3
documented examples that are compiled and run. The corpus loop is in `reports.rs`: fourteen real
files, drawn, reported and documented.

## License

MPL-2.0, like `evan-format` and for the same reason: a proprietary player can link this and the core
while modifications to these files stay shared. The two front doors above it - `evan-cli` and
`evan-wasm` - are GPL-3.0-or-later, so the boundary is drawn where linking stops. See `LICENSE` and
`../../REUSE.toml`.

<!-- links so the names above are not broken in a plain viewer -->
[`evan_format`]: ../evan/src/lib.rs
[`evan-cli`]: ../evan-cli/
[`crates/evan-wasm`]: ../evan-wasm/
[`text`]: src/text.rs
[`json`]: src/json.rs
[`svg`]: src/svg.rs
[`check`]: src/check.rs
[`json::file`]: src/json.rs
[`json::dump`]: src/json.rs
[`coordinate`]: src/lib.rs
[`preview`]: src/lib.rs
[`hex`]: src/lib.rs
