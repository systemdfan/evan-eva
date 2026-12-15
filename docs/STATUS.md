# Status

Where this reconstruction of Sharp's EVA (Extended Vector Animation) stands,
what it rests on, and what is still guesswork.

## Verification

| Check | Result |
|---|---|
| `python tools/dump.py --check research/samples/*.eva` | 14/14 files tokenize to `0xff` with `consumed == filesize` |
| `python -m unittest discover -s tests` | 81 tests, all passing |
| `python tools/decode_stats.py` | 8539 records decoded, 0 exceptions, 3432 objects / 4331 attributes / 340 state / 280 resources / 156 ignored |
| `python tools/tag_stats.py` | every tag byte in the corpus has either a dispatcher case or a named "no handler" entry |
| `python tools/terminator_stats.py` | the terminator pair is `ff ff` in all 14 files, and nothing trails it |
| `python tools/framing_golden.py --check` | 14 of 14 golden framing rows agree with `src/eva`, the Python oracle |
| `cargo test --workspace` | 305 tests, all passing: 188 in the core - the framing suite ported from `tests/test_reader.py`, the typed-record suite ported field-for-field from `tests/test_decoder.py`, the scene suite transcribed line-by-line from the dispatcher, the frame-plan suite transcribed line-by-line from the pair walk and the blend, the corpus diffed against `crates/evan/tests/golden/framing.tsv`, the corpus re-encoded byte for byte, 2 000 mutants of every small file per run without a panic, and 49 in `tests/edit.rs` over the record-splicing path and the patch that takes it back; 56 in `evan-view`, which is where the reports, the JSON documents, the SVG's units, the claims a `check` makes and the single report an edit gets are pinned, including the way back it prints, the two shapes of patch that have none, and the host that arrives holding an empty list of changes; 38 in `evan-cli`, including that the usage page still names every switch the parser reads, that a patch the file will not take exits 2 while a patch file that cannot be read exits 3, and that the lines a report printed take the written file back through the same verb at exit 0; and 23 in `evan-wasm`, which is where the boundary's numbers are and where the terminal and the module are proved to print one undo and not two. Every figure here counts the doc tests too: 11 in the core, 3 in `evan-view` |
| `crates/evan/tests/edit.rs` over the corpus | six sweeps over all 8 539 records of the 14 files - replace every record with a byte-exact copy of itself, remove each record in turn, insert a 13-byte `'X'` after every record, and then `invert` a removal, a pair of removals with a record between them, and a removal-plus-replacement-plus-insertion - and every result is what the rule says: the file back byte for byte, one record short and `size` bytes shorter, one record long and 13 bytes longer, walking every time, and the three undo sweeps returning the bytes they started from. `docs/format/editing.md` |
| `evan check` over the corpus | 14 of 14 files exit 0 with `verdict held`, so the terminator, the byte-exact rewrite, the absence of resynchronisation, a declared level and the absence of trailing bytes hold on every file here - and the same 14 answer the wasm module's `check` verb with `"ok":true`, which is the same rule, not a second one: see `evan_view::check` |
| `node crates/evan-wasm/smoke.mjs` | 64 checks per file against a real `--profile wasm` module, through the five exports and nothing else: sizing a document with no buffer, freeing what `eva_alloc` gave, a drawing, a document, an unknown verb, a moment past the end, the sixth verb's bytes - which the script compares with a file it cut out of the sample itself, using only the offsets the module's own `dump` printed - and the way back the module's own edit document printed, which the script hands to the same verb over the patched bytes and expects the sample it started with. All 14 samples, one run each |
| the player, with no browser | `node examples/browser/play.mjs --all` - 478 checks over the fourteen files through the same module `smoke.mjs` asks: the clock's arithmetic (one centisecond is ten milliseconds, a paused clock and a hidden tab move nothing, speed, a loop that carries its overshoot, a seek that clamps), that the frame question is asked once per frame and the drawing once per redraw, that no whole frame is stepped over on any file - which is where the gated frames and the zero-duration page of `docs/format/timeline.md` 11 earn their keep - that a show ends at `totalCs - 1` and stops its own loop, that a long pause moves the show on by nothing, and that the frames a giant step skipped are reported rather than lost. `examples/browser/README.md` |
| the same patch at a terminal and in a page | `evan edit` and the module's verb 5 leave byte-identical files: `evan-wasm/tests/abi.rs` runs one change through `evan_cli::run` and through `evan_wasm::answer` and compares the result, cuts the same `undo` field out of both documents and compares that too, and `crates/evan-view/tests/edit.rs` pins that the two ways a patch comes in - text and a pre-parsed `Op` - make one file. The usage page and the parser are one table, checked the same way |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean, from a cleared cache; the allowed lints are listed with a reason in `Cargo.toml`, and `evan-wasm` restates that list minus `forbid(unsafe_code)` because a pointer crossing a linear memory is the crate |
| `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings` | clean over the four crates, and now a CI step. That is a check rather than tidiness: most of the documentation in the core is a claim about the plug-in with the pseudocode line it came from, so an intra-doc link that quietly stops resolving is a claim nobody can follow any more. Ten had already gone quiet when the step was written - `Builder::create`/`attach`/`prepend`/`inherit` are private, `Stream::consumed` is `Walk::end`, `cast::COUNT` needed no `cast::` in front of it from inside `cast`, `FUN_100101c0` is a Ghidra name with no Rust target, and a link written `[docs/]` never had a target at all |
| `cargo build -p evan-format --target wasm32-unknown-unknown` | builds; the core has no dependencies and no `unsafe` |
| `cargo build -p evan-wasm --target wasm32-unknown-unknown --profile wasm` | builds, 236957 bytes. The profile is a measurement: the same `lto = "fat"`, `codegen-units = 1`, `panic = "abort"` at `opt-level` `z`/`s`/`2`/`3` gave 269278/266146/236957/241162, against 266774 at plain `--release`, so `2` is kept - the flag that optimises for speed makes the smallest file, and the two that optimise for size make larger ones. What the module is made of is `std`'s formatting and panic paths, which is why the size moves at all with a flag that changes nothing about these three crates. An earlier record here said `s` won at 207933 with `2` and `3` identical to it: that was a rejected `--config` override leaving the previous artifact in place, and `Cargo.toml` keeps the lesson next to the profile. The five numbers were taken again after the sixth verb and again after the way back joined its report, and the ordering came out the same each time; `CARGO_PROFILE_WASM_OPT_LEVEL` is how they were passed this time, because a shell that eats the quotes of `--config 'profile.wasm.opt-level="z"'` produces exactly the stale-artifact mistake that record is about |

The Rust record layer makes two claims, and both are checked against every record of
every sample rather than against hand-written expectations: `Body::decode(record).encode()`
reproduces that record's payload byte for byte (8 539 records over 34 tags), and
`encode_stream(&parse(&bytes))` reproduces the file (14 of 14). 156 of those records
are dispatcher no-ops - 146 `'g'` and 10 `'j'` - exactly the tags that reach no case.

The corpus is 14 files: 4 synthetic examples from the `difc` documentation,
`M1O47NPI.eva` (the FlashPoint archive's `000.eva`, level 0x0101) and 9 files
written by 9VAe (level 0x0110, two of them carrying 140 inline resources each).
That is a thin sample for a format with this many optional records: absence of a
tag here is not evidence a writer never emits it.

### What the corpus still asks for

`evan check --json` answers this for every file, and the answer is worth writing down
because it says which open items a reader here would actually meet. Scene-level needs
come from `Scene::unresolved` and are counted per object; `motion-table` is not one of
them, and the table says where it comes from instead.

| need | files | objects | where it shows up |
|---|---|---|---|
| `cast-corners` | 4 - `9vae-stamp`, `9vae-stamp_eng`, `difc-nested`, `M1O47NPI` | 33 | an `'A`' cast between `attr` 12 and 15, whose fourth corner the plug-in leaves at whatever the object already held (open item 5) |
| `command-meaning` | 3 - `9vae-stamp`, `9vae-stamp_eng`, `M1O47NPI` | 41 | a `'D`' command in the family this build stores but cannot execute - codes `6`, `9`, `0x0c`, `0x0f` (`docs/format/records.md`, "Where this leaves the semantics") |
| `motion-table` | — | — | never a scene need: `Item::needs` attaches it to a *frame-plan* item whose node names a graph, so `evan check` cannot report it and `evan frame` can. Measured over every frame of every file here: 1 frame of 85 in `9vae-stamp`, 1 of 85 in `9vae-stamp_eng`, 11 of 36 in `M1O47NPI` (open item 9) |


## How the claims are graded

Every statement in `docs/` carries one of three weights, and the wording says
which:

- **confirmed** — read out of the plug-in's own code, cited as
  `functions/0x<addr>.c:<line>` against `research/ghidra/decompiled/`, which is a
  Ghidra 12.2 export of `npeva32.dll` Ver. 2.81
  (sha256 `9f654c49c15da36a33d007064af13aa851058d94ccb38a158442ad36dee0a4c7`).
- **corroborated** — the binary and one of the two surviving external
  descriptions agree. Those descriptions are archived under
  `research/prior-art/`: `difc/struct.html` (a byte table written against
  evaViewer / `acvi.dll` 1.7, sha256 `e163280402060f3c689d9695b135b062ec2a344644f8a4194bf74612c6d21089`)
  and Danjiro Daiwa's 9VAe / 9svg article, which supplies tag *names*.
- **inferred** — a reading of the pseudocode that no second source confirms.
  `docs/records-objects.md` marks these individually, and its nine "open
  questions" name what is unknown instead of papering over it.

When the binary and an external description disagree, the binary wins and the
disagreement is written down. A few are listed below.

## Settled enough to build on

- **Framing.** On disk a record is `[tag:u8][attr:u8][payload:LENGTH]`; the
  complete `LENGTH` table, the `0x00` resynchronisation, the `0xff` terminator,
  the embedded `ff ff 'N' 00 size:u32be` resource form and the `#` header are
  byte-exact (`docs/format/framing.md`, verified by tests).
- **The record dispatcher** `FUN_10006110`: every tag case, the six object lists
  (`0xe8f` commands, `0xe93` text, `0xe9b` vectors, `0xea3` graphs, `0xea7`
  casts, `0xeab` members), the format level at `0x16c` and the page duration at
  `0x12a4`.
- **Units.** Coordinates are big-endian signed 16-bit in sixteenths of a pixel,
  clamped to ±32000; durations are centiseconds; an angle unit is 1/4000 of a
  degree from level `0x91` and 1/8192 of a degree below it (`2 949 120` a turn,
  not `8192` — the two multipliers in `FUN_100043f0` are radians).
- **Colour and line style.** `'X'` writes 12 bytes = three RGBA colourRefs at
  `struct+0x1a` for a shape and `struct+0x25` for text, where `struct` is the
  object's block at `object+0x1a` (`FUN_100044d0`). The block *begins with the
  attribute byte* - `LENGTH` is 11, so a reader that started at the payload would
  shift all three colours by one (`0x100044d0.c:24-35`). The pen's alpha byte is
  the GDI pen-style index. `'w'` writes `struct+2` (width), `'t'` writes `struct+4`
  (the style bit byte), and below level 0x90 `'t'` re-packs its bits and forces
  `0xe0`. The `difc` pen-style bands (0-25 solid, 26-76 dash, 77-127 dashdotdot,
  128-178 dashdot, 179-229 dot, 230-255 null) match every `'X'` alpha byte in the
  corpus.
- **Copies.** `'F'`/`'U'` take their source index from a b16 in the payload,
  `'s'`/`'u'` from the attribute byte; both then use the attribute again as the
  1-based splice position. Because every new object is pushed at the head of its
  type list, `difc`'s "the Mth from the end" and a walk from the head are the
  same count. `'R`' is the one record whose two indices the level swaps: from
  level 2 the attribute is the splice position and `payload[0]` is the source,
  below it the two change places (`functions/0x10006110.c:773-790`). The corpus
  settles the direction on its own - 1 101 of its 1 148 `'R'` records carry
  `attr == 0`, and a source of 0 resolves to no object at all, so the other
  reading would build almost nothing.
- **`'D'` commands.** The command byte is at `payload[10]`, the four preceding
  b16s are a rectangle, and `attr-11` bytes of tail follow. Names, the level-0
  remap table, the `0x0d`/`0x1b` "number then sticker name" tail grammar and the
  centisecond clamp are all confirmed; see `docs/format/records.md`.
- **`'J'` strings.** `payload[0]` is stored as a byte and `payload[1:]` interned
  as Shift-JIS text; on an `'A'` cast that byte must be 0..2 and selects which of
  its three strings to replace. An attribute below 2 clears the string.
- **`'b'` is opaque.** A `'b'` payload is whatever the paired `'O'` record named:
  PNGs, EVA files and the plug-in's own 31-byte-header / 4-bytes-per-pixel bitmaps
  all occur. This build identifies them by magic number and does not decode
  pixels.
- **A page is a call.** `'P'` returns 1, and the driver reads any positive result
  as the end of its own call: it stores the duration and the page number on a node
  of the show's chain and hands back to the host, which calls again for the next
  page (`functions/0x10006110.c:741-756`, `functions/0x10004d50.c:63`, `:141-161`).
  The next call's container is that node
  (`functions/0x1000eaf0.c:17-28`), so a page begins with a fresh container while
  the six type lists and the level carry straight through, since only opening the
  file clears them (`functions/0x10004a90.c:54-63`). The core reads a whole file in
  one pass, so it plays the host's part: `Builder::open_page` starts the next page
  when a `'P'` closed the last one.

- **Motion.** Per frame, an object takes the keyframe pair it links to
  (`object+0x08` forward, `object+0x0c` backward), interpolates the frame's objects
  point by point, and — only when the drawn side carries a motion record that one of
  the frame's `'Q`' draw items matches, matched on `object+0x26` — replaces the
  weight with a 257-entry table value, using the weight itself as the index
  (`docs/draw-path.md` §5.9, `docs/format/timeline.md` §8). Those two links are the
  *type list's* `chain_next` and `chain_prev` — the same fields
  `docs/records-objects.md` documents for the builders — so a keyframe is nothing
  more than the neighbouring object of the same kind on the same list, and a keyframe
  pair is the object's own two neighbours. The walk expects one *frame* per step and
  gives up when a step is not one frame, which is why a key frame two frames away is
  drawn alone rather than stretched. Interpolation state is a five-word **pair block**
  — two objects, two byte-scaled weights and their complement — and only one of its
  four outcomes computes a weight: the other three copy one object into *both* slots,
  and blending an object with itself is the identity (`functions/0x100101c0.c:85-96`,
  `functions/0x1000b300.c:36-38`). Times inside the plug-in are **centiseconds on
  the node's own clock**: `FUN_1000fac0` stamps each node's start into `node+0x00`
  while summing the durations the `'P'` records carried, and `FUN_100101c0`'s weight
  formula is arithmetic on those stamped values
  (`functions/0x1000fac0.c:80`, `:162-165`; `functions/0x100101c0.c:100-108`). The frame blend
  divides by 256 *truncating*, so an exact midpoint falls on the drawn side
  (`functions/0x1000b300.c:40-41`) — not the round-half a derived point gets from the
  builder. The one-byte tags land on the object
  header, not its data: `'y'` and `'i'` at `H+0x25`, `'z'` sets `H+0x24`, and `'q'`
  writes `H+0x22` clamped to 7 (`functions/0x10006110.c:965-980`). Which objects share
  one motion-graph record is decided by `H+0x25`: the first object carrying a number
  there claims a record and every later object of the same number joins it
  (`functions/0x100050a0.c:742-778`). Style
  inheritance follows the *type lists*, which no page record ever resets, so the
  first object of a page inherits from the newest object of its kind anywhere
  earlier in the file; and the two header bytes fall back to whatever object was
  current when this one was created, which is a different search again
  (`functions/0x10008730.c:29-47`).

- **A frame is a container node.** Frames are not a separate structure: the show's node
  chain is the timeline, one node per `'P'` record, made by the rule in
  `functions/0x10004d50.c:141-161` whose first-page exception means node 0 holds pages 0
  *and* 1. So `frames == pages - 1`, node `j` carries page `j`'s duration and page
  `j + 1`'s drawings, a node no `'P'` ever stamped is held for the allocator's 100
  centiseconds (`functions/0x1000eba0.c:18-22`), and a frame whose gate byte `+0x1b` is
  non-zero adds nothing to the clock and is never what a moment lands on. `plan.rs` is
  the model and `docs/format/timeline.md` the prose; the corpus agrees on all fourteen
  files, where nothing is hidden (`H+0x24` is 0 everywhere, no `'z'` record) and the
  longest file is 86 pages / 85 frames (`python tools/page_stats.py`).

- **One reading, spelled once.** The two front doors print the same words because one function
  writes them: `evan_view::text::reading` is the only place the sentence about *how a file was read*
  exists, and `evan_view::json::file` and `evan_view::json::dump` carry the same fact as a `"read"`
  object. `evan check` and the wasm module's `check` verb are both thin wrappers over
  `evan_view::check::Check`, which is where that stops being a nice thought: while each door kept its
  own list of claims they drifted - one counted a scene with no frames and an assumed level, the
  other did not - so a file could be clean at a terminal and refused in a page. `Check::problems` is
  the exit status and the `"ok"` field, one rule; `Check::notes` is what the file asked for that this
  build cannot do, and changes neither. `crates/evan-view/tests/check.rs` pins both halves, and the
  two places the doors had drifted: bytes past the terminator are a framing problem and *not* a
  rewrite that differs, and a walk that never found the terminator counts its unread bytes once.

## Still open

1. **Inline resources.** `python tools/blob_stats.py` classifies all 280 of them:
   10 match `31 + width * height * 4` (the plug-in's own bitmap form), and the
   other 270 begin with constant 4-byte groups such as `80 80 80 ff` - raw pixel
   planes with no self-describing header. So a `'b'` payload is not one format but
   several, the 31-byte reading only covers the 10, and nothing read so far fixes
   red/green/blue order or what the planes mean. The model used here cannot look at
   pictures, which is why `tools/stamp_ascii.py` prints numeric projections instead.
2. **Time.** Settled since `docs/format/timeline.md`: the plug-in's clock is **centiseconds on the
   file's own timeline**, stamped into each frame node's first word by `FUN_1000fac0` while it sums
   the durations the `'P'` records carried, and the weight a blend uses is arithmetic on those
   stamped values (`functions/0x1000fac0.c:80`, `:162-165`; `functions/0x100101c0.c:100-108`). What
   is *not* recovered is the wall clock: the `SetTimer` interval that fixes frames per second (item
   7) and the speed factor at `doc+0x12ae`, which no recovered function reads. Between them they own
   the one argument `plan_with` still takes. A third needs a running process: `FUN_1001e170`, whose
   two `GradientFill` forms cannot be told apart from pseudocode.
3. **`'A'`'s affine mapping.** The field layout and the three angles are
   confirmed; the order in which they are applied comes from `difc` alone and has
   never been checked against a rendered frame.
4. **`'B'`.** Two b16s whose destination fields are unnamed: the first goes to
   `doc+0x12e0`; the second loses its low byte to a shift right and back left before it
   reaches `doc+0x12e2`. At driver mode 0 the record also writes three fields on the
   struct the reader was handed - `+0x114`, `+0x118`, `+0x11c` - and reading those
   against the file-open path settles what the record can do: `FUN_10004a90` has
   already written `0xffffff`, `1`, `0` there before it reads a byte of the file
   (`functions/0x10004a90.c:31-33`, `:72-75`), so both of `'B`'s "default sets" restate
   the colour and the zero and only the middle byte can change - bit 0 of the second
   word clears the default of 1, and an even word leaves it
   (`functions/0x10006110.c:305-316`). What the byte gates is still open:
   `FUN_10003720` writes it from a host call and hands back the value it replaced
   (`functions/0x10003720.c:21-26`). `difc` instead describes *two* forms of this record
   - a style and a hatch index at `attr 5`, two unnamed words otherwise - but the
   dispatcher branches on the attribute nowhere in this case, so nothing in the plug-in
   can tell them apart. This build decodes the pair it actually reads and claims nothing
   else.
5. **`'K'` on a text object.** The bounds are settled - it always reads two points,
   a third from `attr` 12 up and a fourth above 15, and derives the missing ones as
   `(gp0 + gp1 + 1) / 2` (`functions/0x10006110.c:577`, `:592`) - but between `attr`
   12 and 15 the fourth point is left at whatever the object already held, and the
   exact source registers in `0x10006110.c:607-615` look like Ghidra register mixing,
   so a byte-exact writer should treat that corner as unresolved.
6. **Sound.** The MCI layer (`mciSendStringA`, commands `0x04`-`0x07`) is unmapped.
7. **The timer.** Ghidra never recovered the containing function for the
   `SetTimer` callback; the gap is `0x100228d2`-`0x10022970` and needs
   disassembly rather than pseudocode.
8. **Tags with no handler in this build.** `M` `W` `p` `l` `h` `{` `|` `}` are
   named by 9VAe and skipped by the dispatcher; `g` (146 occurrences, always
   followed by `'L'`) is skipped too. Their meaning is 9VAe's group number and is
   not part of this plug-in's behaviour.
9. **The motion-graph sampler.** A frame node's graph index selects a table, and
   `FUN_1000d130` fills that table by handing `FUN_10001c30` an output address of
   `(int)param_1 + 0x1da` beside the entry count and an out parameter
   (`functions/0x1000d130.c:48-50`). Whether `0x1da` is where the sampled weights begin
   or the cursor they are written through is the one thing standing between this build
   and a remapped weight curve, and the pseudocode supports both readings. Until it is
   settled the core carries `Needs::MotionTable` on any *frame-plan* item whose node names a
   graph — not on a scene object, so `evan check` has no way to report it and `evan frame`
   does: over every frame of every file here it fires on 1 frame of 85 in `9vae-stamp`, 1 of
   85 in `9vae-stamp_eng` and 11 of 36 in `M1O47NPI`, which is the only place this build's
   motion curve is knowingly wrong. `plan` blends linearly across the pair, and the SVG
   backend says so in `data-eva-needs` rather than drawing a curve nobody has confirmed. A
   running process reading the table's entries after opening a file with a `'Q'` record - the
   record whose objects land in list 7 - settles it in one step.
10. **The module's size.** `evan_wasm.wasm` is 236957 bytes, and the profile it is built with
   (`lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `opt-level = 2`) is the smallest of the
   five measured - 269278 at `z`, 266146 at `s`, 241162 at `3` and 266774 at plain `--release`, all
   recorded in `Cargo.toml` and in the table above. That the *biggest* file came from the flag whose
   whole job is making the smallest one says these three crates' code is not what the bytes are: a
   `no_std` core with no dependencies contributes what the reports print, and the rest of the module
   is `std`'s formatting machinery and panic paths, reached through `format!` from `evan_view`.
   Adding the sixth verb moved the artifact from 183281 to 229905 bytes - 47 KiB for one patch
   grammar, one splice and one report - and writing the way back into that report cost 7 057 bytes more, against 229905; the view's text fix later took 5 bytes of it back (item 11) - which is the same finding from the other side: a verb that
   formats is twenty times dearer than a verb that only reads, and the money is in the formatting.
   Shrinking it means feeding less formatting into it - writing the documents through a small
   integer formatter rather than `core::fmt`'s general one is the first step - and nothing here has
   measured what that would save, so the number above is a starting point and not a budget. Nobody
   is loading this module over a slow link yet, which is why it is open work rather than a blocker.
   The measurement is also the one place this repository has caught itself measuring nothing: an
   earlier record here had `opt-level = "s"` winning at 207933 with `2` and `3` the same size, and
   the three identical numbers were a rejected `--config` override leaving the previous build's
   `.wasm` where the next size check would find it. A size that has to be deleted before it is
   rebuilt is a measurement that can silently repeat itself.
11. **A string this build cannot place, and the box it would go in.** Fixed in part: `svg.rs` used to
   close an element the moment it had no geometry, so a kind-3 item lost its colours, its pen width and
   the `data-eva-sjis` the module documentation promised - the string reached no drawing at all. The
   bytes now go out before the geometry test, and the page that found this (`examples/browser/`) prints
   them: over `9vae-06transform` the two strings arrive as `data-eva-sjis="506167652032"` and
   `506167652031203e`, which is `"Page 2"` and `"Page 1 >"` in the file's own bytes. No committed file has
   a text object, so that is the sample that proves it and CI cannot see it.
   What is *not* fixed is where the box comes from, and it is unsettled for a reason worth writing down.
   `Object::box_rect` reads four i16s at `0,2,4,6` behind a kind-3 guard, while `Object::text_metrics`
   reads four at `0x17,0x19,0x1d,0x1f` (`crates/evan/src/scene.rs`) - two accessors that cannot both be
   reading the same field space - and the `'T`' record's own corners sit at body offsets 2 through 9
   (`docs/records-objects.md`, the record `'T'` table, `functions/0x10004290.c:32-33`). Until one of the
   two offset bases is confirmed against the plug-in, drawing a box would be drawing a guess, so
   `Item::bounds` still derives boxes from points, a string has none, and the element carries its bytes
   and no geometry. A host that reads cp932 can place the letters itself; what it cannot get from this
   build is the position. `text_metrics`' four `'H`' words are unverified against a rendered frame for
   the same reason.
12. **Frames no moment reaches.** Three of the fourteen files have frames that are never what a moment
   lands on - frame 0 of `9vae-05munch`, frames 0, 12, 20 and 28 of `M1O47NPI` because they are gated,
   and frame 3 of `difc-nested` because the page that would hold it declares `durationCs = 0`.
   Measured and written up in `docs/format/timeline.md` 11. Their `'D`' codes are therefore never
   turned into `PlayerEvent`s by a moment-driven host: the gate that hides the frame hides everything
   it asks the host to do, and the frame-number entry point `plan::plan_with` is on neither front door.
   Whether the plug-in fired those events at all - a gated frame is a frame the plug-in may have
   skipped the same way - is item 7's question in another form, and only a running process answers it.

## Recorded disagreements

- `difc` documents `'H'` as 11 bytes; the corpus uses 13 and the plug-in reads 13,
  with byte 11 overwriting the shape byte that byte 1 set.
- `difc` documents `'R'`'s two index fields in the opposite order to the plug-in
  for level ≥ 2; the plug-in's order is what the samples were written with.
- `difc` prints `'H'`'s box-shadow value as 33, which is not a single bit. 0x20 is
  the only reading consistent with the rest of that byte.
- The 9VAe tag list is a *writer's* vocabulary and includes records this plug-in
  ignores; it names `y`/`i` as time numbers where `difc` calls `i` the bevy.

## What would settle the rest

- **A live trace.** The guest is on this machine: FlashPoint ships the plug-in installed in a real NPAPI
  host - `C:\Flashpoint\FPSoftware\Netscape4\Communicator\Program\Plugins\npeva32.dll`, 436 224 bytes,
  `FileVersion` 2.8.1.0, the same build the pseudocode came from, beside `netscape.exe` (2 934 864 bytes)
  and `fpnavigator-portable`. So this is now a matter of attaching `x64dbg`
  (`C:\Program Files\x64dbg`) and breaking on `CreatePen`, `GradientFill` and `SetTimer` while a `.eva`
  loads, not of finding a machine. It is the only way to close items 2, 3, 6 and 12, and to confirm the
  pen-style alpha byte really reaches `CreatePen` unchanged.
- **A render-and-diff loop.** Compare a reference player's output against
  `npeva32.dll` drawing into a GDI DC. Without it, motion correctness is untestable.
- **More samples.** FlashPoint's catalogue lists 713 EVA entries but holds content
  for one of them; the rest need `https://fpfss.flashpointarchive.org` mapped by
  sha256 from `update_feed.txt`. Japanese hosts that served the original files are
  unreachable from here, so rare tags and command codes stay unexercised.
- **A disassembly pass** over the timer gap (item 7).

## Reproducing the evidence

```
python tools/dump.py --decode research/samples/M1O47NPI.eva   # records with meaning
python tools/tag_stats.py                                     # tag histogram
python tools/verify_tags.py X t d O                           # numeric predictions
python tools/decode_stats.py -v                               # decode coverage
python -m unittest discover -s tests
python tools/find_fn.py 10006110                              # offline index lookup
python tools/callgraph.py 10006110                            # who calls what
```

The Ghidra export and the real `.eva` samples are deliberately not in git: the
docs cite addresses and line numbers so anyone with the same DLL can regenerate
them, and the samples are third-party works.
