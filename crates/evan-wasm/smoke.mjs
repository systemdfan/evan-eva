// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//
// Loads the module a real `cargo build --target wasm32-unknown-unknown --profile wasm` produced and
// asks it the five questions, through no interface but the five exported functions. This is not
// a unit test: `crates/evan-wasm/tests/abi.rs` checks what `run` returns, and this checks that
// the exported boundary around it works - that a pointer this module gave out can be written
// from outside, that a length returned with no buffer really is the length, and that the memory
// a host was told about is the memory the host can see.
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

const VERBS = ['info', 'pages', 'dump', 'check', 'frame'];
// A moment is an i32 count of centiseconds, and MOMENT_FIRST is the value that means "the first
// frame". No BigInt anywhere in a host, because the parameter is 32 bits.
const MOMENT_FIRST = -1;
const FLAG_JSON = 1 << 0;
const FLAG_SVG = 1 << 1;
const FLAG_POINTS = 1 << 5;

const failures = [];

function expect(what, held, detail) {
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

async function load() {
  let bytes;
  try {
    bytes = await readFile(MODULE);
  } catch (cause) {
    console.error(`no module at ${MODULE}`);
    console.error(`build it first:  cargo build -p evan-wasm --target wasm32-unknown-unknown --profile wasm`);
    process.exit(2);
  }
  let file;
  try {
    file = await readFile(SAMPLE);
  } catch {
    console.error(`no sample at ${SAMPLE}`);
    process.exit(2);
  }
  const made = await WebAssembly.instantiate(bytes);
  return { exports: made.instance.exports, file };
}

// The host's whole view of the module: five functions and one memory. Nothing here reaches into
// the module by any other route, which is the point - a page cannot either.
function ask({ exports, file }) {
  const memory = exports.memory;
  const view = () => new Uint8Array(memory.buffer);

  const abi = exports.eva_abi();
  expect('the module answers abi 1', abi === 1, `it answered ${abi}`);

  const size = exports.eva_version(0, 0);
  const where = exports.eva_alloc(size);
  const wrote = exports.eva_version(where, size);
  const version = new TextDecoder().decode(view().subarray(where, where + wrote));
  expect('the version needs no buffer to size and fits in the one it is given', wrote === size && /^\d+\.\d+\.\d+$/.test(version), `"${version}" of ${size}`);
  exports.eva_free(where, size);

  // The file goes in through a block the module itself handed out, which is the only arrangement
  // where a length and a pointer cannot disagree with the allocator that made them.
  const input = exports.eva_alloc(file.length);
  view().set(file, input);

  // Each case says what its answer should contain, in the shape that answer is in. `check` is
  // here twice because it has no text form at all: a host asking whether to believe a drawing
  // wants a field to branch on, and `evan check`'s prose verdict is for a person at a terminal.
  const CASES = [
    [0, 0, MOMENT_FIRST, t => t.includes('read     as driver mode') && t.includes('framing  '), 'the text report, naming its reading'],
    [1, 0, MOMENT_FIRST, t => t.includes('page  hold') && t.includes('frame start'), 'the two tables'],
    [2, 0, MOMENT_FIRST, t => /^0x0000000c  V/m.test(t), 'one line per record'],
    [3, 0, MOMENT_FIRST, t => doc(t)?.verb === 'check', 'the check document, with no switch asked for it'],
    [4, 0, MOMENT_FIRST, t => t.includes('shown    at 0cs') && t.includes('frame 0') && t.includes('draw list'), 'the frame report, naming the frame it landed on'],
    [0, FLAG_JSON, MOMENT_FIRST, t => doc(t)?.eva === 1 && doc(t).header !== undefined && doc(t).page !== undefined, 'the file document: "eva", "header", "page"'],
    [2, FLAG_JSON, MOMENT_FIRST, t => doc(t)?.verb === 'dump' && doc(t).bodyIncluded === true && doc(t).records.length > 3, 'the dump document, bodies included'],
    [3, FLAG_JSON, MOMENT_FIRST, t => doc(t)?.ok === true && doc(t).rewrite === 'byte-exact', 'the check document, holding'],
    [4, FLAG_JSON, MOMENT_FIRST, t => doc(t)?.eva === 1 && doc(t).frame === 0 && Array.isArray(doc(t).items), 'the frame document: "eva", "frame", "items"'],
    [4, FLAG_SVG, MOMENT_FIRST, t => t.startsWith('<?xml') && t.trimEnd().endsWith('</svg>'), 'a drawing'],
    [4, FLAG_SVG | FLAG_POINTS, 25, t => t.includes('data-eva-mark=') && t.includes('show-points'), 'a drawing with its vertices marked'],
  ];

  for (const [verb, flags, moment, holds, describes] of CASES) {
    const name = VERBS[verb] ?? `verb ${verb}`;
    const wanted = flags ? `${name} with ${flags}` : name;
    // Asked twice on purpose: the first call gets a null buffer and must answer with a length
    // and write nothing; the second gets exactly that many bytes.
    const need = exports.eva_run(verb, moment, flags, input, file.length, 0, 0);
    const out = exports.eva_alloc(Number(need));
    const got = exports.eva_run(verb, moment, flags, input, file.length, out, Number(need));
    const text = new TextDecoder().decode(view().subarray(out, out + Number(need)));
    exports.eva_free(out, Number(need));

    expect(`${wanted}: the length is the same answer twice`, got === need, `${got} then ${need}`);
    expect(`${wanted}: something came back`, text.length > 0, `${name} answered ${text.length} bytes`);
    expect(`${wanted}: ${describes}`, holds(text), text.slice(0, 220));
  }

  for (const verb of [5, 9, 40]) {
    const need = exports.eva_run(verb, MOMENT_FIRST, 0, input, file.length, 0, 0);
    const out = exports.eva_alloc(Number(need));
    exports.eva_run(verb, MOMENT_FIRST, 0, input, file.length, out, Number(need));
    const text = new TextDecoder().decode(view().subarray(out, out + Number(need)));
    exports.eva_free(out, Number(need));
    expect(`verb ${verb} is answered, not guessed`, text.includes('"error"') && text.includes('not a verb'), text.slice(0, 160));
  }

  // A moment past the end is the module's own kind of no: a document, not a trap, not a zero-length
  // answer a host would read as an empty frame.
  const past = exports.eva_run(4, 100000, FLAG_JSON, input, file.length, 0, 0);
  const where2 = exports.eva_alloc(Number(past));
  exports.eva_run(4, 100000, FLAG_JSON, input, file.length, where2, Number(past));
  const beyond = new TextDecoder().decode(view().subarray(where2, where2 + Number(past)));
  exports.eva_free(where2, Number(past));
  expect('a moment past the end is a document that says so', beyond.includes('"error"') && beyond.includes('past the end'), beyond.slice(0, 200));

  exports.eva_free(input, file.length);
  expect('the module still has a memory after all that', memory.buffer.byteLength > 0);
}

const exports = await load();
ask(exports);

if (failures.length > 0) {
  console.error(`\n${failures.length} of the module's answers were not what they should be`);
  process.exit(1);
}
console.log(`\n${MODULE}\n${SAMPLE}\nanswered every question it was asked`);
