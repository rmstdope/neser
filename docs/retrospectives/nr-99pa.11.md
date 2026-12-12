# nr-99pa.11 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-12
- **PR:** #3756

## A random characterisation test passed while two of three breakages went through it

**What happened.** `rdp::pinned_tests` draws thousands of random primitives and pins the memory
they leave. It passed the refactored pipeline at once. Mutating the plan's choice of texel samples,
two of the first three breakages still passed it. Biasing every combiner selector towards texels
then made one of them harder to catch, not easier.

**Why.** A random Set Combine Mode word rarely reads a texel through exactly one selector, and
with more texel selectors it does so even less often; many random tile formats read as zero and
many random blender settings throw the combiner's colour away.

**Cost.** About 40 minutes: four rounds of re-pinning from the old sources, each a rebuild.

**Prevent by.** When pinning random input to guard a change to decoding, mutate each decoded choice
once and watch the test go red before trusting it, and generate some inputs that isolate one field
(here `single_reader`) rather than only weighting the random ones.

**Seen before:** nr-99pa.6 and nr-21wx also proved a test's power by mutation.

## The benchmark gives no native time for the RDP

**What happened.** The acceptance asked for the RDP's time natively and in the browser.
`n64_bench` reports the browser's shares only.

**Why.** The shares come from Chrome's profiler; the native half is timed as a whole.

**Cost.** About 30 minutes: a temporary probe that timed the command processing and hashed memory,
built once on each side and then removed.

**Prevent by.** A bead whose acceptance names one block's native time needs either that probe or a
native share in `src/n64/bench/report.rs`; the latter changes what the report prints, so it is the
navigator's to decide. Hashing RDRAM per console second in both scenes was worth having as well:
it is a cheap bit-for-bit check on real game content for any exact change to the RDP or RSP.

**Seen before:** nr-99pa.10.5 (the report cannot show a part's own effect).

## A flaky browser test sent a change that does not touch the web back from shipping

**What happened.** `ship` returned PR #3756: web-integration (5/8) was red after a re-run. The one
failure was the recent-games test that loads a SNES game over tellinglys, although the change is in
the N64 RDP only. The same test had failed a first attempt on main and on four other branches.

**Why.** Not established beyond load: a SNES load can take more than the 15 s the specs allow on a
busy machine. With 8 workers locally it failed 15 of 48 times on main's build and 4 of 48 on the
branch's; idle, both builds emulate at 9 ms a frame and pass in about 3.5 s.

**Cost.** About an hour and a half: one return from shipping, then finding out it was not the change.

**Prevent by.** Fixing the test, filed as nr-rcmo. Passing on a retry hid it until it failed twice.

**Seen before:** nr-39ib (another test of the same spec file) and nr-157p (a SNES spec failing on CI).
