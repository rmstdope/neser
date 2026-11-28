# nr-5qo5 — Record and replay runs from the top bar

## The review packet was too large to paste into the reviewer's prompt

**What happened.** `scripts/review-packet` printed 174 KB for PR #3404. `produce-bead` says to paste the packet into the sub-agent's prompt whole, but copying 174 KB through the producer's own output risked transcription errors and doubled the cost. I gave the reviewer the packet file, unedited, as its whole input, and said so on the PR.

**Why.** Renaming `web/src/rom/autorun_context.ts` to `autorun_file.ts` while cutting most of it showed in the packet's diff as a whole delete plus a whole add. `architecture.md`'s long table rows also repeat whole on a one-word change.

**Cost.** About ten minutes deciding how to hand it over, and a deviation from the skill's wording.

**Prevent by.** `produce-bead`, *The review loop*: say what to do when the packet is larger than a prompt can carry, for example hand over the saved packet file unedited. Alternatively, have `review-packet` use `git diff -M` so a rename appears as one.

**Seen before.** Not in `docs/retrospectives/`.

## Netplay timing tests in `pnpm test` fail when the machine is loaded

**What happened.** With a load average of about 136, a full `pnpm test` failed 4 to 5 tests in `web/src/netplay/play.test.ts` and `session_sending.test.ts`, either on 5 s timeouts or with "expected 6 to be less than 5". This happened once while my Playwright run was going and again after it had finished. `pnpm exec vitest run web/src/netplay` alone passed 214/214, and this PR does not touch netplay.

**Why.** Not established. The tests appear to measure real time.

**Cost.** Two extra full runs and a narrower run to show the failures were not mine.

**Prevent by.** A Testing bead for `web/src/netplay/play.test.ts` and `session_sending.test.ts` to use fake timers, or to state their real-time budget. Until then, the gate's `pnpm test` step can fail on a busy machine for reasons that have nothing to do with the diff.

**Seen before.** Load-sensitive Rust captures appear in `nr-9pn` and `nr-mxn`; vitest is not mentioned there. The related Playwright trap (an `aria-disabled` button is treated as disabled, so `click()` waits for ever) is in `nr-ayk5.5`, and I hit it again here.
