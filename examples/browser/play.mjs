// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//
// Runs the player over real files with no browser, and checks what it did.
//
// `crates/evan-wasm/smoke.mjs` asks the module questions. This asks whether the three files beside it
// agree with that module and with each other, which is a different question and the one a browser has
// no way to ask. A player's failures are the kind nobody reports: a show that plays 10 % fast still
// looks like a show, a frame whose events are read from the per-moment call asks a host for one page
// jump per animation frame, and a clock that throws its fraction away every 60 Hz frame ends a 43-second
// show four seconds early. None of those crash a page, and every one of them is arithmetic that can be
// checked against a file's own answers.
//
//   cargo build -p evan-wasm --target wasm32-unknown-unknown --profile wasm
//   node examples/browser/play.mjs                    # the samples in this repository
//   node examples/browser/play.mjs --all              # every sample on this machine
//   node examples/browser/play.mjs --clock            # the clock alone: no module, no files
//   node examples/browser/play.mjs build/evan_wasm.wasm one.eva two.eva
//
// Three passes per file:
//
//   * *windows* walks the show's own frame windows and checks they tile the clock. The player's whole
//     rule is "ask again when the moment leaves the window the last answer named", and that is only
//     safe if the windows cover the show with no gap and no overlap;
//   * *played* drives a `Clock` with a wall clock made of numbers, at a step smaller than the show's
//     shortest hold, and checks that nothing was skipped, refused, doubled or late;
//   * *fast* drives the same show in one step and checks the frames it steps over are reported instead
//     of swallowed.
//
// Exits 0 when every answer was what it should be, 1 when one was not, 2 when the module or a file was
// not there to ask.

import { readFile, readdir } from 'node:fs/promises';
import { fileURLToPath, pathToFileURL } from 'node:url';
import path from 'node:path';

import { load, isDrawing, isFile, withPatch } from './host.mjs';
import { Clock, MS_PER_CS } from './clock.mjs';
import { Player } from './player.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.join(here, '..', '..');
const corpus = path.join(repo, 'research', 'samples');

const argv = process.argv.slice(2);
const clockOnly = argv.includes('--clock');
const everything = argv.includes('--all');
const named = argv.filter((word) => !word.startsWith('--'));

const MODULE = named[0] ?? path.join(repo, 'target', 'wasm32-unknown-unknown', 'wasm', 'evan_wasm.wasm');

/** The four files this repository carries; the rest of the corpus is wherever someone rebuilt it. */
const COMMITTED = ['difc-gradient1_beziergon.eva', 'difc-mono_polyline.eva', 'difc-nested.eva', 'difc-zoom.eva'];

const failures = [];
let checks = 0;

function expect(what, held, detail) {
  checks += 1;
  if (held) {
    console.log(`ok    ${what}`);
    return;
  }
  failures.push(what);
  const why = detail === undefined ? '' : `\n      ${String(detail).replaceAll('\n', '\n      ')}`;
  console.log(`FAIL  ${what}${why}`);
}

/** A check that passes by refusing. */
function expectRefused(what, run) {
  let threw = null;
  try {
    run();
  } catch (cause) {
    threw = cause instanceof Error ? cause.message : String(cause);
  }
  expect(what, threw !== null, threw === null ? 'it was accepted' : threw);
}

/**
 * The two predicates a page branches on, checked against the shapes they are for.
 *
 * Both decide between "a picture" and "a sentence about why there is no picture", and getting it wrong
 * is not a crash: `isDrawing` that only matches a bare `<svg>` treats every drawing the module writes -
 * which all begin with an XML declaration - as a refusal, and a page built on it stops on the first
 * frame of the first file and shows nothing. This was the first thing this harness caught.
 */
function predicateChecks() {
  const declaration = '<?xml version="1.0" encoding="UTF-8"?>\n<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>\n';
  expect('a drawing the module writes is known to be one, declaration and all', isDrawing(declaration));
  expect('a drawing without a declaration is one too', isDrawing('<svg xmlns="http://www.w3.org/2000/svg"/>'));
  expect('a refusal is not a drawing', !isDrawing('{"eva":1,"verb":"frame","error":"45cs is past the end"}'));
  expect('a refusal that talks about a drawing is still not one', !isDrawing('{"error":"no <svg> could be written"}'));
  expect('nothing at all is not a drawing', !isDrawing(''));
  expect('a report is not a drawing', !isDrawing('source   research/samples/difc-zoom.eva\n'));

  expect('a file is known by its magic', isFile(new Uint8Array([0x23, 0x45, 0x56, 0x41])));
  expect('a report is not a file', !isFile(new TextEncoder().encode('{"eva":1}')));
  expect('an empty answer is not a file', !isFile(new Uint8Array(0)));

  const made = withPatch('remove 12', new Uint8Array([0x23, 1, 2, 3]));
  const head = new TextDecoder().decode(made.subarray(0, 9));
  expect(
    'a patch, the byte that ends it and the file are the one buffer the edit verb reads',
    head === 'remove 12' && made[9] === 0 && made.length === 14 && made.subarray(10).join() === '35,1,2,3',
    JSON.stringify({ head, length: made.length, file: [...made.subarray(10)] }),
  );
}

/**
 * The page: that the script, the view and the markup are about the same elements and the same files.
 *
 * No browser is needed, and none is fooled: nothing here knows what the page looks like. It checks only
 * the two ways a page like this goes quietly wrong - a readout whose element was renamed, and a link two
 * directories up that stopped pointing at the repository - which are exactly the drift this project's whole
 * method is a correction of.
 */
async function pageChecks() {
  const page = await readFile(path.join(here, 'index.html'), 'utf8');
  const script = await readFile(path.join(here, 'main.mjs'), 'utf8');
  const viewFile = await readFile(path.join(here, 'stage.mjs'), 'utf8');
  const onDisk = await readdir(here);

  const ids = new Set([...page.matchAll(/id="([^"]+)"/g)].map((one) => one[1]));
  const asked = new Map([...script.matchAll(/(\w+): document\.getElementById\('([^']+)'\)/g)].map((one) => [one[1], one[2]]));
  const missing = [...asked].filter(([, id]) => !ids.has(id));
  expect(
    'the script only asks for elements the page has',
    missing.length === 0,
    `no such element: ${missing.map(([name, id]) => `${name} -> #${id}`).join(', ')}`,
  );

  const dead = [...ids].filter((one) => ![...asked.values()].includes(one));
  expect('the page has no element no script reads', dead.length === 0, `nothing reads: ${dead.join(', ')}`);

  const wanted = [...new Set([...viewFile.matchAll(/refs\.(\w+)/g)].map((one) => one[1]))];
  const absent = wanted.filter((one) => !asked.has(one));
  expect(
    'the view only reaches for elements the script handed it',
    absent.length === 0,
    `not in refs: ${absent.join(', ')}`,
  );

  const loaded = [...page.matchAll(/(?:href|src)="([^"]+)"/g)].map((one) => one[1]).filter((one) => !one.startsWith('http') && !one.startsWith('#') && !one.startsWith('../../'));
  const missingFiles = loaded.filter((one) => !onDisk.includes(one));
  expect('the page loads files that are here', missingFiles.length === 0, `not in ${here}: ${missingFiles.join(', ')}`);

  // The page finds the module and the corpus two directories up, so a fresh clone and a build in the
  // default place are the same page. A third `..` would walk out of the repository and a 404 from a
  // web server says nothing about which of the two mistakes was made.
  const base = new URL('main.mjs', import.meta.url);
  const fromPage = (words) => new URL(words, base).href;
  const expectLink = (words, at) =>
    expect(`the page's ${words} link is this repository's`, fromPage(words) === `${pathToFileURL(at).href}/`, fromPage(words));
  expectLink('../../research/samples/', corpus);
  expect('the page finds the module where the build puts it', fromPage('../../target/wasm32-unknown-unknown/wasm/') === `${pathToFileURL(path.join(repo, 'target', 'wasm32-unknown-unknown', 'wasm')).href}/`, fromPage('../../target/'));

  const list = [...script.matchAll(/'([^']+\.eva)'/g)].map((one) => one[1]);
  expect(
    'the sample list on the page names no file twice',
    list.length > 0 && new Set(list).size === list.length,
    `${list.length} names, ${new Set(list).size} of them distinct`,
  );
  expect(
    'the file the page opens first is one a fresh clone has',
    COMMITTED.includes(list[0]),
    `it opens ${list[0]}`,
  );
}

/**
 * The clock, with no module, no browser and no picture in the way.
 *
 * This is the part of a player a browser cannot test: in a page, a show that played slightly wrong
 * looks like a show, and there is no bug report for looking slightly wrong.
 */
function clockChecks() {
  expectRefused('a show of no centiseconds is refused, because it has no frame to draw at any moment', () => new Clock({ totalCs: 0 }));
  expectRefused('a length that is not a whole number is refused', () => new Clock({ totalCs: 12.5 }));
  expectRefused('a length that is not a number is refused', () => new Clock({ totalCs: Number.NaN }));
  expectRefused('a speed of nothing is refused', () => new Clock({ totalCs: 10, speed: 0 }));
  expectRefused('a speed that runs backwards is refused', () => new Clock({ totalCs: 10, speed: -1 }));

  const clock = new Clock({ totalCs: 100 });
  clock.play();
  expect('a centisecond is ten milliseconds of wall time at 1x', clock.advance(10) === 1 && clock.advance(10) === 2);
  expect(
    'a paused clock says nothing moved, and does not move',
    (() => {
      clock.pause();
      return clock.advance(1000) === null && clock.moment === 2;
    })(),
  );
  expect(
    'a delta longer than a tab was hidden for is not treated as time that passed',
    (() => {
      clock.play();
      return clock.advance(10_000) === null && clock.moment === 2;
    })(),
  );
  expect('a delta exactly at that limit is still time', clock.advance(clock.maxDeltaMs) === 27);
  expect('a delta going backwards is refused', clock.advance(-10) === null && clock.moment === 27);

  const carried = new Clock({ totalCs: 100 });
  carried.play();
  // Six 60 Hz frames are 100.0 ms of a show that runs in hundredths: the fractions have to add up to
  // whole centiseconds, because a clock that dropped them would lose a centisecond every ten frames and
  // end a 43-second show four seconds early.
  for (let frame = 0; frame < 6; frame += 1) carried.advance(1000 / 60);
  expect('six 60 Hz frames are 10cs and not 9', carried.moment === 10, `came to ${carried.moment}cs`);

  const double = new Clock({ totalCs: 100, speed: 2 });
  double.play();
  double.advance(10);
  expect('2x puts twice as much of the show behind the same millisecond', double.moment === 2);

  const ended = new Clock({ totalCs: 10 });
  ended.play();
  // A hundred milliseconds at a time, because a single second would be the hidden-tab guard's business
  // rather than the show's: see the delta check above.
  for (let tenth = 0; tenth < 10; tenth += 1) ended.advance(100);
  expect('a show stops itself at its last centisecond', ended.moment === 9 && ended.ended && !ended.playing);
  expect('a show at its end is 90% through with a centisecond left', ended.progress === 0.9 && ended.remainingCs === 1);
  ended.play();
  expect('playing a show that ended starts it again from the first frame', ended.moment === 0 && !ended.ended);

  // The big deltas a loop actually gets: someone leaving a tab open overnight expects it to still be
  // running in the morning, so the hidden-tab guard is raised here rather than worked around. The steps
  // are 25ms, which is a quarter of a centisecond that binary floating point holds exactly, so the
  // no-drift claim below is about the clock and not about rounding.
  const looping = new Clock({ totalCs: 10, loop: true, maxDeltaMs: 10_000 });
  looping.play();
  looping.advance(50);
  expect('a clock that runs to the end of a looping show does not stop there', looping.moment === 5 && !looping.ended && looping.playing);
  looping.advance(50);
  expect('a loop comes back to its first centisecond', looping.moment === 0 && !looping.ended);
  for (let lap = 0; lap < 100; lap += 1) looping.advance(25);
  expect(
    'a hundred coarse steps are 25 laps of a 10cs show and land back on the first centisecond',
    looping.moment === 0,
    `came to ${looping.moment}cs`,
  );
  looping.advance(45);
  expect('a loop carries the overshoot into the next time round', looping.moment === 4, `came to ${looping.moment}cs`);

  const clamped = new Clock({ totalCs: 10 });
  expect('a seek past the end lands on the last frame, not past it', clamped.seek(1e9) === 9);
  expect('a seek before the start lands on the first', clamped.seek(-10) === 0);
  expect('a seek to half a centisecond is a whole one', clamped.seek(3.7) === 3);
  expectRefused('a seek to a moment that is not a number is refused rather than drawn', () => clamped.seek(Number.NaN));
  expect('a clock made for a show keeps the show, 1x and no loop', clamped.totalCs === 10 && clamped.speed === 1 && !clamped.loop);
  expect('a centisecond is a hundredth of a second', MS_PER_CS === 10);
}

/** The show's frame windows, in clock order, as the module itself reports them. */
function walk(host, file, time) {
  const made = [];
  let moment = 0;
  let guard = 0;
  while (moment < time.totalCs) {
    const plan = host.framePlan(file, moment);
    if (plan.error !== undefined) {
      return { made, ran: `the show's own arithmetic ran off its end at ${moment}cs: ${plan.error}` };
    }
    const end = plan.startCs + plan.holdCs;
    if (end <= moment) return { made, ran: `the window at ${moment}cs did not move the clock: ${plan.holdCs}cs hold` };
    made.push({ frame: plan.frame, start: plan.startCs, hold: plan.holdCs, end, at: moment, plan });
    moment = end;
    guard += 1;
    if (guard > time.frames + 1) return { made, ran: `more windows (${guard}) than the show has frames (${time.frames})` };
  }
  return { made, ran: null };
}

/**
 * Pass one: the windows tile the clock, and every moment a player means to ask about has a drawing.
 *
 * Everything the loop decides - when to ask again, what a moment past the end does, whether a negative
 * moment is a bug or the first frame - is a claim about the file here, before any clock is running.
 */
function windowChecks(host, name, file) {
  const time = host.timeline(file);
  expect(
    `${name}: the show reports a length, a frame count and a page count`,
    Number.isInteger(time.totalCs) && time.totalCs > 0 && Number.isInteger(time.frames) && time.frames > 0,
    JSON.stringify(time),
  );

  const { made, ran } = walk(host, file, time);
  expect(`${name}: the module's own frame windows cover the show`, ran === null, ran);

  const tiled = made.filter((one) => one.start !== one.at);
  expect(
    `${name}: every window starts where the clock found it, to the centisecond`,
    tiled.length === 0,
    tiled.map((one) => `frame ${one.frame}: found at ${one.at}cs, says it starts at ${one.start}cs`).join('; '),
  );

  const offset = made.filter((one) => one.plan.offsetCs !== 0);
  expect(
    `${name}: the first centisecond of a window is 0cs into it`,
    offset.length === 0,
    offset.map((one) => `frame ${one.frame} said ${one.plan.offsetCs}cs`).join('; '),
  );

  const short = made.filter((one) => one.hold < 1);
  expect(
    `${name}: a frame a moment can land on holds at least one centisecond`,
    short.length === 0,
    short.map((one) => `frame ${one.frame} holds ${one.hold}cs`).join('; '),
  );

  const total = made.reduce((sum, one) => sum + one.hold, 0);
  expect(
    `${name}: the windows add up to the show, which is what "ask again at the end of the hold" needs`,
    total === time.totalCs && made[made.length - 1].end === time.totalCs,
    `${total}cs of windows over a ${time.totalCs}cs show`,
  );

  const back = made.filter((one, index) => index > 0 && one.frame <= made[index - 1].frame);
  expect(`${name}: frame numbers go forward with the clock`, back.length === 0, `${back.length} step(s) did not`);

  // The last centisecond of a hold is still that frame: this is why `moment >= start + hold` is the right
  // test for a new frame and `>` is wrong, which would show one frame for two centiseconds.
  const strayed = made.filter((one) => {
    const late = host.framePlan(file, one.end - 1);
    return late.frame !== one.frame || late.startCs !== one.start || late.offsetCs !== one.hold - 1;
  });
  expect(
    `${name}: the last centisecond of a hold is the same frame, one cs further into it`,
    strayed.length === 0,
    strayed.map((one) => `frame ${one.frame} at ${one.end - 1}cs: ${JSON.stringify(one.plan.frame)} then ${JSON.stringify(host.framePlan(file, one.end - 1).frame)}`).join('; '),
  );

  const first = host.framePlan(file, -1);
  const also = host.framePlan(file, -7);
  expect(
    `${name}: a moment nobody asked for is the first window, and a negative moment is 0cs`,
    first.frame === made[0].frame && first.startCs === 0 && also.frame === made[0].frame,
    JSON.stringify({ first, also, expected: made[0] }),
  );

  const past = host.framePlan(file, time.totalCs);
  const far = host.framePlan(file, time.totalCs + 1000);
  expect(
    `${name}: a moment at the end of the show is refused with a sentence, not with a blank frame`,
    typeof past.error === 'string' && past.error.includes(`${time.totalCs}cs`) && typeof far.error === 'string',
    JSON.stringify(past),
  );

  const blank = [];
  const wronglySized = [];
  for (const one of made) {
    const svg = host.frameSvg(file, one.at);
    if (!isDrawing(svg)) {
      blank.push(one.frame);
      continue;
    }
    // The root element says its size twice, in the page's pixels and in the format's sixteenths. A page
    // that laid the picture out from one of them and not the other is the difference between a show that
    // fills the window and one in the corner.
    const root = /<svg[^>]*\swidth="([\d.]+)" height="([\d.]+)" viewBox="0 0 (\d+) (\d+)" data-eva-unit="1\/16px">/.exec(svg);
    if (root === null || Number(root[1]) <= 0 || Math.abs(Number(root[3]) - Number(root[1]) * 16) > 0.001) {
      wronglySized.push(one.frame);
    }
  }
  expect(`${name}: every window has a drawing at its start`, blank.length === 0, `no picture at frame(s) ${blank.join(', ')}`);
  expect(
    `${name}: a drawing's root element agrees about its own size, in pixels and in sixteenths`,
    wronglySized.length === 0,
    `frame(s) ${wronglySized.join(', ')}`,
  );

  const events = made.filter((one) => {
    const shown = (one.plan.events ?? []).filter((event) => event.kind === 'frameShown');
    return shown.length !== 1 || shown[0].frame !== one.frame || shown[0].holdCs !== one.hold;
  });
  expect(
    `${name}: every window says "this frame is showing" exactly once, with its own frame and hold`,
    events.length === 0,
    events.map((one) => `frame ${one.frame}: ${JSON.stringify(one.plan.events)}`).join('; '),
  );

  const never = [];
  for (let frame = 0; frame < time.frames; frame += 1) {
    if (!made.some((one) => one.frame === frame)) never.push(frame);
  }
  // A gated frame shares the clock with the frame after it, and a frame whose page declares no duration
  // gets no clock at all, so a moment never lands on either - see docs/format/timeline.md. The count is
  // printed rather than asserted beyond "not all of them", because which frames those are is a property
  // of the file, and the player's job is to step over them without calling it a skipped frame.
  expect(
    `${name}: some frames of the show are reachable and at least one drawing per reachable frame`,
    made.length > 0 && never.length < time.frames,
    `reachable ${made.length} of ${time.frames}`,
  );
  console.log(
    `      ${name}: ${time.frames} frame(s) over ${time.totalCs}cs, ${made.length} reachable` +
      (never.length > 0 ? ` (never shown: ${never.join(', ')})` : '') +
      `, holds ${Math.min(...made.map((one) => one.hold))}-${Math.max(...made.map((one) => one.hold))}cs`,
  );
  return { time, made };
}

/**
 * Pass two: the whole show, at its own speed, on a wall clock made of numbers.
 *
 * The step is smaller than the show's shortest hold, so this pass cannot skip a frame by accident: a
 * hole reported here is the player inventing one. That is not a hypothetical - a show whose first frame
 * is gated opens on frame 1, and a player that compared frame *numbers* would report a skipped frame at
 * the very start of `9vae-05munch` and at every `'D`' gate in `M1O47NPI`.
 */
function playedChecks(host, name, file, { time, made }) {
  const shortest = Math.min(...made.map((one) => one.hold));
  const csPerStep = Math.max(1, Math.min(10, Math.floor(shortest / 2)));
  const step = csPerStep * MS_PER_CS;
  const clock = new Clock({ totalCs: time.totalCs });

  // A view is the five callbacks; what each was called with is kept alongside them under its own name,
  // because a callback and its log cannot share a key - which is the first thing this harness got wrong,
  // and got quietly: `view.holes.length` on a function is its number of arguments.
  const view = {
    draws: 0,
    shown: [],
    plans: [],
    skipped: [],
    refusals: [],
    ends: 0,
    frame: (one) => {
      view.draws += 1;
      view.shown.push(one);
    },
    events: (plan) => view.plans.push(plan),
    holes: (hole) => view.skipped.push(hole),
    refused: (why) => view.refusals.push(why),
    ended: () => {
      view.ends += 1;
    },
  };
  const player = new Player({ host, file, view, clock });
  // The clock is what has to be started: `tick` never starts anything, because in a page the loop belongs
  // to the page and a player that ran its own would be two loops moving one clock. Every frame here is
  // driven by the numbers below, which is the only way a show's timing can be checked at all.
  clock.play();

  let ms = 0;
  for (const limit = time.totalCs * MS_PER_CS + step; ms <= limit && !clock.ended; ms += step) {
    player.tick(ms);
  }
  const last = ms - step;

  const outside = view.shown.filter((one) => !(one.plan.startCs <= one.moment && one.moment < one.plan.startCs + one.plan.holdCs));
  expect(
    `${name}: every drawing was asked for a moment inside the frame it showed`,
    outside.length === 0,
    outside.slice(0, 3).map((one) => `${one.moment}cs in frame ${one.plan.frame}`).join('; '),
  );

  expect(
    `${name}: the frame and its events were asked for once per frame, not once per drawing`,
    view.plans.length === player.stats.plans && view.plans.length <= view.draws,
    `${view.plans.length} plans over ${view.draws} drawings`,
  );

  const twice = view.plans.filter((plan, index) => index > 0 && plan.frame === view.plans[index - 1].frame);
  expect(
    `${name}: no frame was shown twice in a row while the clock was moving forward`,
    twice.length === 0,
    `frame ${twice[0]?.frame} twice`,
  );

  expect(
    `${name}: nothing was refused while the show ran from end to end at its own speed`,
    view.refusals.length === 0,
    JSON.stringify(view.refusals[0]),
  );

  expect(
    `${name}: no whole frame was stepped over, so gated frames are not counted as holes`,
    view.skipped.length === 0,
    JSON.stringify(view.skipped[0]),
  );

  const back = view.plans.filter((plan, index) => index > 0 && plan.frame < view.plans[index - 1].frame);
  expect(`${name}: the picture never went back to an earlier frame`, back.length === 0, `${back.length} step(s) did`);

  expect(
    `${name}: the show ran out by itself at its last centisecond, and the loop stopped with it`,
    clock.ended && clock.moment === time.totalCs - 1 && view.ends === 1 && !player.running,
    `${clock.moment}cs of ${time.totalCs}, told ${view.ends} time(s), running ${player.running}`,
  );

  expect(
    `${name}: it took the wall time the show's own centiseconds say it should`,
    Math.abs(last - (time.totalCs - 1) * MS_PER_CS) <= step,
    `${last}ms for a ${time.totalCs}cs show: ${(time.totalCs - 1) * MS_PER_CS}ms expected, one step is ${step}ms`,
  );

  const frames = view.shown.map((one) => one.plan.frame);
  expect(
    `${name}: the last thing drawn was the show's last frame, at its last centisecond`,
    frames[frames.length - 1] === made[made.length - 1].frame && view.shown[view.shown.length - 1].moment === time.totalCs - 1,
    `frame ${frames[frames.length - 1]} at ${view.shown[view.shown.length - 1]?.moment}cs, expected ${made[made.length - 1].frame} at ${time.totalCs - 1}cs`,
  );

  expect(
    `${name}: the module was asked for no more plans than the show has frames`,
    player.stats.plans <= time.frames && player.stats.draws === view.draws && player.stats.plans > 0,
    JSON.stringify(player.stats),
  );

  // A page's second verb: new bytes under the same player, which is what an edit or an undo is. The
  // counts are taken before each call rather than compared with each other afterwards, because the view
  // and the player count the same drawings and "one more than the other" is a claim that can never come
  // true - which is how this harness first managed to fail a player that was working.
  const before = view.draws;
  const again = player.show(file, { at: 0 });
  expect(
    `${name}: the same bytes handed back to the player are a show again, from its first frame`,
    again !== null && view.draws === before + 1 && player.frame === made[0].frame,
    again === null ? 'nothing was drawn' : `frame ${player.frame}, ${view.draws - before} drawing(s)`,
  );

  const middle = Math.floor(time.totalCs / 2);
  const sought = view.draws;
  const seeked = player.seek(middle);
  expect(
    `${name}: a seek draws the moment it was asked for, with the clock stopped`,
    seeked !== null && seeked.moment === middle && !clock.playing && view.draws === sought + 1,
    JSON.stringify(seeked && { moment: seeked.moment, frame: seeked.plan.frame, drew: view.draws - sought }),
  );

  const paused = view.draws;
  expect(
    `${name}: a drawing asked for while paused does not start the clock again`,
    player.draw(middle) !== null && !clock.playing && view.draws === paused + 1,
    `${view.draws - paused} drawing(s) while paused=${!clock.playing}`,
  );

  // A pause the length of a coffee break, and the frame that comes after it. Without re-basing, the first
  // tick back measures the whole pause as one frame's delta and the show comes back somewhere else - which
  // is the failure a person who pressed pause would blame on the file.
  player.seek(0);
  player.play();
  player.tick(1_000);
  player.tick(1_016);
  const beforeResume = player.clock.moment;
  player.pause();
  player.play();
  player.tick(601_016);
  expect(
    `${name}: a ten-minute pause moves the show on by nothing, and the frame after it by one frame's worth`,
    player.clock.moment - beforeResume <= 1,
    `${beforeResume}cs to ${player.clock.moment}cs across a 600s pause`,
  );
  player.pause();

  return { player, view };
}

/**
 * Pass three: the show in one step.
 *
 * A person dragging a scrubber across a 43-second show is the fast case, and the frames it steps over
 * fired their events while nobody was looking. Saying so is the whole check: a player that quietly
 * skipped them loses a page jump or a sound, and the page looks like it played the file.
 */
function fastChecks(host, name, file, { time, made }) {
  const clock = new Clock({ totalCs: time.totalCs, speed: time.totalCs });
  clock.play();
  const view = { frames: [], plans: 0, holes: [], refusals: [] };
  const player = new Player({
    host,
    file,
    view: {
      frame: (one) => view.frames.push(one.plan.frame),
      events: () => {
        view.plans += 1;
      },
      holes: (hole) => view.holes.push(hole),
      refused: (why) => view.refusals.push(why),
    },
    clock,
  });
  player.tick(0);
  player.tick(2 * MS_PER_CS);

  const skipped = made.length - view.plans;
  expect(
    `${name}: one giant step still ends the show, still stays inside it, and ends on its last frame`,
    clock.ended && view.refusals.length === 0 && view.frames[view.frames.length - 1] === made[made.length - 1].frame,
    JSON.stringify({ ended: clock.ended, moment: clock.moment, frames: view.frames, refusals: view.refusals[0] }),
  );

  expect(
    `${name}: the frames the giant step skipped are reported, and only those frames`,
    view.holes.length === (skipped > 0 ? 1 : 0),
    `${view.holes.length} hole(s) reported for ${skipped} skipped frame(s) of ${made.length}: ${JSON.stringify(view.holes)}`,
  );
  expect(
    `${name}: two steps show at most two frames, and a longer show loses the ones that are reported`,
    view.plans <= 2 && (made.length <= 2 || skipped > 0),
    `${view.plans} of ${made.length} frame(s) in two steps`,
  );
}

/** Which files to play: those named, or the corpus, or the four in this repository. */
async function files() {
  if (named.length > 1) return named.slice(1).map((one) => path.resolve(one));
  const have = (await readdir(corpus)).filter((one) => one.endsWith('.eva'));
  const wanted = everything ? have : COMMITTED.filter((one) => have.includes(one));
  if (wanted.length === 0) {
    throw new Error(`no .eva file to play in ${corpus}: run tools/eva_fetch.py, or name files on the command line`);
  }
  return wanted.map((one) => path.join(corpus, one));
}

async function main() {
  await pageChecks();
  predicateChecks();
  clockChecks();
  if (clockOnly) return;
  const host = await load(await readFile(MODULE));
  expect(`the module answered abi ${host.abi} and called itself ${host.version}`, host.abi === 1 && /^\d+\.\d+\.\d+/.test(host.version));
  for (const file of await files()) {
    const bytes = await readFile(file);
    const name = path.basename(file);
    const made = windowChecks(host, name, bytes);
    playedChecks(host, name, bytes, made);
    fastChecks(host, name, bytes, made);
  }
}

// The exit code is set rather than `process.exit`-ed: a script that quits while its output is still on
// its way into a pipe can abort before the last line is read, and a finding nobody read is a finding
// that did not happen.
try {
  await main();
  if (failures.length > 0) {
    console.error(`\n${failures.length} of the ${checks} answers were not what they should be:`);
    for (const what of failures) console.error(`  - ${what}`);
    process.exitCode = 1;
  } else {
    // The count is printed rather than written into the documentation, because a page that says "the
    // player was asked 40 questions" and a harness that asks 44 are the kind of drift this project keeps
    // having to correct.
    console.log(`\nanswered all ${checks} questions it was asked`);
  }
} catch (cause) {
  console.error(cause instanceof Error ? cause.message : String(cause));
  process.exitCode = 2;
}
