---
name: verify-neser
description: NESER's verification skill, named by `verification_skill` in .cerebro/project.conf. Psylocke verifies merged beads by running the merged build herself - the web frontend in Chrome first, the desktop binary's headless capture where the web cannot show it, and the navigator only for what neither can settle (sound, feel, a real gamepad or phone, the desktop window). She batches related beads into one look, loads every ROM without a file picker, explores near the change, then presents the evidence, a recommended verdict per bead and proposed follow-ups.
---

# Verifying NESER beads

This skill **extends `verify-bead`; it does not replace it.** Load `verify-bead` first and follow
it, together with `agents/verifier.md`: the candidates, the fresh `origin/main` worktree
(`.cerebro/worktrees/psylocke`), the commit check, `verification=pending`, the sha in every
verdict, the report written onto the bead before asking, *The navigator's window*, the recipes in
*Taking the verdict*, and the end of a pass. Where this file is more specific, this file wins. It
adds: choosing the witness, batching, a private origin, loading ROMs by script, reading the
emulator's state, the desktop, human checks, and exploration.

Every question follows the verifier's state contract (*Telling the fleet view what you are doing*):
the question tool's hook writes `asking` and `working` for you, and only a prose question or a
"say when" wait takes the three actions. In a batch, `--bead` is the first bead of the batch.

## Choose the witness

The classification decides *whether* a bead is looked at (`app_paths` covers `src/`, `web/`,
`scripts/`, `shaders/`, `assets/`); never widen or narrow it by judgement. This table decides *how*.
Automate as far down the list as the bead allows, and use the first witness that can show every
criterion; add a second only for a criterion the first cannot reach.

| What the bead changed | Primary witness | Second witness |
|---|---|---|
| `web/` UI, layout, dialogs, settings, library, recording, netplay | the web frontend in Chrome | — |
| An emulation core (`src/nes`, `src/gb`, `src/gba`, `src/snes`, mappers, `src/platform`) | the web frontend running the ROM the bead names | a desktop headless capture of the same ROM |
| An N64 core (`src/n64`) | the web frontend running the ROM the bead names (N64 there is experimental and below full speed, so give a ROM longer to settle, and its sound has quiet gaps while it runs behind, which is not a finding) | a desktop headless capture of the same ROM |
| An N64 core, where the bead's acceptance is exactness or speed | the headless runners: `cargo test --all-features --lib n64::integration_tests` (`nemu64.rs`, `krom_cpu`, `krom_cp0`, `krom_cp1`), judged on their results (run the same command at the parent for a sibling that fails); `n64_lockstep` for behaviour that must not change (`--record` on the parent's build, `--against` on the bead's); for speed, `n64_bench` or `n64_run --speed`, never how the browser feels. Compare with the parent using the same ROMs and options, built `--release`; then look in the browser as in the row above, for a visible regression | nemu64-test's own ISViewer output: `NEMU64_DUMP=<file>` keeps the whole text the ROM printed, for reading which tests it ran and failed (only the `nemu64.rs` runner writes it; the krom runners have no dump) |
| `shaders/`, filters, palettes, colour correction | the web frontend (it ships the same filters where it has them) | headless capture for a desktop-only filter, the navigator for the window |
| The desktop frontend only (window, overlays, debugger windows, TUI, gamepad mapping, `neser.conf`) | headless capture for anything it renders | **the navigator** with the window prepared |
| `scripts/` developer tooling (mappertool, reference capture, diff tools) | run the tool from the verification tree as a developer would; its output is the evidence | — |

The web and desktop run one Rust core, so a core fix proven in the browser is proven for both; the
headless capture is the cheap second witness when a frame must match a golden image or the bead
names the desktop. A classified bead that changes nothing anyone can notice (a test-only change
under `src/`) still gets a brief look; say in the report that it found nothing visible to check.

## Batch beads into one look

The web build (`pnpm start` builds the wasm and the bundle, minutes cold) is the expensive part, so
share it. After the candidate lists and the epic sweeps, group the ordinary candidates:

- **Together**: beads at the same `origin/main` sha that share a journey: the same console, the
  same test-ROM suite, or the same UI surface (the library, the control bar, settings, save states,
  Record, Play together, phone layout).
- **Apart**: a bead whose look needs storage the others would spoil, and a reopened
  `verification:failed` bead, whose rebuild deserves its own look.
- **At most four beads per batch**, because the verdict call asks one question per bead.

Say each batch and its reason in one line before launching ("batch A: nr-abc, nr-def, both SNES
save states, one run at `<short sha>`"). One `prepare-worktree` and its one sha cover the whole
batch: never reset or rebuild the tree between its beads, and never under a running server. Then
per batch: clear the private origin's storage (below), prepare each bead (verify-bead's
*Prepare*, one checklist per bead), launch once, walk the beads in the cheapest order keeping one
evidence log per bead (a shared screenshot is named in both logs), make **one** human hand-off,
explore once, write **one report per bead**, and ask the batch's verdicts in **one** call. Each bead
passes or fails on its own evidence.

## Judge speed from a browser you launched

Frame rate and frame time are read from a Chrome that Playwright launched (`chromium.launch` with
`channel: "chrome"`), never from the Claude in Chrome extension's tab: there Super Mario 64 ran at
16-20 fps and 50-65 ms a frame while the same build ran at 60 fps in a launched Chrome (nr-obnm).

## Launch on a private origin

This overrides the declared port and verify-bead's occupied-port question. The navigator's
`localhost:8000` holds their recent games, save states, previews and SNES firmware in IndexedDB,
which cannot be snapshotted cheaply, so the look never runs there. Run the declared command on an
origin of your own instead:

1. Pick the first free port from **8090 to 8094** (below the producers' blocks at 8100+), checking
   each with `lsof -nP -iTCP:<port> -sTCP:LISTEN`. Never stop or reuse what holds one. None free is
   a blocker to report.
2. From `.cerebro/worktrees/psylocke`, start the declared web command with that port, in the
   background, and wait until the port answers:
   `NESER_WEB_PORT=<port> pnpm start` (the conf's comment names `NESER_WEB_PORT` as the override).
   A build that fails is a finding at that sha, not a reason to try another command.
3. Open `http://localhost:<port>/` in a tab of your own (verify-bead's *The navigator's window*).
   Before each batch, give the origin a known empty state; it is yours, so clearing it is safe.
   The app holds its databases open, so the deletes finish only once the page has gone: clear,
   reload, then confirm.

   ```js
   { localStorage.clear(); sessionStorage.clear();
     for (const db of await indexedDB.databases()) indexedDB.deleteDatabase(db.name);
     location.reload(); }
   ```

   ```js
   { const records = {};
     for (const { name } of await indexedDB.databases()) {
       const db = await new Promise((ok, no) => {
         const r = indexedDB.open(name); r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
       for (const store of db.objectStoreNames)
         records[`${name}/${store}`] = await new Promise((ok) => {
           const r = db.transaction(store).objectStore(store).count(); r.onsuccess = () => ok(r.result); });
       db.close(); }
     ({ records, localStorageKeys: localStorage.length }) }
   ```

   The app recreates its databases at start-up, so names in `records` are expected; every count
   must be 0, and `localStorageKeys` 0. A count above 0 means a delete was blocked: clear again.

   **Defeat the HTTP cache too.** The reset above leaves Chrome's HTTP cache alone, and
   `python -m http.server` sends only `Last-Modified`, so a ROM fetched on this port in an earlier
   pass is served stale (nr-7vag was first shown its pre-fix ROM this way). Recent games' "Play
   again" also replays stored bytes. After the clear, and before loading any ROM during the look
   (exploration included), force-refresh it (`<rom>` is its `/roms/...` path, each segment
   `encodeURIComponent`-encoded as the library spells it) and compare it with the tree:

   ```js
   { for (const k of await caches.keys()) await caches.delete(k);
     const bytes = await (await fetch("/roms/<rom>", { cache: "reload" })).arrayBuffer();
     const h = await crypto.subtle.digest("SHA-256", bytes);
     [...new Uint8Array(h)].map((b) => b.toString(16).padStart(2, "0")).join("") }
   ```

   Run `shasum -a 256 .cerebro/worktrees/psylocke/<path to the ROM in the tree>` and require the two
   hashes to be equal; a mismatch is a blocker, not a finding. Load the ROM from the library or the
   file input afterwards, never through a recent game's "Play again". A ROM from the file server
   (below) gets the same `cache: "reload"` fetch in the load snippet and the same hash check.

   A bead about state that carries between visits (recent games, saves, settings, firmware) builds
   that state on this origin during the look. Name the port in the report: "verified on
   http://localhost:8090, a private origin".

**A file server for everything else.** The bundled library serves only the NES test ROMs
(`web/roms` links `roms/nes/automated_tests` and `manual_tests`). For Game Boy, GBA, SNES and N64
test ROMs, a mockup under `docs/ui/`, a headless capture, or a file the navigator pointed you to,
start the read-only CORS server `scripts/serve_cors.py` on the first free port from **8095 to 8099**, from the
verification tree (the main checkout may be on another branch):

```bash
cd .cerebro/worktrees/psylocke
python3 -I scripts/serve_cors.py <fport> <directory>   # e.g. roms/gb/automated_tests
```

Serve the narrowest directory that holds what you need, and stop only the servers you started.

## Load a ROM without a file picker

Clicking `#library-choose` or the file input opens a native picker you cannot drive. Use one of:

- **A bundled NES test ROM**: type its name in the library search (`#library-search`, the `/` key)
  and click it, as a player would. Prefer this whenever the ROM is bundled: it is the player path.
- **Any other file**: fetch it from the file server and hand it to the game-file input, as a drop
  or a pick would. The file name's extension chooses the console, so keep it.

  ```js
  { const url = "http://localhost:<fport>/<path/to/rom.gb>";
    const file = new File([await (await fetch(url, { cache: "reload" })).arrayBuffer()], url.split("/").pop());
    const dt = new DataTransfer(); dt.items.add(file);
    const input = document.getElementById("rom"); input.files = dt.files;
    input.dispatchEvent(new Event("change", { bubbles: true })); }
  ```

  Every snippet here is wrapped in a block so it can run again in the same page.

  The same works for any other file input the bead touches (SNES firmware in Settings, a recorded
  run in Record): find its id with `read_page` or `find`, then set and dispatch as above.

- **A commercial game, or SNES coprocessor firmware** (`dsp1b.rom` and the like), is not in the
  repository. Ask the navigator for its path on this machine (question tool, free text), then
  serve its folder. Never download a ROM or firmware.

For a GBA ROM whose bead is not about the boot, set `window.__neserSkipGbaBiosIntro = true` before
loading to skip the BIOS intro. Players always get the intro (the flag exists for the integration
tests), so log that you skipped it and that the intro went unseen.

**Give the mouse back at once.** Loading a game, and clicking the canvas, asks for pointer lock on
`#screen`, which in the navigator's own Chrome can capture *their* mouse. Press Escape right after
every load and every canvas click, and confirm `document.pointerLockElement === null`. Only a bead
about the Zapper, Super Scope or SNES mouse keeps the lock, briefly, and releases it before you move
on. The first click straight after a load can be swallowed by the lock request: if a click did
nothing, press Escape, confirm the lock is released, and click again.

**The rest of the navigator's browser.** Mute the game (`#mute`) right after the first load, so it
does not play through their speakers, and unmute only for a sound check you hand them. Go
fullscreen (the button, Ctrl+F) only in a window that is yours: it takes over the whole window. A
look that exports something (a recording, a save) downloads into their Downloads folder; note the
exact path each download produced (Chrome names a clash `name (1).ext`, so the name the app
suggested may be a file of theirs) and delete only those paths when the look is over.

To send game input, focus the canvas with `document.getElementById("screen").focus()` and press
keys through the Chrome integration; the bindings for each console are in the app's own *Keys and
controls* panel (`H`), which is the source to read, not this file.

**Keys the Chrome integration cannot press.** Its key action sends F5 to the browser, which reloads
the page ("Executed F5 (reload page)"), and a `keydown` dispatched from script does not reach the
app's handler. So **every F-key binding is a navigator check**: F4 (next filter), F5 (debugger),
F6 and F7 (save and load state), F8 (next palette or colours), F10 and F11 (step over and into).
Hand them over with the other human checks, and treat any key the browser binds itself the same way
if it misbehaves. You still reach every action, by its button:

| Key | Action | Click instead |
|---|---|---|
| F4 | next filter | `#filter-toggle` |
| F5 | debugger | the bug button `#debugger-open` (route below) |
| F6, F7 | save, load state | `#save-state`, `#load-state` |
| F8 | palette, colours | `#palette-cycle` or `#cgb-color-toggle`, whichever the running game shows |
| F10, F11 | step over, into | `#dbg-step-over`, `#dbg-step-into` in the open debugger |

**The bug-button route to the debugger.** Open Settings (`#settings-open`), choose the
**Developer** tab (`#settings-tab-btn-developer`), switch on **Show debugger button**
(`#settings-debugger-button`), and close Settings. The bug button `#debugger-open` then shows in the
top bar while a game with a debugger runs, and clicking it opens and closes the panel
(`aria-pressed` says which). The switch is kept in the origin's storage, so set it again after
every clear of the private origin. Play together locks both the switch and the button, so for a
netplay look set it before the session starts.

## Read what the emulator is doing

The page reports its own state; poll it with the JavaScript tool instead of guessing from timing:

```js
{ const $ = (id) => document.getElementById(id);
  ({ state: $("emulation-controls").dataset.emulationState,          // idle | running | paused
     game: $("game-name").textContent, system: $("game-system").textContent,
     status: $("status").textContent,
     error: $("game-error").hidden ? null : $("game-error-text").textContent,
     pointerLocked: document.pointerLockElement !== null }) }
```

Test ROMs print their verdict on screen after a few seconds (blargg's "Passed", a failing test's
number, an acid test's face). Wait with `await new Promise(r => setTimeout(r, 3000))`, screenshot,
and screenshot again a few seconds later; the result has settled when two screenshots agree. The
canvas is WebGL without a preserved drawing buffer, so reading it from script
(`toDataURL`, `getImageData`) returns a blank frame: always look through screenshots. The
**screenshot** is the evidence, as verify-bead says.

**A regression sweep for core beads.** When a bead changes a core, also run the bead's ROM's
siblings in the same suite folder (for instance the rest of
`roms/nes/automated_tests/blargg_ppu_tests_2005.09.15b`, or the other acceptance ROMs in
`roms/gb/automated_tests/mts-20240926-1737-443f6e1`) and screenshot each result. For a sibling that
fails, find out whether it failed before: `git worktree add --detach <scratchpad>/parent <bead's
commit>^`, then a headless capture there (below) of the ROM by its path in the psylocke tree, so
the parent needs no submodules. It builds in its own target directory, a cold release build of
several minutes: accept that cost rather than sharing psylocke's, whose binary a desktop hand-off
may be running. `git worktree remove` it afterwards. Failing now and passing at the parent is a regression this bead caused; failing at both
is a follow-up.

## The desktop

- **Headless capture is yours.** From the verification tree:

  ```bash
  cargo run --release --bin neser -- --headless --frames <N> --output <scratchpad>/<bead>-<rom>.png <rom>
  ```

  `--capture-every K` writes a series in one run; the README's *Headless frame capture* has the
  rest. Open the PNG (the Read tool shows images) and name it in the log: it is the app's own
  output, so it is evidence. To compare against a golden image or a reference emulator, use the
  tooling the bead names (`scripts/diff_screenshots.py`, `scripts/reference_capture/`), never a
  method of your own. To show a capture beside the web screen, serve its folder and open it in a tab.
- **The window is the navigator's.** A desktop window, its overlays, debugger windows, the TUI,
  gamepads and `neser.conf` handling cannot be seen through Chrome. If this session has a
  computer-use tool, use it read-only on the NESER window. Otherwise prepare the run and hand it
  over (below): launch the declared desktop command from the verification tree with the ROM, add
  `--config <scratchpad>/neser.conf` holding only the keys the bead needs so the navigator's own
  config stays untouched, and leave it in the state to judge. Stop the process after they answer.

## The look, for NESER

On top of verify-bead's *Look*, check what the acceptance touches:

- **The mockup.** An agreed bead names its drawing under `docs/ui/`. Serve that folder, open the
  mockup in a second tab of your window, and screenshot both side by side.
- **Every console the change reaches.** A platform, control-bar or save-state change looks on each
  console it affects (NES, GB, CGB, GBA, SNES, N64), with one small test ROM each.
- **Lifecycle.** Where the bead touches running a game: pause and resume, reset, eject and load
  another, save and load state, then reload the page and confirm what should persist came back.
- **Desktop and phone.** Layout, dialogs and touch controls get a desktop-width look and a phone
  look (about 390×844), sized by device emulation or in your own window, never the navigator's.
  The Chrome integration offers no device emulation, and `resize_window` on your own window may not
  reach the tab you measure, so never trust a size you did not measure: after resizing, read
  `({ w: innerWidth, h: innerHeight })` in the tab. If it is not near 390 wide, open a fresh tab in
  your resized window and measure again (one pass got a 500 px tab this way when the first stayed
  wide). If no tab measures at phone width, judge nothing about the phone layout from a wider one:
  record the width you got, make the phone look a navigator check (a real phone, or Chrome's
  device toolbar at 390×844), and list it under gaps until they answer.
- **Light and dark.** Where colour or contrast changed, say which theme you saw; the other is a
  human check if you cannot reach it.
- **The console.** After the journey, read console messages filtered by a pattern (`error|warn|panic`).
  A new error, a Rust panic, or a failed request during the journey is a finding.

## Human checks: hand the navigator the running game

These go to the navigator, prepared so their part takes a minute:

- **Sound**: music, effects and their timing; that the audio is clean, not crackling or out of
  step. You can show that the game runs at speed (`#fps-counter` in the top bar); only they can
  hear it.
- **Feel**: input latency, a real gamepad, touch controls on a real phone, whether an animation or
  layout feels right, whether wording reads well.
- **Key bindings**: F5 and the other F-keys (above), each pressed on the game you left running,
  with what it should do.
- **Phone width**, when no tab of yours measured at it (above).
- **The desktop window**, when no computer-use tool exists.
- **Play together** across two machines; two tabs of your own window are yours to try first.
- **Anything you could not reach.**

Once per batch, after your own checks: leave the game **in the exact state** to judge, in a tab or
window you name, unmuted only where sound is judged. Ask in one call of the question tool, one
question per check (at most four per call), each giving the URL or window, what is on screen now,
what to judge in player terms quoting the acceptance or `## Outcome`, and a few steps to try.
Options: **Good**, **Concern** (works, worth a follow-up), **Fail** (does not meet what was agreed).
Copy each answer into the bead's log verbatim,
attributed to the navigator. An unanswered check is a gap, not a pass.

## Explore near the change

After the agreed criteria, spend **about 10–15 minutes per batch** as a curious player near what
changed: the same feature on the other consoles, another ROM of the same mapper or suite, a game
with an odd header or size, doing things in the wrong order or twice (save before the game runs,
eject mid-recording, reset while paused), keyboard-only, phone width on the neighbouring screens,
and rapid input while a dialog or toast is open.

Log each finding with steps, what appeared and a screenshot, then sort it: a **regression this
batch caused** (worked at the parent commit, and the bead's diff explains it) counts against that
bead and names the criterion it breaks; **everything else** (an older defect, a rough edge, an idea)
is a proposed follow-up and never fails the bead. When unsure, say so and recommend the follow-up.
A core defect you suspect is a hardware question: name the specification page the follow-up should
be checked against, without researching it here.

## Present the results

Each bead's report, written onto the bead before asking, follows verify-bead's *Recommend* with:
`Verification report at <full sha>`, the title and batch, the private origin used, each ROM
loaded with its SHA-256 and that it matches the tree's file, the evidence log
one entry per criterion (human checks marked as the navigator's answers), **Exploration** with each
finding's sorting, the **gaps**, the **recommendation** (Passed, Passed with a follow-up, or
Failed, build or plan) with the facts it turns on, and the **proposed follow-ups** (title, outcome
for the player or developer, one acceptance line, at least one area label from CLAUDE.md, and why it
is not a defect in this bead; a shipped defect as a bug, anything else as a task, filed at P4 only
when approved).

In chat, give one line per bead with the recommendation, then the follow-ups, and ask for verdicts
and follow-ups in as few calls of four as fit. Record only what they answered.

## When the look is over

Clear the private origin's storage (the snippet above), close your tabs and any window you opened,
switch off device emulation, release the pointer, and stop every process you started (the web
server, the file servers, a desktop run), and only those. Delete the files the look downloaded,
and scratch configs and captures that are not named in a report.
