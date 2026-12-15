# Editing an EVA file

Status: **this build's own rule.** `npeva32.dll` only ever reads a file — there is no
write path in the binary to recover, so nothing here claims to be what Sharp's own
tools did. What *is* recovered is the constraint a changed file has to satisfy,
because it is the same framing the plug-in reads (`docs/format/framing.md`), and that
constraint is what this page describes, what `crates/evan/src/edit.rs` implements and
what `crates/evan/tests/edit.rs` pins on all fourteen samples.

The rule is `evan_format::edit`: `(bytes, changes) -> bytes`, no side effects, and the
same module turns that around as `(bytes, changes) -> changes` so a host can undo what it
applied. `evan edit` and the wasm module's sixth verb are both thin wrappers over them,
and neither has a rule of its own — the same reason `check` is in `evan_view`
(`docs/STATUS.md`, "One reading, spelled once").

## The unit is a record, and its address is its offset

```
record := tag:u8 attr:u8 payload:LENGTH(tag, attr)      framing.md
```

A change names a byte offset, and that offset has to be one the walk stopped at —
`Record::offset` from `evan_format::parse`, which is also `Object::offset` for the
object that record created and the number `evan dump` prints in its first column.
One number, three names, no translation table to drift.

There is no "object 4" to point at, because EVA has no object 4. An object's number
is its position in a 1-based walk of its type list
(`functions/0x10004020.c:26-38`, `docs/records-objects.md`), so the *only* stable
address in a file is a byte position. That is also the price of this design, and
§"What a patch does not do" is about it.

## The three changes

| change | what it does | what it costs |
|---|---|---|
| `remove <offset>` | takes the record out | `-(2 + LENGTH)` |
| `replace <offset> <tag> <attr> <body>` | writes over the record, all three of its parts | `±Δ(2 + LENGTH)` |
| `insert-after <offset> <tag> <attr> <body>` | puts a new record immediately after it | `+(2 + LENGTH)` |

`LENGTH` is the framing table (`dispatcher:74-108`, reproduced by
`evan_format::payload_length`), so the size of a change is decided by the bytes of the
new record and never stated separately. There is deliberately no length field in a
patch: a patch that could name a length other than its own payload's would be two
facts about one record, and only one of them can be true.

`insert-after` is the interesting one, because it is the one the format actually
offers. A record does not address an object: `"'X` at this point in the stream", and
every object created after it inherits. So "make the third shape red" is not one
operation in EVA, and an editor that pretends otherwise will write a file the plug-in
reads differently from the way the editor's own preview does. `replace` covers the
cases where a record's own fields are the thing to change — a `'P`' duration, an `'I`'
page size, an `'X`' colour that every later object should have inherited anyway.

## What moves

Nothing but the splice point and the bytes after it.

* **The header is copied byte for byte**, not re-rendered. The producer's name bytes
  are the producer's (`open:33-100` reads only the first three), and an offset that
  names a header byte names no record, so it is refused rather than silently applied.
* **The bytes between records are copied byte for byte.** Those are the `0x00` bytes
  the walk dropped to realign (`dispatcher:77-88`), and they belong to the file rather
  than to either neighbour: a removal never takes one with it. `crates/evan/tests/edit.rs`
  pins this on a file with a resynchronisation byte.
* **The terminator and everything after it is copied byte for byte** — the second
  terminator byte whatever it was (`terminator_stats.py`: `ff ff` in all fourteen, and
  9VAe's own `ff 00` reads too), and any trailer a writer appended past it. A patch
  cannot name a trailer byte, because the walk never stopped there.
* **Every later record keeps its exact bytes** and shifts by the sum of the changes
  before it. That is what makes a patch safe to reason about: `replace` is the only
  change that can be made in place, and its offset is the one number in a patch that
  means the same thing before and after it.

## What is checked, and in which order

The order matters, because the first refusal a person sees is the one they get to fix.

1. **Does the offset name a record?** Every change is matched against the walk before
   anything is written. An offset that names no record is `NotARecord`, even when it is
   a legal byte in the middle of a blob — a change that silently did nothing is worse
   than one refused.
2. **Does any record get two of the same kind of change?** `Overlap`. One change may
   *write* a record and one may *add a record behind it* — an object record with its
   style after it is how EVA spells "and this one is red", so the pair is the format's own
   idiom and the shape an undo of "change this record and delete the one after it" arrives
   in. Two that write it, two that follow it, or a record both removed and followed are a
   patch that only the order of its lines could settle, and a patch has no line order.
3. **Is each new payload the length its own tag and attribute promise**
   (`dispatcher:74-153`)? The table for every tag but one; for `'b'` the inline header,
   which is the one length the table does not know.
4. **Does the result walk, with the record count the patch promises?** The last check
   is the whole file re-read with the same parser that read the original.

Step 4 is a backstop rather than the working check: steps 1-3 catch everything the
tests can name, and the two refusals that survive from step 4 (`Framing`,
`WrongRecords`) exist so that a future gap in steps 1-3 comes out as a refusal instead
of as a corrupted file.

## The refusals

`EditError`'s `Display` is what both front doors print. It is the one sentence this
project has about a refused patch, which is why it lives on the kernel's enum and not
in either door.

| refusal | what it stopped |
|---|---|
| `Format` | the bytes never walked, so there is nothing to change. The framing's own refusal, passed through |
| `NotARecord` | an offset the walk did not stop at — a header byte, a byte inside a payload, a byte past the end |
| `Overlap` | two changes that both write one record, two that both add a record after it, or a record removed and another added behind it. A record written once and followed once is not a refusal |
| `WrongLength` | a payload that disagrees with the framing table's row for its tag and attribute |
| `WrongEmbeddedSize` | a `'b`' payload whose inline `size` does not describe the bytes after it. `claimed` is the number in the header and `found` the number that was there, and the equality is exact: the walk's body for `'b`' is the marker, the size and *exactly* `size` bytes (`dispatcher:118-153`) |
| `NotEmbedded` | a `'b`' body that does not begin with `ff ff 'N' 00` |
| `Framing` | the patched bytes did not walk. Only step 4 can report this |
| `WrongRecords` | the patched bytes walked to a different number of records than the patch adds and removes. Only step 4 can report this |

## Order carries no meaning

The walk is over records in file order, and each change is matched where its record is
met, so `--remove 0x20` before `--insert-after 0x16` is the same patch in the other
order. Offsets in a patch are always offsets *in the file as it was read*: a patch
never refers to a position in the result, because the result is what the patch is for.

One offset may carry two lines, and this section survives it: `replace 0x16` and
`insert-after 0x16` in either order writes that record and hangs the new one behind it,
because the two lines do different things and neither has to know about the other. What
would break the rule is two lines doing the *same* thing at one offset, which is why
`Overlap` refuses exactly that.

## Undo, and the two patches that have none

`insert-after` and then `remove` is always the identity. `remove` and then
`insert-after` is the identity for every record except a file's **first**: with it gone
there is no earlier record to name, so the bytes come back *after* what is now first.
The result is a legal file — `apply` checks that, and only that — with two records the
other way round.

`edit::invert` is that reasoning turned around: `(bytes, patch) -> patch`, a patch for
the *changed* file that writes back what was in it. It is worked out from the original
bytes and the change list rather than by diffing two files, because a patch that changed
one record's length moved every byte behind it and a diff would have to decide which
records moved and which were written over. Here nothing has to be decided: the change
list already says which record was touched, and the original bytes still hold what was
in it.

Two shapes of patch have no undo, and they are the same reason twice — the format's only
way to put a record back is *after a record that is in the file now*, and one change may
write a record once:

| refusal | when |
|---|---|
| `FirstRecord` | the patch removed the file's first record, and nothing is left in front of it to name |
| `AdjacentRemovals` | the patch removed two records that followed one another, so both copies would come back after the same surviving record |

A run of removals is undone one step at a time, earliest first: every single removal has
an undo, and the earliest one names a record that no later removal moved. That is a
recipe and not a function, because the undo of a pair is *not* the union of the undos of
its halves — those are counted in different files. `tests/edit.rs` runs the sequence. It
is also why a repair tool keeps the bytes it removed next to the patch, which is the undo
that never fails.

Two more things about a round trip are pinned rather than assumed:

* **The padding between records is the file's, not the record's.** `apply` copies the
  `0x00` bytes the walk dropped between two records *before* the record they were in
  front of, so a record that comes back lands in front of the padding that used to be
  behind it. The records come back identical and in order; the padding has moved. No file
  in the corpus has a resynchronisation byte, which is why every corpus round trip is
  byte-exact and why the test that hand-writes one asserts the weaker thing.
* **An undo naming a byte the changed file's walk does not stop at is a bug, not a
  refusal to argue with.** `invert` runs `apply` first — a patch that never applied has
  no changed file for an undo to name offsets in — and then checks every offset it
  counted against the walk of the bytes that came out, before handing anything over.

Neither door has an undo switch, and the module has no flag bit for one: the way back is a
line of the report every edit already prints. `undo` says how many changes it holds and that
their offsets are counted in the patched file, and the lines themselves come under it in the
canonical spelling; the document carries the same facts as an `undo` field holding either a
`patch`, or a `why` with the kernel's own sentence when the format cannot say the way back,
or `null` for a self-test, which changed no file. A refusal belongs to the change list and
not to the patch, so it moves neither the `problems` a report lists nor the exit code: taking
out a file's first record applied, walked and exited 0 while saying the way back was none of
its own. One spelling for two doors is the whole reason this is a line of a report rather than
a seventh verb: a page that worked its undo out in JavaScript would be a second undo rule, and
the two would drift in the one place nobody thinks to check until somebody reaches for the way
back in a panic.

`evan edit --self-test` is the one-command version of the first sweep below: it patches
every record with a copy of itself and requires the file back byte for byte, which is a
fast answer to "is this file's framing as stable as this build assumes?" It writes
nothing: `--self-test` refuses `-o`, because the file a self-test makes is the file it
was given. `--json` carries the answer as `"selfTest":"byte-exact"`, which is the field
a script sweeping a directory of files branches on.

## What a patch does not do

Four limits, and none of them is an oversight.

1. **It does not renumber.** A record that copies an object names its source by
   1-based position in a type list (`'F`' `'s`' `'U`' `'u`' `'R`' —
   `functions/0x10004020.c:26-38`, `functions/0x10006110.c:773-790`), and inserting a
   record that creates an object shifts every later number. Re-numbering them would be
   a guess about what the dispatcher counts, and for `'D`' tails that guess is still
   open work (`Needs::CommandMeaning`), so the kernel splices and says so. An editor
   that inserts an object has to decide whether the file's own numbers still describe
   the picture it means, and that is a question about scenes,
   not about framing.
2. **It does not know levels.** Nothing in the framing table or the splice depends on
   the level byte, so a patch applies the same way at `0x0100` and `0x0110`. What the
   bytes *mean* does depend on it — an `'R`' swaps its two indices across that line —
   so `evan edit` prints the level it read, and a patch reviewed at the wrong level is
   a patch reviewed at the wrong meaning.
3. **It does not re-encode anything else.** `encode_stream` writes a stream out of the
   records it was given and drops the trailer and the resynchronisation bytes; a patch
   that went `bytes -> stream -> bytes` would lose both. `apply` splices raw bytes for
   exactly that reason, and `Writer` stays where it is: for rebuilding a file from a
   scene, not for changing one.
4. **It does not promise the picture you wanted.** The scene, the frame plan and the
   drawing are all read *from* the bytes, so the only honest claim a patch can make is
   the one it does make: the result walks, and here is how. `evan_view::check::Check`
   over the result is the same check `evan check` runs, and `evan edit --report` is the
   switch that runs it over the bytes the patch made: the same lines, added to the edit's
   own two lists, so a finding about the result moves the verdict and the exit code
   exactly as it would have moved them before the patch.

## The patch as text

One line per change, and the same grammar in both doors, so it lives in the kernel
(`evan_format::edit::spec`) rather than in either: two doors that each parse their own
dialect drift, and the drift is invisible until a patch works in one and not the other.

```text
<line>    ::= <verb> <offset> [ <tag> <attr> <body> ]
<verb>    ::= remove | replace | insert-after
<offset>  ::= 0x00000010 | 16
<tag>     ::= 'L' | L | 0x4c
<attr>    ::= 0x04 | 4
<body>    ::= 014000f0 | -
```

A line whose first character is `#` is a remark; `#` is only a remark in that one
position, because `'#'` is the format's own first byte and a legal tag — `replace 0x0
'#' 0 -` is a change. A body of `-` is empty. A tag is accepted in three spellings
because a person at a shell and a program holding the byte are not writing the same
thing; `render` prints one of them, and every report in this project prints that one.

```text
# the page size this file declares is wrong for the monitor it is meant for
remove 0x00000016
insert-after 0x0000000c 'X' 11 014000f000000000000000
```

`evan_format::edit::spec::render` writes the canonical spelling of any patch, so a host
that sent a sloppy one can read back the one that was applied. Both doors read and print
this grammar rather than a dialect of their own.

## Both doors, and what each one adds

| | `evan edit` | the module's verb 5 |
|---|---|---|
| one change | `--remove 0x16`, or `--replace 0x10 --tag I --attr 4 --payload 014000f0` | the same words as a line: `replace 0x10 'I' 4 014000f0` |
| several | `--patch FILE`, or `--patch -` for standard input | one buffer: the text, a `0x00`, the file |
| every record, written over itself | `--self-test` | `1 << 9` |
| `check` over the result | `--report` | ask verb 3 with the bytes you were handed |
| the patched bytes | `-o FILE` | `1 << 8` |
| the document | `--json` | `1 << 0` |

The one-shot switches are not applied on their way past `main`: `spec::one` joins them
into one line of the grammar above and hands it to the same parser, so `--replace 0x10
--tag L --attr 4 --payload 014000f0` at a terminal and that line in a file cannot come
to mean two different things. Two change switches on one command line are refused rather
than merged, because which one was meant is not this program's to choose; two changes are
a `--patch` file. A patch line is printable ASCII, which is why the module can split its
one buffer at the first `0x00` - and why a file sent to verb 5 with no patch in front of
it is refused by name instead of being read as one.

`1 << 8` is the only way to get bytes out of the module, and it answers with the report
instead of the file when the run's claims did not hold: bytes a report calls wrong are
not a file to hand somebody. A self-test hands back no bytes at either door, for a second
reason - the file it makes is the file it was given, and writing that back would look like
a change.

| exit | `evan edit` when |
|---|---|
| 0 | the patch applied, and every claim about the result held |
| 1 | a claim about the result did not hold - the number `check` uses for the same finding |
| 2 | the command line was refused, or the patch was read and refused: the file is fine and what was asked of it was not |
| 3 | the file could not be read, or the patch file could not |

`-o` writes before the verdict is formatted, so a run that exits 1 has still left a file.
That is deliberate: the person who has to learn that the result is wrong is the person who
wants to open it in a hex editor, and the report names the offset the claim is about. What
this verb will not do is answer `-o` with a report - the one place in the program where
`-o` does not mean "put the report there", and the reason the change switches are refused
on the five verbs that have no bytes to hand back.

## Where this leaves the corpus

`crates/evan/tests/edit.rs` runs six sweeps over all fourteen files, and they are the
part of the test suite that could have found a real problem rather than a bug:

| sweep | over | result |
|---|---|---|
| replace every record with a byte-exact copy of itself | 8 539 records | 14 of 14 files come back byte for byte |
| remove each record in turn | 8 539 removals | every result walks, one record short, `size` bytes shorter |
| insert `'X`' (attribute 11) after every record | 8 539 insertions | every result walks, one record longer, 13 bytes longer, the new record at the old one's end |
| `invert` the removal of each record but the first | 8 525 round trips | every one names the record its copy followed, and the file comes back byte for byte |
| `invert` two removals with one record between them | 8 497 pairs | one patch of two changes, and the file comes back byte for byte |
| `invert` a removal, a shorter replacement and an insertion together | 8 497 triplets | every offset behind the first change has moved twice, and the file comes back byte for byte |

Those files include a 3 087-record 1990s production file, 280 inline resources,
resynchronisation bytes and trailers, so the sweeps are the closest thing this project
has to a proof that a splice is a splice — and that the offsets an undo names are the
ones the changed file counts.
