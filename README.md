# EVA - Sharp's Extended Vector Animation, reopened

EVA (`.eva`) is a vector animation format Sharp shipped with its Zaurus PDAs in
the late 1990s. A file is a flat stream of tagged records that a Netscape plug-in,
`npeva32.dll`, played through GDI on Windows and MCI for sound. Nobody published
the format; two partial external descriptions survive, and the plug-in itself is
the only complete statement of what the bytes mean.

This repository reconstructs that format from the binary, documents it, and ships
a Python reader that tokenizes and explains real files.

```
$ python tools/dump.py --decode research/samples/9vae-00wara.eva
   page 0: duration=100cs (1.0s) objects=0
   0x00000c format level  level=272  hex=0x0110
   0x000012 page size  width_px=512  height_px=288  units=8192x4608 (1/16 px)
   ...
   page 1: duration=100cs (1.0s) objects=15
   0x000037 vector object  link=0  count=8  first=5991,2291  ...
```

## What is here

| Path | What it is |
|---|---|
| `docs/format/framing.md` | the byte-exact record stream: lengths, terminator, resync, embedded resources, header |
| `docs/format/records.md` | the tag dictionary - what every record does, with a pseudocode line citation each |
| `docs/records-objects.md` | the object and style structures the records build, field by field |
| `docs/draw-path.md` | how a frame is evaluated and drawn: keyframes, motion graphs, colour, GDI calls |
| `docs/STATUS.md` | what is confirmed, what is inferred, what is still guesswork |
| `src/eva/reader.py` | the tokenizer - the single source of truth for record lengths |
| `src/eva/decoder.py` | the semantic layer: names, units, clamps, per-tag decoders |
| `tools/` | the instruments used to check every claim against 14 real files |
| `tests/` | 80 tests, most of them assertions about the plug-in rather than this code |
| `research/prior-art/` | the two external descriptions, archived, plus a 9VAeLib Objective-C player |
| `research/ghidra/` | the decompilation index; the pseudocode itself is regenerated, not committed |

## Reading it

```
pip install -r requirements.txt        # optional: pefile, capstone, pillow, lz4
python -m unittest discover -s tests
python tools/dump.py --check research/samples/*.eva     # tokenize every sample
python tools/dump.py --decode <file.eva>                # records with meaning
python tools/tag_stats.py                               # what tags a corpus uses
python tools/verify_tags.py X t d O                     # numeric predictions vs corpus
python tools/blob_stats.py                              # classify inline resources
```

`src/` is stdlib-only and works on any Python 3.9+; the `tools/` that inspect the
DLL need `pefile`, and the ones that look at images need `pillow`.

## Why the evidence is citations, not screenshots

Every claim points at a line of Ghidra 12.2 pseudocode exported from
`npeva32.dll` Ver. 2.81 (`research/ghidra/decompiled/functions/0x<addr>.c:<line>`),
and says whether an external description agrees. That way anyone holding the same
DLL - it ships inside FlashPoint's archive - can check the work, and the
repository does not have to redistribute either the plug-in or the sample
animations, which are other people's art.

Where the binary and the external notes disagree, the binary wins and the
disagreement is recorded instead of quietly dropped. `docs/STATUS.md` keeps that
list, along with the things this reconstruction deliberately does not claim:
channel order inside inline bitmaps, the exact pen style that reaches GDI, and the
drawing order of background layers.

## Not a player (yet)

`src/eva` reads and explains; it does not render. The two things that block a
faithful player are not format questions: the frame rate is set by a `SetTimer`
interval that pseudocode cannot read, and one colour-fill helper has two forms
that only a running process can distinguish. `docs/STATUS.md` names the
experiments - a 32-bit Windows guest with a debugger on `CreatePen`,
`GradientFill` and `SetTimer` - that would close them.
