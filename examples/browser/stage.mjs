// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//
// The DOM end of the player: what the five callbacks do to a page.
//
// `player.mjs` knows when to ask the module; this file knows what a picture is worth on screen. The
// split is the reason either can be replaced: `play.mjs` beside them hands the player an object with the
// same five methods and no elements, and that is the whole of what a test needs to know about a browser.
//
// The drawing is inlined rather than loaded through a URL, so a person can select one of its shapes and
// read its `data-eva-*` attributes in the inspector - which object it came from, what it still needs,
// whether its points are an approximation. Those attributes are the reason the SVG backend writes text
// at all, and an `<img src>` would have thrown them away.
//
// Nothing here adds to the picture. A string the file carries is reported in a line of its own, because
// this build has no box to put it in: see [`unplaced`] for why that is not the same thing as a file with
// no text in it.

import { bytesFrom } from './host.mjs';

/** Shift-JIS, which is what cp932 is in a browser. Made once: a decoder keeps its own state. */
const shiftjis = makeDecoder();

function makeDecoder() {
  try {
    // The labels, names and strings in these files are Shift-JIS, and every browser has that table.
    return new TextDecoder('shift_jis');
  } catch {
    // A runtime without the label - a minimal node build, a browser with a small ICU - is the one case
    // where falling back is honest: the bytes still arrive, they just come out as code points, and the
    // lines that use this say they are reading the file's bytes rather than the plug-in's glyphs.
    return new TextDecoder();
  }
}

/**
 * Builds the page's view out of the elements it was given.
 *
 * `refs` is a map from names to elements - `stage`, `title`, `read`, `clock`, `plan`, `needs`, `text`,
 * `cost`, `log`, `bar`, `note`, `play` - and a missing one simply does not get written to, so a page with
 * fewer readouts is the same code. Every one of them is optional except `stage`.
 */
export function createStage(refs) {
  const lines = [];
  let drawn = null;

  /** One line at the top of the log, newest first, with as much of the oldest as fits. */
  function note(text) {
    if (!refs.log) return;
    lines.unshift(text);
    while (lines.length > 12) lines.pop();
    refs.log.textContent = '';
    for (const line of lines) {
      const item = document.createElement('li');
      item.textContent = line;
      refs.log.append(item);
    }
  }

  /** The picture, and the three readouts only a drawing can answer. */
  function paint(one) {
    drawn = one.svg.replace(DECLARATION, '');
    refs.stage.innerHTML = drawn;
    if (refs.plan) {
      const plan = one.plan;
      const into = one.moment - plan.startCs;
      refs.plan.textContent =
        `frame ${plan.frame} is showing: ${into}cs of its ${plan.holdCs}cs hold has gone by ` +
        `(it covers ${plan.startCs}cs to ${plan.startCs + plan.holdCs}cs on the show's clock); ` +
        `${plan.walked.length} object(s) walked, ${plan.items.length} to draw` +
        (plan.hidden > 0 ? `, ${plan.hidden} held back by the frame test` : '') +
        (plan.cutLinks > 0 ? `, ${plan.cutLinks} link cut(s)` : '');
    }
    if (refs.needs) {
      const wants = one.plan.needs.map(([object, need]) => `${need} (object ${object})`);
      refs.needs.textContent = wants.length > 0 ? `what this frame cannot do without: ${unique(wants).join(', ')}` : 'this frame can be drawn as it stands';
    }
    if (refs.text) {
      const strings = unplaced(one.plan);
      refs.text.textContent =
        strings.length === 0
          ? ''
          : `${strings.length} string(s) in the file's own bytes that this build has no box to place: ${strings.join(', ')}`;
    }
    if (refs.cost) {
      refs.cost.textContent =
        `${one.stats.draws} drawing(s), ${one.stats.plans} frame question(s), last ` +
        `${one.stats.lastMs.toFixed(1)}ms, slowest ${one.stats.biggestMs.toFixed(1)}ms`;
    }
    if (refs.clock) refs.clock.textContent = `${one.moment}cs of ${maxOf(refs)}cs`;
  }

  const view = {
    frame: (one) => {
      paint(one);
      if (refs.bar && document.activeElement !== refs.bar) refs.bar.value = String(one.moment);
    },

    events: (plan) => {
      for (const event of plan.events) note(describe(event, plan));
    },

    // A hole is the one thing on this page that says a show was *not* played: the frames in it fired their
    // events while nobody was looking, so a page jump or a sound went by unseen. Frame numbers are named
    // as a range because a person reading "2 frames went by" cannot tell which two.
    holes: (hole) =>
      note(
        `nothing was drawn between ${hole.from}cs and ${hole.to}cs: ` +
          `frame${hole.shown - hole.frame > 2 ? 's' : ''} ${frameRange(hole.frame + 1, hole.shown - 1)} went by unseen`,
      ),

    refused: (why) => {
      if (refs.note) refs.note.textContent = `the module refused to draw: ${why.error ?? JSON.stringify(why)}`;
      note(`refused: ${why.error ?? 'no reason given'}`);
    },

    ended: (at) => {
      note(`the show ended at ${at.moment}cs`);
      setPlaying(false);
    },
  };

  function setPlaying(playing) {
    if (!refs.play) return;
    refs.play.textContent = playing ? 'pause' : 'play';
    refs.play.setAttribute('aria-pressed', String(playing));
  }

  return {
    view,
    note,
    setPlaying,

    /** A new file is loaded: the header, the scrubber's length, and everything the last file said. */
    showFile(name, time, host) {
      if (refs.title) refs.title.textContent = `${name} - ${time.frames} frame(s), ${time.totalCs}cs`;
      if (refs.read) {
        refs.read.textContent =
          `${time.pages} page(s), ${time.frames} frame(s), ${time.totalCs}cs, ${time.gated} gated; ` +
          `module ${host.version} (abi ${host.abi})`;
      }
      if (refs.bar) {
        // The last moment a show can be asked for is `totalCs - 1`: the module refuses a moment at the end
        // or past it, and a scrubber that could reach it would be a control that always ends in a refusal.
        refs.bar.max = String(time.totalCs - 1);
        refs.bar.value = '0';
      }
      if (refs.note) refs.note.textContent = '';
      if (refs.plan) refs.plan.textContent = '';
      if (refs.needs) refs.needs.textContent = '';
      if (refs.text) refs.text.textContent = '';
      lines.length = 0;
      if (refs.log) refs.log.textContent = '';
    },

    /** Where the playhead is, without waiting for a drawing to say it. */
    at(moment) {
      if (refs.bar && document.activeElement !== refs.bar) refs.bar.value = String(moment);
      if (refs.clock) refs.clock.textContent = `${moment}cs of ${maxOf(refs)}cs`;
    },

    /** The bytes of the picture on screen, for a page that wants to save it. */
    svg: () => (drawn === null ? '' : drawn),
  };
}

/** The XML declaration the SVG backend writes, which means nothing to an HTML parser. */
const DECLARATION = /^\s*<\?xml[^>]*\?>\s*/;

/**
 * The strings a frame carries that cannot be drawn.
 *
 * A kind-3 object's bytes come back in the plan as `text`, and in the drawing as `data-eva-sjis`, so the
 * missing thing is not the string: it is the box. `Item::bounds` derives every box from points
 * (`crates/evan/src/plan.rs:923-941`) and a string has none, and the two accessors that could supply the
 * object's own rectangle disagree about which field space they read - `docs/STATUS.md` 11 is the exact
 * of it. Until that is settled the element carries bytes and no geometry, and a `<text>` element here
 * would be a guess at placement dressed in the browser's own font. A browser has cp932; what it has no way
 * to get from this build is where the letters go.
 */
function unplaced(plan) {
  return plan.items
    .filter((item) => item.role === 'text' && item.bounds === undefined && item.text !== undefined)
    .map((item) => `"${decode(item.text)}" (object ${item.drawn})`);
}

/** A byte string from a document, back into bytes and then into the browser's cp932. */
function decode(text) {
  const raw = typeof text === 'string' ? bytesFrom(text) : Uint8Array.from(text ?? []);
  const asText = shiftjis.decode(raw);
  return asText.length > 0 ? asText : '(nothing)';
}

function describe(event, plan) {
  switch (event.kind) {
    case 'frameShown':
      return `frame ${event.frame} is showing, for ${event.holdCs}cs`;
    case 'labelled':
      return `the frame carries the label "${decode(event.text)}"`;
    case 'command':
      return `command ${event.code} on object ${event.object} with ${event.para === null ? 'no argument' : `argument ${event.para}`}, and what that does is unresolved`;
    case 'resource':
      return `the file asks for "${decode(event.name)}" as file kind ${event.fileKind}, which is not on this machine`;
    default:
      return `something happened in frame ${plan.frame}: ${JSON.stringify(event)}`;
  }
}

function maxOf(refs) {
  return refs.bar ? refs.bar.max : '?';
}

function unique(words) {
  return [...new Set(words)];
}

/** Two frame numbers as the one phrase a person reads: "frame 4" or "frames 4 to 7". */
function frameRange(low, high) {
  return high > low ? `${low} to ${high}` : `${low}`;
}
