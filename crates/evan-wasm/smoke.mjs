// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//
// Loads the module a real `cargo build --target wasm32-unknown-unknown --profile wasm` produced and
// asks it the six questions, through no interface but the five exported functions. This is not a unit
// test: `crates/evan-wasm/tests/abi.rs` checks what `run` and `answer` return, and this checks that
// the exported boundary around them works - that a pointer this module gave out can be written from
// outside, that a length returned with no buffer really is the length, and that the memory a host
// was told about is the memory the host can see.
//
//   cargo build -p evan-wasm --target wasm32-unknown-unknown --profile wasm
//   node crates/evan-wasm/smoke.mjs                       # the first sample in the repository
//   node crates/evan-wasm/smoke.mjs path/to/evan_wasm.wasm my.eva
//
// Exits 0 when every answer was what it should be, 1 when one was not, 2 when the module or the
// sample was not there to ask.

import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.join(here, '..', '..');

const MODULE = process.argv[2] ?? path.join(repo, 'target', 'wasm32-unknown-unknown', 'wasm', 'evan_wasm.wasm');
const SAMPLE = process.argv[3] ?? path.join(repo, 'research', 'samples', 'difc-mono_polyline.eva');

const VERBS = ['info', 'pages', 'dump', 'check', 'frame', 'edit'];
// A moment is an i32 count of centiseconds, and MOMENT_FIRST is the value that means "the first
// frame". No BigInt anywhere in a host, because the parameter is 32 bits.
const MOMENT_FIRST = -1;
const VERB_EDIT = 5;
const FLAG_JSON = 1 << 0;
const FLAG_SVG = 1 << 1;
const FLAG_POINTS = 1 << 5;
const FLAG_BYTES = 1 << 8;
const FLAG_SELF_TEST = 1 << 9;

const failures = [];
let checks = 0;

function expect(what, held, detail) {
  checks += 1;
  if (held) {
    console.log(`ok    ${what}`);
    return;
  }
  failures.push(what);
  console.log(`FAIL  ${what}${detail === undefined ? '' : `\n      ${detail}`}`);
}

/// Parses a document, or says nothing when it is not one. A case that expected JSON and got prose
/// should read as "that answer did not hold", not as a crash in the script asking.
function doc(text) {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

/// Two byte arrays, byte for byte. Written out because `Buffer.compare` and `assert` are not what a
/// script like this should lean on, and a patched file that differs from the expected one in one byte
/// is the finding this whole script exists to catch.
function equal(left, right) {
  if (left.length !== right.length) {
    return false;
  }
  for (let at = 0; at < left.length; at += 1) {
    if (left[at] !== right[at]) {
      return false;
    }
  }
  return true;
}

async function load() {
  let bytes;
  try {
    bytes = await readFile(MODULE);
  } catch {
    throw new Error(`no module at ${MODULE}
build it first:  cargo build -p evan-wasm --target wasm32-unknown-unknown --profile wasm`);
  }
  let file;
  try {
    file = await readFile(SAMPLE);
  } catch {
    throw new Error(`no sample at ${SAMPLE}`);
  }
  const made = await WebAssembly.instantiate(bytes);
  return { exports: made.instance.exports, file };
}

// The host's whole view of the module: five functions and one memory. Nothing here reaches into the
// module by any other route, which is the point - a page cannot either.
function ask({ exports, file }) {
  const memory = exports.memory;
  // A fresh view every time, because the module may grow its memory between one call and the next
  // and a view of the old buffer reads as nothing at all.
  const view = () => new Uint8Array(memory.buffer);

  const abi = exports.eva_abi();
  expect('the module answers abi 1', abi === 1, `it answered ${abi}`);

  const size = exports.eva_version(0, 0);
  const where = exports.eva_alloc(size);
  const wrote = exports.eva_version(where, size);
  const version = new TextDecoder().decode(view().subarray(where, where + wrote));
  expect('the version needs no buffer to size and fits in the one it is given', wrote === size && /^\d+\.\d+\.\d+$/.test(version), `"${version}" of ${size}`);
  exports.eva_free(where, size);

  /// One call, the way a host that owns no memory has to make it: hand the bytes over in a block the
  /// module gave out, ask once with no output buffer for the length, then ask again for that many
  /// bytes. The copy out is taken before the block is handed back, so what comes home is the host's
  /// own from here on.
  function run(verb, flags, moment, input) {
    const block = exports.eva_alloc(input.length);
    view().set(input, block);
    const need = exports.eva_run(verb, moment, flags, block, input.length, 0, 0);
    const out = exports.eva_alloc(Number(need));
    const got = exports.eva_run(verb, moment, flags, block, input.length, out, Number(need));
    const answer = view().slice(out, out + Number(need));
    exports.eva_free(out, Number(need));
    exports.eva_free(block, input.length);
    return { answer, need: Number(need), got: Number(got) };
  }

  /// Bytes plus a patch in front of them, which is what the sixth verb's buffer is: a patch, the
  /// `0x00` that ends it, and the file. The split is at the first zero byte, and a patch line is
  /// printable ASCII, so a host can put them in this order without counting anything.
  function withPatch(patch, bytes) {
    const text = new TextEncoder().encode(patch);
    const input = new Uint8Array(text.length + 1 + bytes.length);
    input.set(text, 0);
    input[text.length] = 0;
    input.set(bytes, text.length + 1);
    return input;
  }

  // Each case says what its answer should contain, in the shape that answer is in. `check` is here
  // twice because it has no text form at all: a host asking whether to believe a drawing wants a
  // field to branch on, and `evan check`'s prose verdict is for a person at a terminal.
  const CASES = [
    [0, 0, MOMENT_FIRST, t => t.includes('read     as driver mode') && t.includes('framing  '), 'the text report, naming its reading'],
    [1, 0, MOMENT_FIRST, t => t.includes('page  hold') && t.includes('frame start'), 'the two tables'],
    [2, 0, MOMENT_FIRST, t => /^0x0000000c  V/m.test(t), 'one line per record'],
    [3, 0, MOMENT_FIRST, t => doc(t)?.verb === 'check', 'the check document, with no switch asked for it'],
    [4, 0, MOMENT_FIRST, t => /^shown    at 0cs on the show's clock: frame \d+,/m.test(t) && t.includes('draw list'), 'the frame report, naming the frame it landed on'],
    [0, FLAG_JSON, MOMENT_FIRST, t => doc(t)?.eva === 1 && doc(t).header !== undefined && doc(t).page !== undefined, 'the file document: "eva", "header", "page"'],
    [2, FLAG_JSON, MOMENT_FIRST, t => doc(t)?.verb === 'dump' && doc(t).bodyIncluded === true && doc(t).records.length > 3, 'the dump document, bodies included'],
    [3, FLAG_JSON, MOMENT_FIRST, t => doc(t)?.ok === true && doc(t).rewrite === 'byte-exact', 'the check document, holding'],
    [4, FLAG_JSON, MOMENT_FIRST, t => doc(t)?.eva === 1 && doc(t).startCs === 0 && Array.isArray(doc(t).items), 'the frame document: "eva", "startCs", "items"'],
    [4, FLAG_SVG, MOMENT_FIRST, t => t.startsWith('<?xml') && t.trimEnd().endsWith('</svg>'), 'a drawing'],
    [4, FLAG_SVG | FLAG_POINTS, 25, t => t.includes('data-eva-mark=') && t.includes('show-points'), 'a drawing with its vertices marked'],
    // The two shapes of an edit's answer, both read out of the buffer the patch and the file share.
    [VERB_EDIT, 0, MOMENT_FIRST, t => t.includes('patch    1 change') && t.includes('written  nothing'), 'the edit report, saying where the bytes did not go'],
    [VERB_EDIT, FLAG_JSON, MOMENT_FIRST, t => doc(t)?.verb === 'edit' && doc(t).ok === true && doc(t).changes === 1, 'the edit document, with the change counted'],
    [VERB_EDIT, 0, MOMENT_FIRST, t => /^undo     1 change, counted in the patched file$/m.test(t), 'the edit report, with the way back counted beside the patch'],
    [VERB_EDIT, FLAG_JSON, MOMENT_FIRST, t => String(doc(t)?.undo?.patch ?? '').startsWith('insert-after '), 'the edit document, with the way back as a patch'],
    [VERB_EDIT, FLAG_SELF_TEST | FLAG_JSON, MOMENT_FIRST, t => doc(t)?.selfTest === 'byte-exact' && doc(t).ok === true && doc(t).undo === null, 'the self-test, over every record in the file, with no undo to print'],
  ];

  // One patch for the edit cases to hold against: the last record in the file, taken out. Any record
  // would do, and this one is named by the dump document the module printed above, so the script
  // hard-codes no offset that belongs to one sample. The last one is chosen over the first because
  // the first is the `'V`' that declares the level, and a file whose level has to be assumed is a
  // `check` finding - this script would then read its own patch as a broken file.
  const dumped = doc(new TextDecoder().decode(run(2, FLAG_JSON, MOMENT_FIRST, file).answer));
  const records = dumped?.records ?? [];
  const last = records[records.length - 1];
  const patch = last === undefined ? 'remove 0x0' : `remove 0x${last.offset.toString(16)}`;

  for (const [verb, flags, moment, holds, describes] of CASES) {
    const name = VERBS[verb] ?? `verb ${verb}`;
    const wanted = flags ? `${name} with ${flags}` : name;
    const input = verb === VERB_EDIT ? withPatch(patch, file) : file;
    const { answer, need, got } = run(verb, flags, moment, input);
    const text = new TextDecoder().decode(answer);
    expect(`${wanted}: the length is the same answer twice`, got === need, `${got} then ${need}`);
    expect(`${wanted}: something came back`, answer.length > 0, `${name} answered ${answer.length} bytes`);
    expect(`${wanted}: ${describes}`, holds(text), text.slice(0, 220));
  }

  // Which frame the first moment shows is the file's own business - a show whose first page holds for
  // nothing opens on frame 1 - so the two shapes of that answer are checked against each other and not
  // against a number this script would have to know per file. Two answers that disagreed about which
  // frame a moment lands on is the failure a page would ship.
  const shown = new TextDecoder().decode(run(4, 0, MOMENT_FIRST, file).answer).match(/: frame (\d+),/)?.[1];
  const shownDoc = doc(new TextDecoder().decode(run(4, FLAG_JSON, MOMENT_FIRST, file).answer));
  expect('the report and the document name the same frame for the same moment', Number(shown) === shownDoc?.frame, `prose says ${shown}, the document says ${shownDoc?.frame}`);

  for (const verb of [6, 9, 40]) {
    const text = new TextDecoder().decode(run(verb, 0, MOMENT_FIRST, file).answer);
    expect(`verb ${verb} is answered, not guessed`, text.includes('"error"') && text.includes('not a verb'), text.slice(0, 160));
  }

  // A moment past the end is the module's own kind of no: a document, not a trap, not a zero-length
  // answer a host would read as an empty frame.
  const beyond = new TextDecoder().decode(run(4, FLAG_JSON, 100000, file).answer);
  expect('a moment past the end is a document that says so', beyond.includes('"error"') && beyond.includes('past the end'), beyond.slice(0, 200));

  /// The file with one record cut out of it, worked out here rather than asked for: the dump said
  /// where the record starts and how long it is, so the bytes the module hands back can be checked
  /// against bytes this script made. A host that downloaded a patched file and got this is holding
  /// the file it asked for, and nothing in this check came from the module.
  if (last === undefined) {
    expect('the dump named a record to take out', false, 'no records to cut');
  } else {
    // The document's `length` is the payload's length and not the record's, because the payload's
    // length is the one the framing table is asked for and the record's is that plus the two bytes
    // that spell the tag and the attribute. Worth spelling out here: a host that cut `length` bytes
    // out of a file would leave two bytes of a record behind, and nothing would tell it.
    const whole = last.length + 2;
    const wanted = new Uint8Array(file.length - whole);
    wanted.set(file.subarray(0, last.offset), 0);
    wanted.set(file.subarray(last.offset + whole), last.offset);
    const { answer: patched, need, got } = run(VERB_EDIT, FLAG_BYTES, MOMENT_FIRST, withPatch(patch, file));
    expect(`FLAG_BYTES: the length is the size of the file it is (${wanted.length} bytes)`, got === need && need === wanted.length, `${got} then ${need}, expected ${wanted.length}`);
    expect('FLAG_BYTES: the file that came back is the file that was asked for', equal(patched, wanted), `first difference at ${firstDifference(patched, wanted)} of ${wanted.length}`);
    expect('FLAG_BYTES: the terminator is still the last thing in it', patched[patched.length - 2] === 0xff && patched[patched.length - 1] === 0xff, `ends ${[...patched.subarray(-2)].map(b => b.toString(16))}`);
    // And the bytes are a file the same module can read, which is what a page would do next: check
    // what it downloaded before it offered it to anybody.
    const again = doc(new TextDecoder().decode(run(3, FLAG_JSON, MOMENT_FIRST, patched).answer));
    expect('what came back is a file the module can check', again?.ok === true, new TextDecoder().decode(run(3, FLAG_JSON, MOMENT_FIRST, patched).answer).slice(0, 220));

    // The way back, taken out of the module's own document and run through the same verb on the bytes
    // the module just handed over. This is exactly what a page with an undo button will do, and it is
    // the one thing a host cannot work out for itself: the patch's offsets are counted in the file it
    // now holds, not in the one it started with, and a change that altered a record's length moved
    // every byte behind it.
    const undoPatch = String(doc(new TextDecoder().decode(run(VERB_EDIT, FLAG_JSON, MOMENT_FIRST, withPatch(patch, file)).answer))?.undo?.patch ?? '');
    expect('the document says how to put the record back', undoPatch.startsWith('insert-after '), undoPatch.slice(0, 120));
    if (undoPatch.length > 0) {
      const back = run(VERB_EDIT, FLAG_BYTES, MOMENT_FIRST, withPatch(undoPatch, patched));
      expect('the way back through the same verb returns the file it started from', equal(back.answer, file), `first difference at ${firstDifference(back.answer, file)} of ${file.length}`);
    }

    // A host that asked for bytes *and* a self-test gets a document, because the file a self-test
    // makes is the file it was given and handing it back would let a page write a file over itself
    // while believing it had changed something. The two flags are checked in the module's tests; this
    // is the same promise at the exported boundary, where the length a host allocated against is the
    // one thing that cannot be argued with later. `--json` is asked for as well so that the answer has
    // a shape to test rather than prose to squint at.
    const both = run(VERB_EDIT, FLAG_BYTES | FLAG_JSON | FLAG_SELF_TEST, MOMENT_FIRST, withPatch('remove 0x19', file));
    const answer = new TextDecoder().decode(both.answer);
    expect('a self-test asked for bytes still answers with a document', doc(answer)?.selfTest === 'byte-exact' && both.need !== file.length, `${both.need} bytes: ${answer.slice(0, 160)}`);
  }

  // The refusal a host will actually hit: a patch that is not one. A document, and the line of the
  // patch that was refused named in it, which is the whole reason there is one grammar behind both
  // doors rather than one per door.
  const refused = new TextDecoder().decode(run(VERB_EDIT, 0, MOMENT_FIRST, withPatch('nope', file)).answer);
  expect('a patch that is not a patch comes back as a document naming the line', refused.includes('"error"') && refused.includes('line 1'), refused.slice(0, 200));

  expect('the module still has a memory after all that', memory.buffer.byteLength > 0);
}

/// Where two answers first disagree, for the one line of output that lets a person see what happened.
function firstDifference(left, right) {
  for (let at = 0; at < Math.min(left.length, right.length); at += 1) {
    if (left[at] !== right[at]) {
      return at;
    }
  }
  return Math.min(left.length, right.length);
}

// The exit code is set rather than `process.exit`-ed: a script that quits while its own output is
// still on its way into a pipe can abort inside the runtime before the last line is read, and a
// finding nobody read is a finding that did not happen.
try {
  ask(await load());
  if (failures.length > 0) {
    console.error(`\n${failures.length} of the ${checks} answers were not what they should be`);
    process.exitCode = 1;
  } else {
    // The count is printed rather than written into the documentation, because a page that says "the
    // module was asked 56 questions" and a script that asks 58 are the same kind of drift every other
    // number in this project is a correction of.
    console.log(`\n${MODULE}\n${SAMPLE}\nanswered all ${checks} questions it was asked`);
  }
} catch (cause) {
  console.error(cause instanceof Error ? cause.message : String(cause));
  process.exitCode = 2;
}
