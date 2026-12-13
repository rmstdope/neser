# nr-99pa.18: the N64 core's small per-access costs

- **PR:** #3765

## Wrapping RDRAM in a type silently cost the RDP its inlining

**What happened.** The first version of `Rdram` passed every test, hash and lockstep run, but the
RDP's share of 64Beats in Chrome rose from 20% to 24%. `/usr/bin/sample` on a native run of each
build showed `write_pixel` and `read_pixel` as functions of their own, inlined into `draw_rect` on
main.
**Why.** Each aligned access did more checks than the slice index it replaced, which made the two
helpers too big to inline.
**Cost.** About an hour: a second change, and two more benchmark rounds.
**Prevent by.** When a change puts an accessor under the RDP's pixel loop, compare the sampled
function list of the two builds, not only the benchmark's totals.
**Seen before.** Not found.

## The bead asked for two costs that were already gone or were never paid

**What happened.** "Count computed lazily" was already built (nr-k6k0, nr-99pa.10.6), and RDRAM is
read 0.018 to 0.054 times per CPU instruction, so host-order storage could not gain what section
4.12 estimated.
**Why.** The section was written before the data cache and the lazy Count existed.
**Cost.** A question to the navigator and a wide change with little to show.
**Prevent by.** Section 4 of `docs/n64/performance-architecture.md`: before a bead is filed from an
estimate there, count how often the path runs today.
**Seen before.** Not found.

## A busy machine made the branch look slower in one scene

**What happened.** Seven alternating runs at load 4 to 12 gave Mario in Chrome 75% to 89% against
main's 84% to 87%, and the reviewer asked about a regression. Six runs each started below load 5
gave 85% against 86% to 89%.
**Why.** Load from other sessions.
**Cost.** A further round of half an hour.
**Prevent by.** Have the comparison script wait for a 1-minute load below 5 before each run, from
the start.
**Seen before.** nr-99pa retrospectives on benchmark percentages following the load average.

## Green locally, red in CI: main had gained a new reader of RDRAM

**What happened.** #3764 (nr-ojhi) merged a function that reads RDRAM as a byte slice while this
pull request waited. Git saw no conflict, the gate had passed on the branch, and CI, which builds
the merge with main, failed 13 jobs on one compile error.
**Why.** A change that hides a field behind a type conflicts with every new user of the field, and
only a compiler sees it.
**Cost.** One return from shipping and a second full gate.
**Prevent by.** `produce-bead`, *Shipping*: before handing over a change to a public type, fetch and
rebase onto the default branch when it has moved, and compile.
**Seen before.** Not found.
