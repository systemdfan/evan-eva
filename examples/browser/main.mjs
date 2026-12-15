// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//
// The page: get a module, get a file, get a clock, and let the player run.
//
// Nothing here knows anything about the format. It is the wiring - four fetches, one `Player`, one set of
// controls - and every decision it makes that could be argued about is argued about in the file that owns
// it: the clock in `clock.mjs`, when to ask the module in `player.mjs`, what a picture looks like in
// `stage.mjs`, how a call is made in `host.mjs`. That is the reason this file is the shortest one.
//
// Served from the repository root it finds the module where `cargo build` left it:
//
//   cargo build -p evan-wasm --target wasm32-unknown-unknown --profile wasm
//   python -m http.server            # then http://localhost:8000/examples/browser/
//
// Served from anywhere else, point it at a module with `?module=/path/to/evan_wasm.wasm`, or drop the
// `.wasm` onto the page. A page that fetched a module from a CDN would be a page whose drawing depends on
// somebody else's build, so there is no default URL to fall back to.

import { load } from './host.mjs';
import { Clock } from './clock.mjs';
import { Player } from './player.mjs';
import { createStage } from './stage.mjs';

/**
 * The corpus, as `research/samples/README.md` names it.
 *
 * The four `difc-*` files are in this repository; the rest are other people's work and are only here on
 * the machines that ran `tools/eva_fetch.py`. Each is tried and marked absent when the fetch fails, which
 * is why there is a list here at all: a player that can only draw the four small files is not showing what
 * the format looks like.
 */
const SAMPLES = [
  'difc-mono_polyline.eva',
  'difc-gradient1_beziergon.eva',
  'difc-nested.eva',
  'difc-zoom.eva',
  '9vae-00wara.eva',
  '9vae-01nakinosuke.eva',
  '9vae-02komatta.eva',
  '9vae-03animeko.eva',
  '9vae-04waraparts.eva',
  '9vae-05munch.eva',
  '9vae-06transform.eva',
  '9vae-stamp.eva',
  '9vae-stamp_eng.eva',
  'M1O47NPI.eva',
];

const CORPUS = new URL('../../research/samples/', import.meta.url);
const DEFAULT_MODULE = new URL('../../target/wasm32-unknown-unknown/wasm/evan_wasm.wasm', import.meta.url);

const refs = {
  stage: document.getElementById('stage'),
  title: document.getElementById('title'),
  read: document.getElementById('read'),
  clock: document.getElementById('clock'),
  plan: document.getElementById('plan'),
  needs: document.getElementById('needs'),
  cost: document.getElementById('cost'),
  log: document.getElementById('log'),
  note: document.getElementById('note'),
  bar: document.getElementById('bar'),
  play: document.getElementById('play'),
  restart: document.getElementById('restart'),
  loop: document.getElementById('loop'),
  speed: document.getElementById('speed'),
  redraw: document.getElementById('redraw'),
  alpha: document.getElementById('alpha'),
  points: document.getElementById('points'),
  bounds: document.getElementById('bounds'),
  named: document.getElementById('named'),
  text: document.getElementById('text'),
  files: document.getElementById('files'),
  samples: document.getElementById('samples'),
  module: document.getElementById('module'),
};

const stage = createStage(refs);
let host = null;
let player = null;

/** One line at the top of everything, because a page that fails quietly teaches nobody anything. */
function announce(text) {
  refs.note.textContent = text;
}

async function fetchBytes(url) {
  const answer = await fetch(url);
  if (!answer.ok) throw new Error(`${url}: ${answer.status} ${answer.statusText}`);
  return new Uint8Array(await answer.arrayBuffer());
}

async function start() {
  const asked = new URLSearchParams(location.search).get('module');
  const url = asked === null ? DEFAULT_MODULE : new URL(asked, location.href);
  try {
    host = await load(await fetchBytes(url));
  } catch (cause) {
    announce(
      `no module at ${url}: ${cause.message}. Build it with ` +
        '`cargo build -p evan-wasm --target wasm32-unknown-unknown --profile wasm`, serve this page from the ' +
        'repository root, or name a file with ?module=',
    );
    return;
  }
  refs.module.textContent = `module evan_wasm.wasm ${host.version}, interface ${host.abi}`;
  await listSamples();
  await open(SAMPLES[0]);
}

/**
 * The list on the page, from the one array above, with each entry marked present or absent.
 *
 * The page could have had fourteen links written out and this file could have had fourteen names, which is
 * how a file ends up in one and not the other.
 */
async function listSamples() {
  refs.samples.textContent = '';
  const links = SAMPLES.map((name) => {
    const link = document.createElement('a');
    link.href = '#';
    link.textContent = name.replace(/\.eva$/, '');
    link.dataset.file = name;
    link.addEventListener('click', (event) => {
      event.preventDefault();
      open(name);
    });
    const row = document.createElement('li');
    row.append(link);
    refs.samples.append(row);
    return link;
  });
  await Promise.all(links.map(mark));
}

/** Whether this sample is on this machine - which a page cannot know, only ask. */
async function mark(link) {
  try {
    const bytes = await fetchBytes(new URL(link.dataset.file, CORPUS));
    link.title = `${bytes.length} bytes`;
  } catch {
    link.dataset.absent = 'yes';
    link.title = 'not on this machine: run tools/eva_fetch.py, or drop the file below';
  }
}

/** Loads a file and shows its first frame, paused. */
async function open(name, bytes) {
  if (!host) {
    announce('no module yet, so nothing can be read.');
    return;
  }
  let file = bytes;
  if (file === undefined) {
    try {
      file = await fetchBytes(new URL(name, CORPUS));
    } catch (cause) {
      announce(`${name} is not here: ${cause.message}`);
      return;
    }
  }
  let time;
  try {
    time = host.timeline(file);
  } catch (cause) {
    announce(`${name} is not a file this module can read: ${cause.message}`);
    return;
  }
  stage.showFile(name, time, host);
  // A new show starts paused on its first frame: a person who asked to see a file wants to see it, and a
  // page that started running taught them nothing about where the beginning was.
  player = new Player({
    host,
    file,
    view: stage.view,
    clock: new Clock({ totalCs: time.totalCs, loop: refs.loop.checked, speed: Number(refs.speed.value) }),
    redrawMs: Number(refs.redraw.value),
    svgOptions: svgOptions(),
  });
  stage.setPlaying(false);
  player.seek(0);
  for (const link of refs.samples.querySelectorAll('a')) {
    link.dataset.current = String(link.dataset.file === name);
  }
}

/** The drawing's switches, straight off the page. */
function svgOptions() {
  return {
    alpha: refs.alpha.checked,
    points: refs.points.checked,
    bounds: refs.bounds.checked,
    namedOnly: refs.named.checked,
  };
}

function toggle() {
  if (!player) return;
  if (player.clock.playing) {
    player.pause();
    stage.setPlaying(false);
    return;
  }
  player.play();
  stage.setPlaying(true);
}

/**
 * The page's own frame, which is the only thing that keeps the readouts true.
 *
 * `player.tick` does the module's work; this says where the playhead got to even on a frame that drew
 * nothing - which is most of them, since a show holds its frames for a hundred centiseconds and a browser
 * asks sixty times a second. The bar and the number come from here rather than from the drawing for that
 * reason, and `player.tick` is called before the readout so the picture on screen is never older than the
 * number beside it.
 */
function pump(now) {
  if (player?.clock.playing) {
    player.tick(now);
    stage.at(player.clock.moment);
    if (player.clock.ended) stage.setPlaying(false);
  }
  requestAnimationFrame(pump);
}

refs.play.addEventListener('click', toggle);
refs.restart.addEventListener('click', () => player?.seek(0));
refs.bar.addEventListener('input', () => {
  player?.seek(Number(refs.bar.value));
  stage.at(Number(refs.bar.value));
});
refs.speed.addEventListener('change', () => {
  if (player) player.clock.speed = Number(refs.speed.value);
});
refs.redraw.addEventListener('change', () => {
  if (player) player.redrawMs = Number(refs.redraw.value);
});
refs.loop.addEventListener('change', () => {
  if (player) player.clock.loop = refs.loop.checked;
});
for (const box of [refs.alpha, refs.points, refs.bounds, refs.named]) {
  box.addEventListener('change', () => {
    if (!player) return;
    // The switches are arguments to the drawing, not post-processing of one: the picture on screen is the
    // one the old switches made, and the next one may be a hundred centiseconds away. Asking for the same
    // moment again is what a checkbox means, and it is the same call the scrubber makes.
    Object.assign(player.svgOptions, svgOptions());
    player.draw();
  });
}

refs.files.addEventListener('change', async () => {
  const file = refs.files.files[0];
  if (file) await open(file.name, new Uint8Array(await file.arrayBuffer()));
});

// A `.wasm` dropped on the page is the other way to run a build that is not where this page expected one.
document.addEventListener('dragover', (event) => event.preventDefault());
document.addEventListener('drop', async (event) => {
  event.preventDefault();
  const file = event.dataTransfer?.files?.[0];
  if (!file) return;
  const bytes = new Uint8Array(await file.arrayBuffer());
  if (file.name.endsWith('.wasm')) {
    host = await load(bytes);
    refs.module.textContent = `module ${file.name} ${host.version}, interface ${host.abi}`;
    await listSamples();
    return;
  }
  await open(file.name, bytes);
});

document.addEventListener('keydown', (event) => {
  if (event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement) return;
  const step = event.shiftKey ? 50 : 1;
  switch (event.key) {
    case ' ':
      event.preventDefault();
      toggle();
      break;
    case 'ArrowLeft':
      event.preventDefault();
      player?.seek(player.clock.moment - step);
      break;
    case 'ArrowRight':
      event.preventDefault();
      player?.seek(player.clock.moment + step);
      break;
    case 'Home':
      event.preventDefault();
      player?.seek(0);
      break;
    case 'End':
      event.preventDefault();
      if (player) player.seek(player.clock.totalCs - 1);
      break;
    default:
  }
});

requestAnimationFrame(pump);
start();
