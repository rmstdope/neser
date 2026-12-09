# nr-yjxh.3 — retrospective

## The integration spec pinned the panel's chips, and only CI runs it

**What happened.** The PR added "N64" as the last chip of the Keys and controls panel, as agreed,
and updated the Vitest unit tests for it. The fast gate, `pnpm test` and the review were green.
CI's `web-integration (3/8)` was red twice in a row: two tests in
`web/integration/specs/extended-ux.integration.spec.ts` assert the exact chip list
(`["NES · Player 1", "Player 2", "GB", "GBA", "SNES"]` and the GBA one), which a new console
changes. `ship` sent the bead back for it.

**Why.** The Playwright suite (`pnpm run test:integration:web`) is not in `scripts/gate-full.sh`,
and the plan's test plan named only the unit suites, so nobody grepped the integration specs for
the strings the change moves.

**Cost.** Two CI cycles (one bare re-run by `ship`), a send-back and a third producer session.

**Prevent by.** In a web bead that changes a visible list or word, grep
`web/integration/specs/` for the old literal (here `"SNES"]`) while writing the plan, and name
the matching spec under *The test plan*; then run that spec locally before the PR,
`.cerebro/cerebro/scripts/smoke-port -- pnpm exec playwright test <spec> --workers=1`. Run with
`--workers=1` on a loaded machine: with default workers seven unrelated tests in the same spec
timed out at game start-up here.

**Seen before.** `nr-ybmc` (the same spec timing out under parallel workers); no earlier entry for
a pinned list missed before CI.
