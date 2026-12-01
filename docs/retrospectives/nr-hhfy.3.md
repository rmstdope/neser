# nr-hhfy.3 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-01
- **PR:** #3519

## The SNES debugger panel opened but had no size, so Playwright saw it as hidden

**What happened.** With the panel wired for SNES games in `app.ts`, every new Playwright test failed on `toBeVisible()` for `#gdbg-continue`, although the panel's markup was there and it carried no `hidden` class. Walking up the computed styles showed `#debugger-panel` with an inline `style="display: none"`. `updateEmulatorKindUI` (`web/src/app.ts`) sets that for every console not on a hard-coded NES/Game Boy/GBA list.
**Why.** Established: a second, per-console switch for the dock, outside the debugger code and separate from the `hidden` class that every debugger function toggles.
**Cost.** About 20 minutes and four throwaway probe specs.
**Prevent by.** A console that gets a debugger panel in the browser also changes `updateEmulatorKindUI`. It now shows the dock for every console with a game, so this one is gone. A line under the `web/src/debugger/` row of `architecture.md` would name any such gate if another comes back.
**Seen before.** none found.

## Playwright served a stale `dist/`, so the new panel was not there

**What happened.** The first run of the new spec failed the same way, against the main checkout's build. `playwright.config.ts`'s web server serves whatever `dist/` holds and never builds it. A prepared worktree's `dist/` predates the branch's web changes until `pnpm run build` runs.
**Why.** Established: the web server command only checks that `dist/` exists.
**Cost.** One wasted Playwright run (about 2 minutes).
**Prevent by.** Run `pnpm run build` before `smoke-port -- pnpm exec playwright test` whenever `web/` changed. A note in `produce-bead`'s *Building* (or the project's README test section) beside the `smoke-port` line would carry it.
**Seen before.** nr-39ib (a stale `dist/` served for a different reason).
