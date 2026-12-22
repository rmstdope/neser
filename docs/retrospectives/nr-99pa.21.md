# nr-99pa.21: the RDP's smaller costs

- **PR:** #3771

## Timings on a machine shared with the fleet were useless until divided by the rest of the run

**What happened.** Five increments, each worth a few percent of the RDP, were timed one against the
next while other sessions compiled and benchmarked. The 1-minute load ran from 4 to 77, and the
same scene's RDP time natively on Mario ran from 14 to 48 s. RDP time divided by the rest of the
same run stayed within about 2% between most rounds, and within 1% in runs made below load 7.
**Why.** Load slows the whole run alike, so the ratio cancels most of it.
**Cost.** About four hours of waiting for rounds, and one round thrown away.
**Prevent by.** `docs/n64/performance-architecture.md` 2.4: compare two builds by one block's
samples over all the others, from alternating runs, rather than by seconds. The browser runner
(`scripts/n64_bench_browser.mjs run`) prints the samples, so a prebuilt `target/n64-bench/pkg` per
build can be swapped in without rebuilding.
**Seen before.** nr-99pa.18 (a busy machine made the branch look slower in one scene).

## Gains in the browser were not the native ones

**What happened.** Inlining the texel fetch gave 3% natively and 8% in Chrome. Borrowing the hidden
bits once per primitive, which the bead named as a cost, gained nothing measurable in either.
**Why.** Not established.
**Cost.** A second measurement of every increment, in the browser.
**Prevent by.** Measure an N64 speed change in the browser first: it is what `n64_bench`'s shares
and the epic are about.
**Seen before.** nr-99pa.18.
