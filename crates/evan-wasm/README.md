# evan-wasm

EVA (Extended Vector Animation) in a wasm host: bytes in, one document out. The module is the
same reader and the same drawing code `evan` the command line uses, so a page and a terminal
looking at one file cannot disagree about it.

EVA / Extended Vector Animation is a format introduced by Sharp; this project is an
independent implementation and is not affiliated with or endorsed with Sharp.

## Build it, load it

```sh
rustup target add wasm32-unknown-unknown
cargo build -p evan-wasm --target wasm32-unknown-unknown --profile wasm
# target/wasm32-unknown-unknown/wasm/evan_wasm.wasm, 236957 bytes
```

A whole host in fifteen lines, run against a real build of the module:

```js
// A whole host in fifteen lines, for the crate README.
import { readFileSync } from 'node:fs';
const { instance: wasm } = await WebAssembly.instantiate(
  readFileSync('target/wasm32-unknown-unknown/wasm/evan_wasm.wasm'));
const memory = () => new Uint8Array(wasm.exports.memory.buffer);

function call(verb, moment, flags, file) {
  const from = wasm.exports.eva_alloc(file.length);
  memory().set(file, from);
  const need = wasm.exports.eva_run(verb, moment, flags, from, file.length, 0, 0);
  const into = wasm.exports.eva_alloc(need);
  wasm.exports.eva_run(verb, moment, flags, from, file.length, into, need);
  const text = new TextDecoder().decode(memory().subarray(into, into + need));
  wasm.exports.eva_free(from, file.length);
  wasm.exports.eva_free(into, need);
  return text;
}

const file = readFileSync('research/samples/difc-zoom.eva');
console.log(JSON.stringify(call(3, -1, 0, file)));
console.log(call(4, 40, 0, file).split('\n').slice(0, 6).join('\n'));
```

```console
$ node host.mjs
"{\"eva\":1,\"verb\":\"check\",\"file\":\"\",\"size\":93,\"name\":\"EVA-Sharp \",\"recordsFrom\":12,\"read\":{\"driverMode\":0,\"hasContainer\":true},\"level\":256,\"levelDeclared\":true,\"readAt\":256,\"walk\":{\"status\":\"end\",\"records\":10,\"resyncs\":0,\"consumed\":93,\"fileSize\":93,\"trailing\":0},\"rewrite\":\"byte-exact\",\"scene\":{\"pages\":3,\"objects\":4,\"frames\":2,\"totalCs\":500},\"dropped\":{\"total\":0,\"noTarget\":0,\"unresolvedSource\":0,\"rejected\":0,\"unknownGroup\":0,\"shortFlagRuns\":0,\"shortContinuations\":0,\"unmodelled\":0},\"needs\":[],\"notes\":[],\"problems\":[],\"ok\":true}\n"
read     as driver mode 0, with a container to attach objects to
shown    at 40cs on the show's clock: frame 0, 40cs into its 250cs hold
frame 0   start 0cs   hold 250cs (2.5s)   40cs into it
hidden 0   cut links 0
draw list, 2 items
    0  shape       named=0     drawn=0     toward=3     pair        weight   40 toward/216 drawn, 8 points blended 0,0,2880,3840 left,top,right,bottom, fill #ff8080 #80ff80, pen #8080ff, pen width 64
```

## The five exports

| export | what it is for |
| --- | --- |
| `eva_abi() -> u32` | the shape of these five. Ask first; a module answering `2` is not a module a host built against `1` should read |
| `eva_version(out, out_len) -> usize` | the module's version, `0.1.0` today |
| `eva_alloc(len) -> pointer` | bytes for a file to be written into, or null |
| `eva_free(pointer, len)` | the block, handed back |
| `eva_run(verb, moment, flags, in, in_len, out, out_len) -> usize` | one verb over one file; the answer is the number of bytes the document needs |

`eva_run` is the whole interface. It is `snprintf`-shaped: call it with `out_len` of `0` to be
told how big the document is, allocate that, call again. Nothing here hands back a pointer the
caller cannot size, a document is never NUL-terminated, and a length is always the return value.

## The numbers

A verb is an index, a moment is an `i32` count of centiseconds on the show's clock (`-1` means
the first frame), and the switches are bits:

| | verb | | bit | switch |
| --- | --- | --- | --- | --- |
| `0` | `info` | | `1 << 0` | `--json` |
| `1` | `pages` | | `1 << 1` | `--svg` |
| `2` | `dump` | | `1 << 2` | `--no-container` |
| `3` | `check` | | `1 << 3` | `--body` (`dump`) |
| `4` | `frame` | | `1 << 4` | `--alpha` (`frame`) |
| `5` | `edit` | | `1 << 5` | `--points` (`frame`) |
| | | | `1 << 6` | `--bounds` (`frame`) |
| | | | `1 << 7` | `--named-only` (`frame`) |
| | | | `1 << 8` | `--output` (`edit`): the patched bytes, not a report about them |
| | | | `1 << 9` | `--self-test` (`edit`): write every record over itself |
| | | | top byte | `--driver-mode`, which is a byte the plug-in's dispatcher is handed |

The sixth verb reads its `in` buffer as three things rather than two: a patch, the `0x00` that ends
it, and the file. A patch line is printable ASCII, so the first zero byte is an unambiguous boundary
and a host has nothing to count:

```js
function patch(file, text) {
  const head = new TextEncoder().encode(text);
  const both = new Uint8Array(head.length + 1 + file.length);
  both.set(head, 0);
  both[head.length] = 0;
  both.set(file, head.length + 1);
  return both;
}
const patched = call(5, -1, 1 << 8, patch(file, 'remove 0x19'));  // the file, one record shorter
```

`1 << 8` is the only way to get bytes out of this module, and it is answered with the report instead
when the run's own claims did not hold: bytes the report calls wrong are not a file to hand to a
visitor. A self-test never answers with bytes at all, because the file it makes is the file it was
given.

An edit's answer carries the way back with it - the report's `undo` line, the document's `undo` field
- and there is no flag for it and no seventh verb, because it is a fact about the change list rather
than something extra to ask for. It is spelled as patch text, so an undo button is one more call at
this verb, over the bytes the page holds now:

```js
const asked = patch(file, 'remove 0x19');
const made = JSON.parse(new TextDecoder().decode(call(5, -1, 1, asked)));    // the document
const back = call(5, -1, 1 << 8, patch(patched, made.undo.patch));           // `file`, again
```

`patched` there is the file from the snippet above, and `smoke.mjs` makes exactly this call over all
14 samples and compares what comes back with the bytes it started with. The offsets in an undo are
counted in the patched file, not in the one that went in, which is the one thing a page cannot work
out for itself: a change that altered a record's length moved every byte behind it. A patch the
format has no undo for answers `undo` as a `why` holding the kernel's sentence, and a self-test
answers it as `null`, because it changed no file - and neither moves `"ok"`, since the patch applied
and the result walks either way.

Four differences from the command line are deliberate, and each is checked by `smoke.mjs`:

- `check` answers with its document whether or not `--json` was sent. A host asking whether to
  believe a drawing wants a field to branch on, not a column of prose.
- `--json` and `--svg` together are a command line `evan` refuses; here JSON wins.
- A moment past the end of the show is a document carrying `"error"`, not a trap and not the
  zero-length answer a host would read as an empty frame.
- A patch this module will not take is answered with `"error"` and the line that was refused, at the
  same call and the same length any other answer costs. The verb's grammar lives in the core, so the
  sentence is the one `evan edit` prints: a host that shows its own words over a refusal would be a
  second grammar to keep honest, and the one the file's owner is holding is the other one.

Everything a file asks for that this build cannot yet draw is a `needs` entry and a line under
`"notes"` rather than a failure, in both shapes, for the same reason `evan check` keeps it out of its
verdict: nearly every real file wants a gradient or a font, and a document that said `"ok":false`
about all of them would tell a host nothing. What does change `"ok"` is what this build's own reading
can get wrong - a walk that stopped early, a byte dropped to resynchronise, a level nobody declared,
a rewrite that comes back different, a scene with no frame to draw - and those are the claims
`evan_view::check` makes for both front doors, so the field a page branches on and the exit status a
build script checks are one rule and not two.

## What was checked, and by what

- `tests/abi.rs` — 23 tests over the meanings of the numbers, calling `run` directly with bytes
  in a slice. It also asserts `evan_wasm::DEFAULT_LEVEL == evan_cli::DEFAULT_LEVEL`, which is the
  only reason two crates that never link each other cannot drift apart on how to read a file
  that never declared a level. One of the 23 runs the same patch through `evan_cli::run` and through
  `answer` and compares the two files byte for byte, which is the whole reason the boundary has one
  grammar rather than one per door.
- `smoke.mjs` — 64 checks per file through the exported boundary against a real `--profile wasm`
  module: that a pointer this module handed out can be written from outside, that a length asked for
  with no buffer is the length that comes back, that every verb answers, that all 14 samples in the
  repository answer `check` with `"ok":true` and `"rewrite":"byte-exact"`, and that the sixth verb's
  `1 << 8` answer is byte-identical to a file the script cut itself out of the sample using only the
  offsets the module's own `dump` reported. It also takes the way back the sixth verb's document
  printed, hands it to the same verb over the patched bytes, and expects the file it started with -
  which is the check a page with an undo button would fail. It takes a module and a file, so any
  file can be asked.

  ```sh
  node crates/evan-wasm/smoke.mjs                       # the module and sample it expects
  node crates/evan-wasm/smoke.mjs path/to/evan_wasm.wasm my.eva
  ```

- `examples/browser/play.mjs` - what a *host* owes the answers. It is not this crate's test and does not
  import it: it loads the same `.wasm` through the same five exports and asks when a show's moments
  should be looked at, how often, and what a fast-forward loses. 478 checks over the fourteen files, with
  no browser and no `requestAnimationFrame` anywhere near it. `examples/browser/README.md` says what the
  page decides for itself, which is mostly the clock this crate has never claimed to know.

## What this crate deliberately has no

No `wasm-bindgen`, no `web-sys`, no `serde`, no JS glue generated by anything: two dependencies,
both in this repository, and the boundary is five `extern "C"` symbols a host can declare without
a toolchain in the middle. No handle, no context, no callback - a long-lived object across the
boundary would have to be freed by a host that may never free it, and a callback would mean this
module depends on functions it cannot check exist. So every call starts from the bytes: there is
no state here to leak, and a page can draw a hundred frames without owning anything between two
of them.

The module is 236957 bytes at `--profile wasm`, and that profile is a measurement rather than a
default: the same `lto = "fat"`, `codegen-units = 1`, `panic = "abort"` was tried at `opt-level` of
`z`, `s`, `2` and `3` against plain `--release`, and gave 269278, 266146, 236957 and 241162 against
the 266774 plain `--release` gives. `opt-level = 2` is the smallest of the five and `z` is the
biggest, which is what it looks like when the bytes are `std`'s formatting and panic paths doing the
same work through different intrinsics rather than linkage. So the way to shrink the file further
is to feed less formatting into it, and `docs/STATUS.md` keeps that as open work with these numbers
in it. Each of those five was measured after deleting the artifact and checking the build's exit
status: an earlier record here had `s` winning because a failed build had left the previous `.wasm`
in place, and three identical sizes in a row was that failure rather than a finding. The same five
builds before the edit verb was added were 215239, 208275, 183281 and 187659 against 209570 - the
whole patch grammar, the splice and the report it prints cost about 47 000 bytes - and the five
taken again after the way back was written into that report cost 7 057 more - a tenth of what the
grammar itself cost, which is what it looks like when the counting is arithmetic and only one more
line of text is formatted. That whole sum is why `docs/STATUS.md` lists the
module's size as open work rather than as done.

## Reading order

`src/lib.rs` for the five exports and what each verb answers, `tests/abi.rs` for the meanings of
the numbers, `smoke.mjs` for the boundary from the host's side.

## Licence

GPL-3.0-or-later, like `evan-cli`. The two crates behind this one - `evan-format` and
`evan-view` - are MPL-2.0, so a host that needs a different licence for its own module can link
those and write its own boundary; this one exists so the module and the command line stay one
implementation.
