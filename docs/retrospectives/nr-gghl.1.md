# nr-gghl.1 — retrospective

## The full gate could not be run to green on the fleet machine

**What happened.** `./scripts/gate-full.sh` passed every Rust leg and then stopped at `scripts/chromedriver_match.py`: Chrome was 158.0.8127.37, and the cached ChromeDriver versions were 152 to 156. The gate's message says to put a ChromeDriver 158 first on `PATH`. My attempt to download one from Chrome for Testing into the session scratchpad was refused by the session's permission classifier. So no producer session on this machine can clear the `wasm-pack test` leg itself. The navigator chose to open the PR and let CI's `wasm-pack test` stand in for the local one.

**Why.** Chrome auto-updates on the fleet machine, and nothing provisions a matching ChromeDriver. Since nr-09s the gate detects the mismatch clearly, but the fix it prints is a download a sandboxed session may not make.

**Cost.** About 20 minutes: running the remaining legs by hand, plus a question to the navigator.

**Prevent by.** Provision ChromeDriver from the machine side, not the session's: a `prewarm` or setup step in `.cerebro/project.conf` that installs the driver matching the installed Chrome (for example `npx @puppeteer/browsers install chromedriver@<chrome version>`), run by the fleet view outside any session. Or add a `produce-bead` *Building* rule for what a producer does when one gate leg is blocked by the environment rather than the diff.

**Seen before.** nr-09s, nr-1i3, nr-273, nr-630 and nr-6e9: the same mismatch. This is the first time the workaround itself was unavailable.

## A web netplay test is flaky under load

**What happened.** `pnpm test` failed 2 tests in `web/src/netplay/session_sending.test.ts`, a file this diff doesn't touch. Run alone three times, it failed once. The machine's load average was 40 to 150 at the time. Filed as nr-qymp.

**Why.** Not established. A timing assumption in the test's fake `PeerLink` is likely.

**Cost.** About 5 minutes, and one more leg left to CI.

**Prevent by.** nr-qymp: the file passes 20 consecutive runs under load.

**Seen before.** nr-ayk5.4 fixed message ordering in the same file's fake; this failure (`expect(starts).toEqual([])` at line 307) is a different assertion.
