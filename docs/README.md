# EVA format documentation

Reverse engineering of **EVA — Extended Vector Animation**, Sharp's vector
animation format, against `npeva32.dll` Ver. 2.81 (the 32-bit NPAPI plug-in that
played `.eva` files in 1990s browsers). Everything here is derived from that
binary plus a corpus of real files; nothing is copied from an unattributed
specification.

> EVA / Extended Vector Animation is a format introduced by Sharp; this project is an independent implementation and is not affiliated with or endorsed with Sharp.

These documents are `GFDL-1.3-only` ([`../LICENSES/GFDL-1.3-only.txt`](../LICENSES/GFDL-1.3-only.txt)),
and you may use them under a later version of that licence at your option. The
implementation they describe is `crates/evan/` (`MPL-2.0`); the Python one in
`src/eva/` is the oracle the Rust core is diffed against, and
`crates/evan/tests/golden/framing.tsv` is where the two are forced to agree.

Read in this order:

| document | what it answers |
|---|---|
| [format/framing.md](format/framing.md) | how the bytes are laid out: header, `tag attr payload`, the `LENGTH` table, byte order, units, the terminator, the format version |
| [format/records.md](format/records.md) | what each of the 60 tag bytes *does* at the dispatcher level: which list it fills, which fields it writes, which tags are ignored |
| [records-objects.md](records-objects.md) | byte-level layout of every record's payload, and the object kinds and struct fields the records build |
| [format/timeline.md](format/timeline.md) | what a frame *is*: pages as calls, the node chain and its clock, the key-frame pair walk, the weight formula and the blend |
| [draw-path.md](draw-path.md) | how a frame is evaluated and painted: keyframe links, motion graphs, style inheritance, the GDI calls |
| [format/editing.md](format/editing.md) | how a file is changed without being rewritten: the three record splices, what moves and by how much, the patch grammar, what a patch refuses |
| [STATUS.md](STATUS.md) | what is known, what is inferred, what is still open |

Two rules explain most of the format:

1. **A record is `tag:u8 attr:u8 payload:LENGTH(tag,attr)`** with big-endian
   integers, and `LENGTH` comes from the tag and the attribute byte — never from a
   stored length. Lowercase tags take `LENGTH = 0` and carry their whole argument
   in the attribute byte, which makes the commonest records in a real animation
   two bytes long.
2. **Records build objects in typed lists, and attribute records patch the object
   that was created last.** The current object's kind decides whether an
   attribute record does anything at all, so a record's meaning depends on the
   records before it.

## Evidence

Citations such as `disp:741`, `functions/0x10004670.c:45-47` or `cmds:130-152`
point into the exported Ghidra pseudocode in
[`research/ghidra/decompiled/`](../research/ghidra/decompiled/) — 942 functions,
regeneratable from the shipped DLL with the steps in
[`research/ghidra/README.md`](../research/ghidra/README.md). That directory is
gitignored because it is generated; a citation is therefore reproducible from the
target's SHA-256 rather than from the committed text.

Tools to check any claim in this tree:

```
python -m unittest discover -s tests      # the parser's contract
python tools/dump.py --check research/samples/*.eva
python tools/dump.py --decode <file.eva>  # records with their meaning
python tools/tag_stats.py                 # which tags real files use
python tools/verify_tags.py X t d O       # numeric predictions vs the corpus
python tools/decode_stats.py -v           # what the decoder could not say
python tools/blob_stats.py                # classify the inline 'b' resources
python tools/d_commands.py                # the 'D' command-code histogram
python tools/terminator_stats.py          # what the 0xff terminator's second byte is
python tools/page_stats.py                # every page: duration, objects, kinds
python tools/brace_depth.py <dump.c> 700 800   # the real block structure of a dump
python tools/callgraph.py --callers FUN_10006110
python tools/show_records.py -t D -n 5 research/samples/9vae-stamp.eva
python tools/find_fn.py 0x100228e0        # which function covers an address
python tools/pe_at.py 0x10060094          # raw bytes behind an address
```

The Rust core re-checks the framing and record-layer claims against the same files -
every record re-encoded to the bytes it came from, and every file rebuilt through the
writer:

```
cargo test --workspace                    # unit, corpus and mutation tests
cargo clippy --workspace --all-targets -- -D warnings
cargo doc --workspace --no-deps           # RUSTDOCFLAGS=-D warnings, as CI sets it
cargo build -p evan-format --target wasm32-unknown-unknown
python tools/framing_golden.py --check    # regenerate the goldens from src/eva
```

## Samples

| file | origin | why it matters |
|---|---|---|
| `9vae-*.eva` (9) | [`dnjiro/9VAeLib`](https://github.com/dnjiro/9VAeLib) `ios/QvaeLib/data/*.evd`, BSD-style licensed by 9VAeLab | written by a *modern* EVA editor (9VAe) at level `0x0110`; the only real files reachable from this machine |
| `M1O47NPI.eva` | FlashPoint's archive, entry `-秘密-` (`www4.plala.or.jp/FACTORY/kyara-tabako.htm`), stored as `000.eva` inside its content zip | a real 1990s production file, 30 KB, 3087 records, level `0x0101`, and it loads a companion file with `'O'` |
| `difc-*.eva` | the surviving difc opcode notes, reconstructed | synthetic files that exercise specific tags |

`research/samples/` is gitignored (third-party bytes), but every number quoted in
these documents is reproducible with the tools above.
