# nr-bnnx — retrospective

## The acceptance named a limit the bead's own scope could not meet

**What happened.** The acceptance said "no single NES test takes over 20 s in CI's nextest log",
but the description named only the allpads one-hot test. The CI run the bead cites
(46215098158) also shows 11 holymapperel mapper tests at about 23.5 s each. Fixing only the
allpads test would have left the acceptance false on merge. The navigator widened the bead to
include them.

**Why.** The sweep that filed the bead looked at the slowest NES test, not at every NES test
over the limit it then wrote into the acceptance.

**Cost.** One question to the navigator, a plan amendment, and a 335 s probe run of all 40
holymapperel ROMs to find when each one draws its result.

**Prevent by.** Before writing a CI time limit into an acceptance, the filer lists every test in
that run over the limit (`gh run view <id> --log`, strip the colour codes, sort the `PASS [ Ns]`
lines) and either covers them or narrows the limit to the tests the bead names.

**Seen before.** nr-b5h: an acceptance put a wall-clock target on a cost whose breakdown had not
been measured.

## The local full gate went red on netplay wall-clock tests under fleet load

**What happened.** `./scripts/gate-full.sh` passed every leg through `pnpm run typecheck`, then
`pnpm test` failed 3 tests in `web/src/netplay/play.test.ts`. Two hit 5 s timeouts and one
failed with "expected 6 to be less than 5". Run alone three times, the file failed 2 to 3 tests
each time. The load average was about 116. This diff touches nothing under `web/`, and main's CI
is green on the same code.

**Why.** nr-7i5o (open): `run()` steps the fake clock 1 ms per awaited turn, so the long tests
time out when the machine is loaded.

**Cost.** One extra investigation, and a local gate that cannot be reported fully green.

**Prevent by.** nr-7i5o.

**Seen before.** nr-5qo5, nr-gghl.1 (filed as nr-qymp, since closed).
