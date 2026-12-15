// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//
// The loop: a clock, a module, and something to draw into.
//
// One animation frame of this is four steps, and the design is all in which of them happen when:
//
//   1. the clock says where the show is now, in centiseconds;
//   2. the module is asked for the *frame* that moment lands on - but only when the moment has left the
//      window the last answer reported, because that answer carries the window's own length and is the
//      only thing that knows where the window ends;
//   3. the module is asked for the drawing at that exact moment, at the redraw rate the host chose;
//   4. what the clock said about the end, and what the frame said about events, is passed on.
//
// Step 2 is once per frame and step 3 is once per drawing, and that split is the reason this file exists
// instead of a page calling the module twice per frame. A frame's *picture* changes through its whole
// hold - the vertices are blended by how far into the hold the moment is - so a drawing belongs to a
// moment. Its *events* belong to a frame, and read from the per-moment call they would fire once per
// drawing: a show whose page jump sits in a 3 000cs hold would ask its host to jump three hundred times
// a second.
//
// # Who drives it
//
// Nobody here. [`Player.tick`] takes a wall timestamp and is the whole body of a frame; the caller
// decides what brings it. The page beside this file runs `requestAnimationFrame`, `play.mjs` runs a loop
// of numbers, and both are the same player: a class that owned its own animation loop would be two loops
// in a page that also has one, and each would move the clock.
//
// That is also why a refusal stops the clock instead of cancelling a timer. Once the clock is not running
// the host's own loop has nothing to ask, which is the same fact the `ended` and `refused` callbacks
// report, so a page has one thing to watch rather than a handle to a timer it never created.

import { Clock } from './clock.mjs';
import { isDrawing, MOMENT_FIRST } from './host.mjs';

/**
 * Runs one show.
 *
 * `host` is a loaded [`Module`](./host.mjs), `file` its bytes, and `view` whatever the drawing goes into:
 * the DOM adapter in `stage.mjs`, or an object in a test that only counts. `clock` may be a [`Clock`] or
 * the show's length in centiseconds, which is what `host.timeline(file).totalCs` reports.
 *
 * `redrawMs` is the host's tick interval: `0` draws every call, `40` draws twenty-five times a second
 * whatever the browser manages. It changes only how often a moment is looked at, never which moments get
 * shown, so a page drawing at 25 and a page drawing at 60 are watching the same show. What the plug-in's
 * own interval was is still open work (`docs/STATUS.md`), so this is a host's answer to that question and
 * not a claim about the plug-in's.
 *
 * `svgOptions` is the drawing's switches - `alpha`, `points`, `bounds`, `namedOnly` - read at the moment
 * each picture is asked for, so a checkbox changes the next picture and nothing about the clock.
 *
 * The view's five methods are all optional:
 *
 *   * `frame({svg, plan, moment, stats})` - a new picture, in the order the show made it;
 *   * `events(plan)` - a frame has started showing, once per frame and not once per drawing;
 *   * `holes({from, to, frame, shown})` - whole frames went by with nothing drawn, so their events fired
 *     while nobody was looking: a seek, or a speed the show was not made for;
 *   * `refused(document)` - the module said it cannot draw here, and the show is stopped;
 *   * `ended({moment})` - the last centisecond was reached, and the clock is stopped.
 */
export class Player {
  #plan = null;
  #end = 0;
  #lastTick = null;
  #lastDraw = -Infinity;

  constructor({ host, file, view, clock, redrawMs = 0, svgOptions }) {
    if (!host || !view) throw new Error('a player needs a module to ask and something to draw into');
    this.host = host;
    this.file = file;
    this.view = view;
    this.clock = clock instanceof Clock ? clock : new Clock({ totalCs: clock });
    this.redrawMs = redrawMs;
    this.svgOptions = svgOptions ?? {};
    /** What the module has been asked for so far, for a page that shows a person what a frame costs. */
    this.stats = { draws: 0, plans: 0, ms: 0, lastMs: 0, biggestMs: 0 };
  }

  /** The frame the last drawing showed, or `null` before the first one. */
  get frame() {
    return this.#plan === null ? null : this.#plan.frame;
  }

  /** Where the last drawing's frame starts, which is not where the clock is unless they agree. */
  get shownCs() {
    return this.#plan === null ? MOMENT_FIRST : this.#plan.startCs;
  }

  /** Everything the last drawing showed, as the view received it. */
  get shown() {
    return this.#plan;
  }

  /**
   * Lets the show run, and takes up again where it left off - or from the first frame, if it ended.
   *
   * The next tick is re-based rather than continued: a pause of any length is a hole in the wall clock, and
   * a player that measured the next frame against the timestamp of the last one before the pause would move
   * the show on by the whole length of the pause. A person who paused for a minute and pressed play would
   * come back to a different part of the file, and a tab the browser hid for ten minutes would come back to
   * the end of the show. `redrawMs` and `holes` make a jump honest when it really happens; nothing makes a
   * jump that nobody asked for honest.
   */
  play() {
    this.#lastTick = null;
    this.clock.play();
  }

  /** Stops the clock where it is. Nothing is thrown away: the picture on screen stays the one it made. */
  pause() {
    this.#lastTick = null;
    this.clock.pause();
  }

  /** Whether the clock is advancing, which is the only thing a caller can ask about a stopped loop. */
  get running() {
    return this.clock.playing;
  }

  /** Jumps to a moment, and draws it whether or not the show was running. */
  seek(cs) {
    this.clock.seek(cs);
    this.#plan = null;
    this.#lastDraw = -Infinity;
    this.#lastTick = null;
    return this.tick(performanceNow());
  }

  /**
   * Replaces the file - which is what an editor does after an edit or an undo - and shows the new one at
   * the same moment.
   *
   * The length is read again, because a patch may have added or removed a `'P`' record, and a clock still
   * counting the old show's centiseconds would seek past the end of the new one. The moment is clamped
   * rather than kept: an undo that shortened the show should not leave the page asking for a moment the
   * module will refuse.
   */
  show(file, { at = this.clock.moment } = {}) {
    this.file = file;
    const length = this.host.timeline(file).totalCs;
    if (length !== this.clock.totalCs) {
      this.clock = new Clock({ totalCs: length, speed: this.clock.speed, loop: this.clock.loop });
    }
    return this.seek(Math.min(at, length - 1));
  }

  /**
   * One animation frame: move the clock, then ask the module only what has actually changed.
   *
   * `now` is a wall timestamp in milliseconds, the kind `requestAnimationFrame` passes. Returns what was
   * drawn, or `null` when this frame asked the module for nothing - the common case, and worth a caller
   * knowing, because it is the difference between a page doing work and a page looking like it is: a show
   * that holds one frame for 3 000cs is three hundred drawings of one question at 60 Hz.
   */
  tick(now) {
    const moved = this.#advance(now);
    if (moved === null && this.#plan !== null) return null;
    const moment = moved ?? this.clock.moment;

    // A new frame, by the file's own arithmetic: the moment has left the window the last answer named. The
    // first time through, and after a jump, there is no window to compare against and the question is
    // asked. `>=` and not `>`: the last centisecond of a hold is the last thing that frame shows.
    if (this.#plan === null || moment >= this.#end) {
      const plan = this.host.framePlan(this.file, moment);
      if (plan.error !== undefined) {
        // Past the end of the show, or a file the module cannot walk. The answer is a document, so the
        // view hears it as a refusal rather than as a blank where the picture was.
        this.pause();
        this.view.refused?.(plan);
        return null;
      }
      // A hole in the clock: windows between the one shown and the one asked for, with no moment in them.
      // Frame numbers cannot answer this. A gated frame shares the clock with the frame after it and is
      // never what a moment lands on (docs/format/timeline.md), so `9vae-05munch` opens on frame 1 and
      // `M1O47NPI` steps 11 to 13 with nothing missed; `difc-nested` has a fourth frame no moment reaches.
      // `play.mjs` walks all fourteen files one centisecond at a time and checks this stays silent.
      if (this.#plan !== null && plan.startCs > this.#end) {
        this.view.holes?.({ from: this.#end, to: plan.startCs, frame: this.#plan.frame, shown: plan.frame });
      }
      this.#plan = plan;
      this.#end = plan.startCs + plan.holdCs;
      this.stats.plans += 1;
      this.view.events?.(plan);
    }

    if (now - this.#lastDraw < this.redrawMs) return null;
    return this.#draw(moment, now);
  }

  /**
   * Asks for the drawing at one moment - with the frame's events first, if it is a frame nobody has shown
   * yet. Public because a paused page, and a scrubber being dragged, still want one.
   */
  draw(moment = this.clock.moment) {
    if (this.#plan === null || moment < this.#plan.startCs || moment >= this.#end) {
      const plan = this.host.framePlan(this.file, moment);
      if (plan.error !== undefined) {
        this.view.refused?.(plan);
        return null;
      }
      this.#plan = plan;
      this.#end = plan.startCs + plan.holdCs;
      this.stats.plans += 1;
      this.view.events?.(plan);
    }
    return this.#draw(moment, performanceNow());
  }

  /** Moves the clock by the time since the last tick, and passes on what a paused clock says. */
  #advance(now) {
    if (this.#lastTick === null) {
      this.#lastTick = now;
      return this.clock.advance(0);
    }
    const delta = now - this.#lastTick;
    this.#lastTick = now;
    const at = this.clock.advance(delta);
    if (at !== null && this.clock.ended) {
      // Only on the tick that moved the clock onto the last centisecond: the clock stops itself, so every
      // later tick answers `null` and a host that kept asking would hear "the end" once per frame.
      this.view.ended?.({ moment: this.clock.moment });
    }
    return at;
  }

  #draw(moment, now) {
    const before = performanceNow();
    const svg = this.host.frameSvg(this.file, moment, this.svgOptions);
    const took = performanceNow() - before;
    if (!isDrawing(svg)) {
      // A document where a drawing was asked for: the module is saying it could not draw this moment, and
      // a page that drew it anyway would show a blank and call it the end of the show.
      this.pause();
      this.view.refused?.(read(svg));
      return null;
    }
    this.#lastDraw = now;
    this.stats.draws += 1;
    this.stats.ms += took;
    this.stats.lastMs = took;
    this.stats.biggestMs = Math.max(this.stats.biggestMs, took);
    const shown = { svg, plan: this.#plan, moment, stats: this.stats };
    this.view.frame?.(shown);
    return shown;
  }
}

/** A refusal to be read and not a drawing to be guessed at; prose says so rather than throwing here. */
function read(answer) {
  try {
    return JSON.parse(answer);
  } catch {
    return { error: 'the module answered a frame request with something that was neither a drawing nor a document', answer: answer.slice(0, 200) };
  }
}

/** A timestamp, from whichever environment happens to have one. */
function performanceNow() {
  return globalThis.performance?.now?.() ?? Date.now();
}
