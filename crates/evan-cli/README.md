# evan-cli

`evan` reads EVA (Extended Vector Animation) files: what they hold, whether this build read
them honestly, and one moment of one of them as a drawing.

EVA / Extended Vector Animation is a format introduced by Sharp; this project is an
independent implementation and is not affiliated with or endorsed with Sharp.

## Install and run

```sh
cargo install --path crates/evan-cli     # installs the binary as `evan`
evan --help
evan info research/samples/difc-zoom.eva
```

Or from a clone without installing:

```sh
cargo run -p evan-cli -- info research/samples/difc-zoom.eva
```

## The five verbs

| verb | what it answers |
| --- | --- |
| `info` | what this build makes of the file: framing, level, page, time, objects, gaps |
| `pages` | every page, its hold, and the frame each one belongs to |
| `dump` | one line per record, in file order, with the summary the decoder gives |
| `check` | whether this build's own claims about the file came true |
| `frame` | one moment, as a report, a JSON document, or an SVG drawing |

`check` is a verb rather than a `--verbose` flag because a tool that reports its own doubts
should not be the same tool that draws a pretty picture.

```console
$ evan check research/samples/difc-mono_polyline.eva
file     research/samples/difc-mono_polyline.eva
read     as driver mode 0, with a container to attach objects to
size     47 bytes
header   "EVA-Sharp " 10 bytes, records from 0x0000000c
level    0x0100 declared, and the plug-in accepts it
walk     end of 4 records, 0 resynchronisation(s), 0x0000002f consumed of 0x0000002f, 0 byte(s) past the terminator
rewrite  byte-exact: 47 bytes written back, none of them changed
scene    2 pages, 1 objects, 1 frames, 50cs (0.5s)
dropped  0 in all: 0 no target, 0 unresolved source, 0 rejected, 0 unknown group, 0 short flags, 0 short continuations, 0 unmodelled
needs    nothing, as far as this build can tell
verdict  held: every claim this build makes about its own reading of this file came true
```

```console
$ evan frame research/samples/difc-mono_polyline.eva --svg -o frame-0.svg
frame-0.svg 1057 bytes
```

## Exit codes

| code | meaning |
| --- | --- |
| 0 | the command ran |
| 1 | `check` found a claim about this build's own reading that did not hold |
| 2 | the command line, or a moment past the end of the show |
| 3 | the file could not be read, or is not EVA |

What a file asks for that this build cannot yet do - a gradient, a font, a cast's corners - is
reported under `notes` and does **not** change the status. Nearly every real file wants one of
those, and a command that exited 1 about it would exit 1 always.

## `--json`

`info`, `dump`, `check` and `frame` take `--json`. Every number in it is an integer in the
format's own unit: coordinates are sixteenths of a pixel, durations are centiseconds. Bytes -
a file name, Shift-JIS text, an inline resource - are emitted losslessly as an object with the
byte count and the hex of what is there, because there is no code page to guess them back
from. See `docs/format/json.md`.

## What this crate deliberately has no

`evan-cli` has two dependencies, both in this repository: `evan-format` and `evan-view`. No
argument parser, no JSON writer, no time crate, no terminal-detection crate. A tool for a
fifteen-year-old format is worth more with nothing to update, and the hand-rolled pieces are
each under a hundred lines and covered by `tests/cli.rs` - including the check that the usage
page still names every switch the parser reads, next to the verbs the parser reads it for.

## Reading order

`src/args.rs` for the command line, `src/lib.rs` for what running a command produces,
`src/verbs.rs` for the five verbs. The claims `check` tests are not in this crate: they are
`evan_view::check`, because a wasm host asking "should I believe this drawing?" needs the answer this
verb gives, and two lists of claims - one per front door - had already drifted apart.

## Licence

GPL-3.0-or-later. The two crates this one links are MPL-2.0; the boundary is drawn where
linking stops, so if you want a licence for your own binary, fork the two MPL crates and write
your own front door.
