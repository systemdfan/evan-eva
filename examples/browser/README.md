# The browser player

Nine files, no build step, no dependency: a WebAssembly module this repository builds, a page, and the
JavaScript that reads one through the other.

```sh
cargo build -p evan-wasm --target wasm32-unknown-unknown --profile wasm
python -m http.server                       # or any static server rooted at the repository
# http://localhost:8000/examples/browser/
```

Served from the repository root the page finds `target/wasm32-unknown-unknown/wasm/evan_wasm.wasm` and
`research/samples/` by itself. Anywhere else, name a module with `?module=/path/to/evan_wasm.wasm` or drop
a `.wasm` onto the page. There is no default URL to fall back to on purpose: a page that fetched its module
from somewhere else would be drawing with somebody else's build.

## What is where

Each file answers one question, and the answers are worth reading in this order because each one is shorter
and stranger than the last.

| File                                          | The one question it answers                                                             |
| --------------------------------------------- | --------------------------------------------------------------------------------------- |
| [`host.mjs`](host.mjs)                        | how a call is made: the five exports, the six verbs, what an answer is                   |
| [`clock.mjs`](clock.mjs)                      | where a show's time comes from: centiseconds against a wall clock                        |
| [`player.mjs`](player.mjs)                    | when to ask the module, and how often                                                    |
| [`stage.mjs`](stage.mjs)                      | what the answers do to a page                                                            |
| [`main.mjs`](main.mjs)                        | the wiring: four fetches, one player, the controls                                       |
| [`index.html`](index.html), [`page.css`](page.css) | the readouts `stage.mjs` writes to and the controls `main.mjs` reads from            |
| [`play.mjs`](play.mjs)                        | all of the above, checked with no browser in sight                                       |

`play.mjs` is the test. It loads the same module `smoke.mjs` beside `crates/evan-wasm` exercises, and it
does not repeat a single question from it: `smoke.mjs` asks whether the boundary answers, this asks whether
a show plays.

```sh
node examples/browser/play.mjs          # the four files this repository carries
node examples/browser/play.mjs --all    # every file in research/samples/
node examples/browser/play.mjs --clock  # the clock alone, no module
```

Exit `0` is everything answered, `1` is a failure, `2` is a module that could not be loaded. Every line it
prints is a sentence: `ok` or `FAIL`, and a failure carries the numbers it judged.

## Three things this page decides for itself

The format does not say them, and each one is labelled on the page as well as here.

**A centisecond is ten milliseconds.** `'P'` records count the show's length in hundredths of a second and
nothing in the plug-in says how fast they ran: `SetTimer`'s interval is still open work
([`docs/STATUS.md`](../../docs/STATUS.md)). So `1x` here means the file's own centiseconds against this
machine's clock, which is a host's answer to that question and not a claim about the plug-in's.

**How often a moment is looked at is not which moments are shown.** `redrawMs` is the page's tick interval;
the frame a moment lands on comes from the file's arithmetic, so a page drawing at 25 a second and a page
drawing at 60 are watching the same show.

**A skipped frame is a hole in the clock, not a gap in the numbers.** Whole frames go by with nothing drawn
whenever the moment moves past a frame's window, and that is reported from the clock (`plan.startCs` is
ahead of where the last window ended) rather than from a frame number. Frame numbers lie: a gated frame
shares the clock with the frame after it and no moment ever lands on it, so a player that counted number
gaps would report a loss at the start of `9vae-05munch` and at every gate in `M1O47NPI`. `play.mjs --all`
walks all fourteen files one centisecond at a time and fails if that fires anywhere.

## What it cannot show

Everything here is the same picture `evan frame --svg` writes, so it inherits that backend's open work and
not the browser's. A frame that needs something this build does not have says so in its
`data-eva-needs` attribute and in a line under the picture; the list is in
[`docs/STATUS.md`](../../docs/STATUS.md) and the drawing paths behind it in
[`docs/draw-path.md`](../../docs/draw-path.md).

One of those gaps is worth naming, because it looks like a bug in the page. A kind-3 object's string comes
back in the plan as bytes, and nothing places it: the box at `S+0..6` is read by
`Object::box_rect` (`crates/evan/src/scene.rs`) and no backend uses it, `Item::bounds` only walks points and
a string has none (`crates/evan/src/plan.rs:923-941`), and `crates/evan-view/src/svg.rs` closes an element
as soon as it has no geometry - which is also why the `data-eva-sjis` it documents never reaches the page.
The page says so in a line of its own, quoting the strings in the file's own bytes, rather than guessing
where the letters go. A browser has cp932; what is missing is the position, not the font.
