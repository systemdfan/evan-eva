# evan

**EVA / Extended Vector Animation is a format introduced by Sharp; this project is an independent implementation and is not affiliated with or endorsed by Sharp.**

`evan` (Extended Vector Animation, Natively) reads, explains, writes and
evaluates the vector animation format Sharp shipped with its Zaurus PDAs in the
late 1990s. A `.eva` file is a flat stream of tagged records that a Netscape
plug-in, `npeva32.dll`, played through GDI. Nobody published the format; two
partial external descriptions survive, and the plug-in itself is the only
complete statement of what the bytes mean, so this repository reconstructed it
from the binary.

```
$ python tools/dump.py --decode research/samples/9vae-00wara.eva
   page 0: duration=100cs (1.0s) objects=0
   0x00000c format level  level=272  hex=0x0110
   0x000012 page size  width_px=512  height_px=288  units=8192x4608 (1/16 px)
   ...
   page 1: duration=100cs (1.0s) objects=15
   0x000037 vector object  link=0  count=8  first=5991,2291  ...
```

That output comes from the Python implementation, which is the oracle the Rust
core is verified against; the `evan` command line is milestone M4.

## What is here

| Path | What it is | License |
|---|---|---|
| `crates/evan/` | the core: `no_std`, framing, typed records, the scene and its inheritance, the frame plan and the player events, re-serialisation | MPL-2.0 |
| `crates/evan-cli/` | `evan info`, `dump`, `frame`, `check` *(arriving with M4)* | GPL-3.0-or-later |
| `docs/format/framing.md` | the byte-exact record stream: lengths, terminator, resync, embedded resources, header | GFDL-1.3-only |
| `docs/format/records.md` | the tag dictionary - what every record does, with a pseudocode line citation each | GFDL-1.3-only |
| `docs/records-objects.md` | the object and style structures the records build, field by field | GFDL-1.3-only |
| `docs/format/timeline.md` | what a frame is: pages as calls, the node chain and its clock, the key-frame pair, the weight and the blend | GFDL-1.3-only |
| `docs/draw-path.md` | how a frame is evaluated and drawn: keyframes, motion graphs, colour, GDI calls | GFDL-1.3-only |
| `docs/STATUS.md` | what is confirmed, what is inferred, what is still guesswork | GFDL-1.3-only |
| `src/eva/reader.py` | the tokenizer - kept as the *oracle* the Rust core is diffed against | GPL-3.0-or-later |
| `src/eva/decoder.py` | the semantic layer: names, units, clamps, per-tag decoders | GPL-3.0-or-later |
| `tools/` | the instruments used to check every claim against 14 real files | GPL-3.0-or-later |
| `tests/` | 81 Python tests, most of them assertions about the plug-in rather than this code | GPL-3.0-or-later |
| `research/` | provenance notes; the third-party files themselves are not in git | CC0-1.0 |

## Building and checking

```
cargo test --workspace                                  # the Rust core
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p evan-format --target wasm32-unknown-unknown
python -m unittest discover -s tests                    # the oracle
python tools/dump.py --check research/samples/*.eva     # tokenize every sample
python tools/framing_golden.py --check                  # goldens still match the oracle
```

Python under `src/` is stdlib-only on 3.9+; the `tools/` that inspect the DLL need
`pefile`, the ones that look at images need `pillow` (`pip install -r
requirements.txt`). The Rust core has **no dependencies**; that is what lets it
build for `wasm32-unknown-unknown` and for anything else without an operating
system.

The real `.eva` files are not in git - they are other people's artwork - so the
corpus tests skip whatever is absent. `research/samples/README.md` rebuilds it.
Four synthetic files (`difc-*.eva`) are committed, so some real bytes are always
checked.

## The core is four functions

```
bytes      -> Stream        framing: the LENGTH table, resync, 'ff' terminator, 'b' resources
Stream    -> Scene          typed records, the six object lists, style inheritance
(Scene, n) -> FramePlan     a display list for one frame, plus the events a host must act on
Scene      -> bytes         byte-exact re-serialisation
```

Nothing in the core has an effect. The `'D'` commands that make the plug-in jump
pages, play a sound through MCI or change the zoom leave it as a
`PlayerEvent` value, because *what to do* about them is the part of the format no
rendered frame has ever confirmed - as data they are testable, as side effects
they are not. An editor gets the same `FramePlan` and the same writer for free.

Three constraints are load-bearing and were set before the first line:
`no_std + alloc`; integers only - and integers mean two different roundings here,
because the plug-in has two: a *derived* point, the third corner of a `'K`', is
`(a + 1 + b) / 2`, while a *blended* one between two key frames divides by 256
truncating, so an exact midpoint falls on the drawn side. A core that used one of
them for both would silently disagree on half of all frames, and floats would
disagree on more; and Shift-JIS text stays `&[u8]`, because a byte-exact writer
must not lose bytes.
Format level is a type, [`Level`], whose every predicate cites the pseudocode line
that motivated it - so "what does level `0x0101` mean?" is answerable from one file
instead of from twelve scattered comparisons.

## Verification, and why there are two implementations

The honest loop here cannot be looking at pictures: the plug-in draws through GDI
and the corpus has no reference renders. What is checkable without them:

* **Byte-exact round-trip.** `Record::encoded()` reproduces the bytes it came from,
  which catches a wrong length table, a wrong field order or a swallowed field on
  every tag the corpus uses - no renderer involved.
* **Differential test against Python.** `src/eva/reader.py` stays the oracle;
  `tools/framing_golden.py` writes its fingerprints to
  `crates/evan/tests/golden/framing.tsv` and `tests/corpus.rs` compares. Two
  implementations of the same rules, not one testing itself.
* **Mutation testing** (`tests/robust.rs`): 2 000 deterministic mutants per small
  file must return `Ok` or `Err` and never panic.
* `cargo fuzz` on framing, for anyone with a nightly toolchain.

## Why the evidence is citations, not screenshots

Every claim points at a line of Ghidra 12.2 pseudocode exported from
`npeva32.dll` Ver. 2.81 (`research/ghidra/decompiled/functions/0x<addr>.c:<line>`),
and says whether an external description agrees - so anyone holding the same DLL
can check the work, and this repository does not have to redistribute the plug-in
or the animations. Where the binary and `difc` or the 9VAe notes disagree, the
binary wins and the disagreement is recorded instead of quietly dropped;
`docs/STATUS.md` keeps that list, along with what this reconstruction deliberately
does not claim: channel order inside inline bitmaps, the pen style that really
reaches GDI, the frames-per-second clock.

## Not a player (yet)

The core reads, explains and round-trips. What blocks a faithful player is not a
format question: the frame rate comes from a `SetTimer` interval pseudocode cannot
read, one colour-fill helper has two indistinguishable forms, and 270 of the 280
inline resources in the corpus have no self-describing header. Those are inputs to
a `Policy` struct at the core boundary, not blockers to the core itself;
`docs/STATUS.md` names the experiments - a 32-bit Windows guest with a debugger on
`CreatePen`, `GradientFill` and `SetTimer` - that would close them.

## Licences

GPL-3.0-or-later for the workspace, with one deliberate exception: the core crate
is **MPL-2.0**, file-level copyleft, so a player or an editor can link it without
inheriting the GPL - MPL is the licence built for statically linked code, which is
what Rust and wasm actually are. The format documentation is **GFDL-1.3-only**
(and you may use it under a later version of that licence at your option);
`README.md` and the synthetic samples are **CC0-1.0**. `REUSE.toml` records all of
it per path, so `reuse lint` is the machine-readable answer.

Third-party material stays third-party: the plug-in, the sample animations and the
two external descriptions are not in git. See `research/samples/README.md` and
`research/prior-art/README.md` for where each came from and how to refetch it.
