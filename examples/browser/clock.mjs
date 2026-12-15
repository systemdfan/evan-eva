// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//
// The show's clock, in centiseconds, with nothing else in it.
//
// A file says how long each page holds in centiseconds and never names a frame rate, and the one
// number that would have settled what the plug-in played at - the interval it handed `SetTimer` - is
// still open work (`docs/STATUS.md`). So the clock a page runs on is this file's business and not the
// format's, and that is why it is a separate module with no wasm in it: the moment arithmetic a player
// lives on can be checked without a module, a browser or a picture, and the one claim it makes - that
// `totalCs` centiseconds of show time pass in `totalCs * 10 / speed` milliseconds of wall time - is
// testable in the same breath.
//
// What it deliberately is not: a frame index. Which frame a moment falls in, and how long that frame
// holds, is the file's answer to a question about itself and comes from the module's `frame` verb, so
// a page that asked this class instead would be running a second set of page durations and disagreeing
// with the drawing about which picture to show.

/** The unit the format's whole clock is counted in: hundredths of a second. */
export const CS_PER_SECOND = 100;

/** How many wall milliseconds one centisecond takes at 1x. */
export const MS_PER_CS = 1000 / CS_PER_SECOND;

/**
 * One show's clock: where it is, how fast it is going, and whether it is running.
 *
 * `totalCs` is the show's length as the module reported it, and a clock built for a show of no frames
 * is refused here rather than at the first draw, because the only moments it could hold are none.
 *
 * `speed` is a multiplier the *host* chose. 1x is the file's own centiseconds against a wall clock,
 * which is a convention and not a measurement of the plug-in; a page that labels its 1x "as the author
 * made it" would be claiming the one thing nobody has confirmed.
 */
export class Clock {
  #moment = 0;
  #carried = 0;
  #playing = false;
  #ended = false;

  constructor({ totalCs, speed = 1, loop = false, maxDeltaMs = 250 }) {
    if (!Number.isInteger(totalCs) || totalCs <= 0) {
      throw new Error(`a show that runs ${totalCs}cs has no frame to draw at any moment`);
    }
    if (!(speed > 0)) {
      throw new Error(`a speed of ${speed} is not a speed: it is a direction or a stop`);
    }
    this.totalCs = totalCs;
    this.speed = speed;
    this.loop = loop;
    // A browser throttles a hidden tab and hands back one huge delta when it wakes up. Advancing by
    // that would jump the show to wherever the tab had been hidden, so a delta this long is treated as
    // "the clock was not running" rather than as time that passed. It is not a claim about real time:
    // it is the choice the player makes instead of silently losing the person's place.
    this.maxDeltaMs = maxDeltaMs;
  }

  /** Where the show is, in centiseconds. The last frame's last moment is `totalCs - 1`. */
  get moment() {
    return this.#moment;
  }

  /** Whether the clock is advancing. */
  get playing() {
    return this.#playing;
  }

  /** Whether the show has run to the end and stopped there. */
  get ended() {
    return this.#ended;
  }

  /** How far through the show this moment is, from 0 to 1 - for a bar a person can drag. */
  get progress() {
    return this.#moment / this.totalCs;
  }

  /** Centiseconds left, which is 0 at the end and nothing else. */
  get remainingCs() {
    return this.totalCs - this.#moment;
  }

  /** Lets the show run. At the end, starts it again from the first frame. */
  play() {
    if (this.#ended) this.seek(0);
    this.#playing = true;
  }

  /** Stops the clock where it is. The moment does not move while paused, so a drawing cannot change under a person looking at it. */
  pause() {
    this.#playing = false;
  }

  /** Where the show is asked to be. Clamped into the show, because a moment past the end has no picture. */
  seek(cs) {
    // A moment that is not a number is not a place to put the playhead: `NaN` clamped would become `NaN`
    // and every later plan would be asked for at `NaN`, which a module refuses and a page would show as
    // a blank. A scrubber that had not been given a show yet is the usual way to get here.
    if (!Number.isFinite(cs)) throw new Error(`cannot put the playhead at ${cs}: that is not a moment`);
    this.#carried = 0;
    this.#moment = Math.min(Math.max(Math.floor(cs), 0), this.totalCs - 1);
    this.#ended = false;
    return this.#moment;
  }

  /**
   * Moves the clock by `wallMs` of real time and says what the moment came to.
   *
   * Returns the moment, or `null` when nothing moved: paused, or a delta too long to be one animation
   * frame. A caller that draws on every frame wants that difference, because redrawing the same moment
   * a hundred times while paused is a page burning a core to repaint a static picture.
   */
  advance(wallMs) {
    if (!this.#playing || !(wallMs >= 0) || wallMs > this.maxDeltaMs) return null;
    this.#carried += (wallMs / MS_PER_CS) * this.speed;
    // The whole centiseconds are spent and the remainder kept, so a 60 Hz browser showing a 100 Hz show
    // neither loses the fraction nor rounds every frame up and plays the show fast.
    const spent = Math.floor(this.#carried);
    if (spent === 0) return this.#moment;
    this.#carried -= spent;
    const ahead = this.#moment + spent;
    if (ahead < this.totalCs) {
      this.#moment = ahead;
      return this.#moment;
    }
    if (this.loop) {
      // Wrapping the overshoot rather than the whole show keeps a loop from drifting by a frame each
      // time round, which is the kind of bug that takes a year to notice and makes a two-minute show
      // start on the wrong frame.
      this.#moment = ahead % this.totalCs;
      return this.#moment;
    }
    this.#moment = this.totalCs - 1;
    this.#playing = false;
    this.#ended = true;
    return this.#moment;
  }
}
