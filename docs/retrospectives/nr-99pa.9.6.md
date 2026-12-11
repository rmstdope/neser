# nr-99pa.9.6 — retrospective

- **Implementer:** Storm
- **Date:** 2026-12-11
- **PR:** #3737

## Moving the core into a worker turned eleven browser tests red without changing anything players see

**What happened.** The plan expected the browser suites to pass unchanged once the game host ran in a
Web Worker. The first full run (`smoke-port -- pnpm exec playwright test web/integration/specs
--workers=3 --retries=0`) had 9 failures, and the debugger specs had 4 more. Some were page code that
had counted on the core answering inside the key or click event:
- Continue showed "Pause" one turn late.
- F5 pressed twice raced its own panel opening.
- Text typed into a breakpoint box was cleared by the add that finished meanwhile.
- The frame loop's next `requestAnimationFrame` was asked for one task later.

The rest were specs that act and then measure at once. `boundingBox()`, `.all()` and `textContent()`
never wait, so they measured a panel before its redraw arrived.

**Why.** The in-page host answered every request in a microtask, so "act, then read" always saw the
new state. A worker's answer is a message, so it arrives after the event, at the earliest one task
later.

**Cost.** About three hours, and five full browser runs of 6–7 minutes, to find the failures one
spec at a time with retries off.

**Prevent by.** In `docs/` or the web testing notes, a spec rule: after any action, wait with a
web-first assertion (`toHaveAttribute("aria-selected"/"aria-pressed")`, `toHaveText`, or detachment
of the replaced element) before measuring with `boundingBox()`, `.all()` or `textContent()`. The
in-page host was hiding every place that rule was broken. Also, a plan that moves work off the main
thread should budget for one full browser run with `--retries=0` before it estimates the work.

**Seen before.** none found.

## A page's init script never reaches the worker, so the panic test stopped panicking

**What happened.** `game-error-reset` wrapped `WebAssembly.instantiate` through `page.addInitScript`
to make the core trap on demand. Once the core ran in the worker, that wrap no longer applied, and
the "Emulation error" overlay never appeared.

**Why.** Playwright runs `addInitScript` in pages and frames, not in dedicated workers. The fix serves
the worker's script through `page.route` with the wrap prepended, and sets the flag with
`page.workers()[0].evaluate`.

**Cost.** About half an hour.

**Prevent by.** In the web integration helpers: anything that patches the core goes through the worker
script's route, not `addInitScript`.

**Seen before.** nr-0s6r (`addInitScript` running before the document existed: a different cause in
the same tool).

## A frame posted from the worker would have taken the core's whole memory with it

**What happened.** The SNES and N64 frames the core returns are `Uint8Array` views into wasm linear
memory. Posting them as they are would copy the whole of the memory (structured clone). Transferring
their buffer would detach the core's memory.

**Why.** The bindings use `js_sys::Uint8Array::view`, so no copy is made.

**Cost.** Small: it was caught while designing `transferable`, and a unit test pins it.

**Prevent by.** `web/src/host/worker_protocol.ts` `transferable` copies any view that does not own its
whole buffer. Any new reply that carries bytes goes through it.

**Seen before.** none found.

## A whole-suite run failed once on a dropped socket, and passed with one worker

**What happened.** The `cgb-color-correction` GBA test failed 1 time in 6 with three workers: after
Reset, the page sat idle. The trace showed `assets/chunk-*.js` failing with
`net::ERR_SOCKET_NOT_CONNECTED`. With `--workers=1` it passed 18 of 18.

**Why.** It is the local static server under parallel load, as in nr-93jv, not the change.

**Cost.** About twenty minutes, most of it before reading the trace's network log.

**Prevent by.** When a browser failure is not reproducible, read `0-trace.network` in the kept
`trace.zip` for a `_failureText` before reading any code.

**Seen before.** nr-93jv.
