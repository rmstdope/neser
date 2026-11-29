# nr-n8gn — retrospective

- **Implementer:** Rogue
- **Date:** 2026-11-29
- **PR:** #3413

## Green in the fast gate, Vitest and review; red in CI on the browser specs

**What happened.** PR #3413 swapped the default B/A keys and passed `./scripts/gate-full.sh --fast`,
`pnpm test` and a cold review. CI's `web-integration (1/2)` then failed three Playwright specs in
`web/integration/specs/extended-ux.integration.spec.ts` that still asserted the old keys: the NES pad's
A on `R` and player 2's A on `O`, web GBA's L on `V`, and the narrow key list in A-then-B order. `ship`
re-ran the job, it failed again and the bead came back. A fourth failure in the same job, the DSP-1
firmware toast in `app-shell.integration.spec.ts`, passed locally once main was merged in, both in
the two-spec run and alone with `--workers=1`. It does not depend on keys.

**Why.** The plan's test plan and the review packet named every Rust and Vitest place that holds
key letters, but not `web/integration/specs/`. The suite that reads them, `pnpm run
test:integration:web`, is in neither `gate-full.sh --fast` nor `gate-full.sh`, so no local gate
reached them. Why the DSP test failed in CI was not established.

**Cost.** One CI cycle and a re-run, a send-back from `ship`, and a second producer pass that
rebuilt the web app and ran the specs locally (about 15 minutes).

**Prevent by.** In `produce-bead`, *Building*: when the diff changes a string a person reads
on the web, run `grep -rn` for the old string over `web/integration/specs/` and run the specs it
finds with `pnpm exec playwright test <spec>` before opening the PR. Alternatively, have `gate-full.sh` run
`test:integration:web` when `web/` changes.

**Seen before.** None found.
