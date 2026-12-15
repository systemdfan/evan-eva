// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//
// The host side of `evan-wasm`: five exported functions, six verbs, one call shape.
//
// This is the whole of what a page has to know about the module, and it is written so that neither a
// browser nor node shows through it: it is given the module's bytes and a file's bytes and hands back
// documents, drawings and files. `crates/evan-wasm/smoke.mjs` checks the same boundary from a script
// that makes its own calls; this is the shape a person builds a page on, and `play.mjs` beside it runs
// it headless in CI so the two cannot drift into two different ideas of one call.
//
// The rules it exists to keep in one place:
//
//   * `eva_run` is `snprintf`-shaped: ask with no buffer to be told the length, allocate that, ask
//     again. An answer's length is the return value, and nothing is NUL-terminated.
//   * The module's memory may grow between one call and the next, so a view of it is made per call and
//     never kept. A `Uint8Array` made before a call that grew the memory reads as zeroes from a
//     detached buffer, which is the worst possible way for a drawing to come out empty.
//   * One verb reads two things out of one buffer: a patch, the `0x00` that ends it, and the file.
//     [`withPatch`] builds that buffer so no caller has to remember the order.
//   * A document and a file cannot cross in one call. [`Module.edit`] makes the two calls a page needs
//     and says why once, here, instead of every page working it out and one of them getting it wrong.

/** The six verbs, as the numbers `eva_run` takes: `evan_wasm::VERBS`, same order. */
export const VERB = { info: 0, pages: 1, dump: 2, check: 3, frame: 4, edit: 5 };

/** The switches, as bits: `evan_wasm::FLAG_*`, same numbers. */
export const FLAG = {
  json: 1 << 0,
  svg: 1 << 1,
  noContainer: 1 << 2,
  body: 1 << 3,
  alpha: 1 << 4,
  points: 1 << 5,
  bounds: 1 << 6,
  namedOnly: 1 << 7,
  bytes: 1 << 8,
  selfTest: 1 << 9,
};

/** A moment of "not asked for": draw the first frame. */
export const MOMENT_FIRST = -1;

/** The one boundary these bindings speak. A module answering anything else is refused, not read. */
export const ABI = 1;

const read = new TextDecoder();
const write = new TextEncoder();

/**
 * Loads a build of `evan-wasm` and refuses one whose boundary this file cannot speak.
 *
 * `bytes` is the contents of `evan_wasm.wasm` - fetched, read from disk, dropped onto the page. Nothing
 * here fetches or reads anything itself, which is what lets one module serve a browser and `play.mjs`.
 * If you would rather stream it, `WebAssembly.instantiateStreaming` gives the same exports and
 * [`Module`] takes them.
 *
 * @param {Uint8Array} bytes
 * @returns {Promise<Module>}
 */
export async function load(bytes) {
  const { instance } = await WebAssembly.instantiate(bytes);
  const made = new Module(instance.exports);
  if (made.abi !== ABI) {
    throw new Error(
      `this module answers abi ${made.abi} and these bindings speak ${ABI}: that number is the ` +
        'shape of the five functions, which is the thing these calls cannot paper over',
    );
  }
  return made;
}

/** One loaded module: five functions, one memory, and nothing between calls to leak or to free. */
export class Module {
  /** @param {WebAssembly.Exports} exports */
  constructor(exports) {
    this.exports = exports;
    /** Which five functions, with which argument lists. The first thing worth asking a module. */
    this.abi = exports.eva_abi();
    /** This build's version, to print beside a drawing: a page and a `evan` that disagree can then be told apart. */
    this.version = read.decode(this.#answer((out, len) => exports.eva_version(out, len)));
  }

  /** What this build makes of a file, as the document `evan info --json` prints. */
  info(file) {
    return this.#document(VERB.info, FLAG.json, file);
  }

  /** Whether this build's own claims about a file came true, and what the file asked for that it cannot do. */
  check(file) {
    return this.#document(VERB.check, 0, file);
  }

  /** Every page, with the frame each belongs to, as the report `evan pages` prints. */
  pages(file) {
    return this.#report(VERB.pages, 0, file);
  }

  /** One line per record, in file order. `body` puts the decoder's view of each payload underneath. */
  dump(file, { body = false } = {}) {
    return this.#report(VERB.dump, body ? FLAG.body : 0, file);
  }

  /**
   * The drawing at one moment, as SVG text.
   *
   * A moment is a centisecond on the show's clock, or [`MOMENT_FIRST`]. Past the end of the show the
   * module answers with a document carrying `"error"` and not with a drawing - see [`isDrawing`] -
   * because the empty answer a host would read as a blank frame is the one answer that teaches a
   * visitor nothing.
   */
  frameSvg(file, moment = MOMENT_FIRST, { alpha = false, points = false, bounds = false, namedOnly = false } = {}) {
    let flags = FLAG.svg;
    if (alpha) flags |= FLAG.alpha;
    if (points) flags |= FLAG.points;
    if (bounds) flags |= FLAG.bounds;
    if (namedOnly) flags |= FLAG.namedOnly;
    return this.#report(VERB.frame, flags, file, moment);
  }

  /** The same moment as the object a player reads: the frame it is in, how long that frame holds, its events. */
  framePlan(file, moment = MOMENT_FIRST) {
    return this.#document(VERB.frame, FLAG.json, file, moment);
  }

  /** The same moment as the report `evan frame` prints. */
  frameReport(file, moment = MOMENT_FIRST) {
    return this.#report(VERB.frame, 0, file, moment);
  }

  /**
   * A patch, applied, with the way back that takes it.
   *
   * Two calls, because a page wants the answer and the bytes and one call hands back one of them: the
   * document first, since it is what says whether the result can be trusted, and the bytes only once it
   * has nothing to complain about. That is the module's rule and not a precaution added here - bytes a
   * report calls wrong are not bytes to keep - and `why` says what came back instead.
   *
   * `undo` is the patched file with the patch's own way back applied, so an editor's undo stack is a
   * stack of `{file, document}` pairs and nothing else. It is `null` when the format has no way to say
   * the change back - a first record removed, two neighbours removed - and `why` then holds the
   * kernel's sentence, which is the sentence to show, not a re-worded one.
   *
   * @returns {{document: object, file: Uint8Array|null, undo: Uint8Array|null, why: string|null}}
   */
  edit(file, patch, { selfTest = false } = {}) {
    const asked = withPatch(patch, file);
    const document = JSON.parse(this.#report(VERB.edit, FLAG.json | (selfTest ? FLAG.selfTest : 0), asked));
    if (selfTest || document.error !== undefined || document.ok !== true) {
      // Bytes were never on offer: a self-test's file is the file it was given, and a patch that found
      // something wrong is answered with what stopped them.
      return { document, file: null, undo: null, why: document.error ?? null };
    }
    const made = this.#run(VERB.edit, FLAG.bytes, asked);
    if (!isFile(made)) {
      return { document, file: null, undo: null, why: read.decode(made) };
    }
    const back = document.undo?.patch;
    if (typeof back !== 'string' || back.length === 0) {
      return { document, file: made, undo: null, why: document.undo?.why ?? null };
    }
    const undone = this.#run(VERB.edit, FLAG.bytes, withPatch(back, made));
    return isFile(undone)
      ? { document, file: made, undo: undone, why: null }
      : { document, file: made, undo: null, why: read.decode(undone) };
  }

  /**
   * One verb, one buffer, one answer: hands the bytes over in a block the module allocated, sizes the
   * answer, fills one, and hands both blocks back.
   */
  #run(verb, flags, bytes, moment = MOMENT_FIRST) {
    const at = this.exports.eva_alloc(bytes.length);
    if (bytes.length > 0 && at === 0) {
      throw new Error(`the module would not take in a file of ${bytes.length} bytes`);
    }
    if (bytes.length > 0) this.#view().set(bytes, at);
    try {
      return this.#answer((out, len) => this.exports.eva_run(verb, moment, flags, at, bytes.length, out, len));
    } finally {
      this.exports.eva_free(at, bytes.length);
    }
  }

  /**
   * The two calls every answer is made of: one with no buffer to be told the length, and one with a
   * block of exactly that length. A module that wrote a different number than it named has broken the
   * only promise this file depends on, and that is thrown rather than drawn.
   */
  #answer(call) {
    const need = call(0, 0);
    if (need === 0) return new Uint8Array(0);
    const at = this.exports.eva_alloc(need);
    if (at === 0) throw new Error(`the module asked for ${need} bytes and could not allocate them`);
    try {
      const got = call(at, need);
      if (got !== need) throw new Error(`the module sized an answer at ${need} bytes and wrote ${got}`);
      return this.#view().slice(at, at + got);
    } finally {
      this.exports.eva_free(at, need);
    }
  }

  #report(verb, flags, bytes, moment = MOMENT_FIRST) {
    return read.decode(this.#run(verb, flags, bytes, moment));
  }

  /**
   * The show's clock: how long it runs and how many frames it has, from `info`'s own `time` field.
   *
   * This is the verb for it. `check` reports the same length but proves a byte-exact rewrite on the way,
   * which is a claim about a file a page is only going to draw.
   *
   * @returns {{pages: number, frames: number, totalCs: number, gated: number}}
   */
  timeline(file) {
    const time = this.info(file).time;
    if (!Number.isInteger(time?.totalCs)) {
      throw new Error(`the module's own info document had no time in it: ${JSON.stringify(time)}`);
    }
    return time;
  }

  /** A JSON answer, parsed. A verb that answered with prose says so, because guessing is worse. */
  #document(verb, flags, bytes, moment = MOMENT_FIRST) {
    const answer = this.#report(verb, flags, bytes, moment);
    try {
      return JSON.parse(answer);
    } catch {
      throw new Error(`verb ${verb} answered with something that is not a document: ${answer.slice(0, 120)}`);
    }
  }

  /** The module's memory, made again every time: it may have grown since the last time it was looked at. */
  #view() {
    return new Uint8Array(this.exports.memory.buffer);
  }
}

/** A patch, the `0x00` that ends it, and the file: the one buffer `edit`'s verb reads. */
export function withPatch(patch, file) {
  const head = write.encode(patch);
  const both = new Uint8Array(head.length + 1 + file.length);
  both.set(head, 0);
  both[head.length] = 0;
  both.set(file, head.length + 1);
  return both;
}

/**
 * Whether an answer is a drawing rather than a document saying it could not draw one.
 *
 * A past-the-end or unreadable-file answer is JSON, and JSON inside an `<svg>` slot is a blank space
 * where a picture was supposed to be, which is the failure a page must not show. A drawing starts with
 * the XML declaration the SVG backend writes, so that has to be stepped over - and only over: an answer
 * that mentions `<svg` in the middle of a sentence is a report about a drawing, not one.
 */
export function isDrawing(answer) {
  return /^\s*(<\?xml[^>]*\?>\s*)?<svg[\s>]/.test(answer);
}

/**
 * A document's byte string, back into bytes.
 *
 * A document never invents characters for bytes it does not read: printable ASCII passes through and
 * every other byte is written `\\u00xx`, so each code point in the string a JSON parser hands back is one
 * byte of the file. That is the round trip `evan_view::json::bytes` promises, and a host that skipped
 * this step would be reading a Shift-JIS label as Latin-1 - `“\u0082\xa0”` instead of the kana.
 *
 * @param {string} text as a document's JSON string arrived
 * @returns {Uint8Array} the file's own bytes
 */
export function bytesFrom(text) {
  const bytes = new Uint8Array(text.length);
  for (let at = 0; at < text.length; at += 1) bytes[at] = text.charCodeAt(at);
  return bytes;
}

/**
 * Whether bytes asked for really are bytes rather than the report that refused them.
 *
 * A file begins `#` - the format's own magic - and every report this build prints begins with a label
 * in the first column, so the first byte tells the two apart without parsing either.
 */
export function isFile(answer) {
  return answer.length > 0 && answer[0] === 0x23;
}
