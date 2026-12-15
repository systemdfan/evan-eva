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

## The six verbs

| verb | what it answers |
| --- | --- |
| `info` | what this build makes of the file: framing, level, page, time, objects, gaps |
| `pages` | every page, its hold, and the frame each one belongs to |
| `dump` | one line per record, in file order, with the summary the decoder gives |
| `check` | whether this build's own claims about the file came true |
| `frame` | one moment, as a report, a JSON document, or an SVG drawing |
| `edit` | one record spliced out, over, or in - and the file that came out, with `-o` |

`check` is a verb rather than a `--verbose` flag because a tool that reports its own doubts
should not be the same tool that draws a pretty picture. `edit` is a verb and not a switch because it
is the only one that writes a file: the other five read, so `--output` means "put the report there",
and on this one it means "put the patched bytes there". That difference is the reason the change
switches are refused on the other five verbs - `evan info --remove 0x20` prints a report and looks
like it worked, which is how a file you did not mean to touch gets touched.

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

`--remove`, `--replace` and `--insert-after` take a byte offset, and `--patch FILE` (or `-` for
standard input) takes a file of them, one change to a line; `--self-test` patches every record in the
file with a byte-exact copy of itself, which is the corpus sweep in one command. The grammar is the
format's, not this crate's, and `docs/format/editing.md` is its page:

```console
$ evan edit research/samples/difc-nested.eva --remove 0x4c -o fixed.eva
file     research/samples/difc-nested.eva
read     as driver mode 0, with a container to attach objects to
level    0x0100 declared
patch    1 change, one record removed
         remove 0x0000004c
undo     1 change, counted in the patched file
         insert-after 0x00000040 'P' 0 64
size     203 -> 200 bytes (-3)
records  16 -> 15
result   end of 15 records, 0 resynchronisation(s), 0 byte(s) past the terminator
written  fixed.eva 200 bytes
verdict  applied: the result walks, with the 15 record(s) the patch asked for
```

There is no `--undo` switch, and the module has no flag bit for one either: the way back is part
of what an edit reports, so both doors print it and neither can leave it out, and the offsets in it
are counted in the file the patch made, not in the one that was read. Two shapes of patch have no
undo - a removal of the file's first record, and two removals that followed one another - and when
one of them happens the report says so in the kernel's own sentence and changes nothing else: the
verdict and the exit code belong to the patch, and the patch applied.

## Exit codes

| code | meaning |
| --- | --- |
| 0 | the command ran |
| 1 | `check` found a claim about this build's own reading that did not hold |
| 2 | the command line, a moment past the end of the show, or a patch this file will not take |
| 3 | the file could not be read, or is not EVA, or the patch file could not be read |

Two of those are worth their own number because they are two different fixes: a refusal of *the
patch* means the file is fine and what was asked of it was not, and a refusal of *a file* means the
patch was never read.

What a file asks for that this build cannot yet do - a gradient, a font, a cast's corners - is
reported under `notes` and does **not** change the status. Nearly every real file wants one of
those, and a command that exited 1 about it would exit 1 always.

## `--json`

`info`, `dump`, `check`, `frame` and `edit` take `--json`. Every number in it is an integer in the
format's own unit: coordinates are sixteenths of a pixel, durations are centiseconds. Bytes -
a file name, Shift-JIS text, an inline resource - are emitted losslessly as an object with the
byte count and the hex of what is there, because there is no code page to guess them back
from. Every document is written by `evan_view::json`, and that module's docs are the contract for
its fields; no door has a writer of its own.

## What this crate deliberately has no

`evan-cli` has two dependencies, both in this repository: `evan-format` and `evan-view`. No
argument parser, no JSON writer, no time crate, no terminal-detection crate. A tool for a
fifteen-year-old format is worth more with nothing to update, and the hand-rolled pieces are
each under a hundred lines and covered by `tests/cli.rs` - including the check that the usage
page still names every switch the parser reads, next to the verbs the parser reads it for.

## Reading order

`src/args.rs` for the command line, `src/lib.rs` for what running a command produces,
`src/verbs.rs` for the six verbs and the two ways a run ends in a refusal. The claims
`check` tests are not in this crate: they are `evan_view::check`, because a wasm host asking
"should I believe this drawing?" needs the answer this verb gives, and two lists of claims -
one per front door - had already drifted apart.

## Licence

GPL-3.0-or-later. The two crates this one links are MPL-2.0; the boundary is drawn where
linking stops, so if you want a licence for your own binary, fork the two MPL crates and write
your own front door.
