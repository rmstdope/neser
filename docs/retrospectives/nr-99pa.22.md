# nr-99pa.22 — retrospective

- **Implementer:** Wolverine
- **Date:** 2026-12-22
- **PR:** #3768

## `n64_lockstep --against` reported a difference for a change that is exact

**What happened.** `--record` on main's build and `--against` on this one differed on nemu64-test
(from step 233,000,000) and on Mario, castle grounds (from 401,000,000). The change only alters when
the timed devices are advanced.
**Why.** A save state holds `SystemBus::owed` and `due` and the devices' own counters, and
`machine_hash` hashes them, so two builds that advance the devices at different cycles hash
differently while behaving the same. With the devices advanced before each hash (a temporary patch
on both builds) every checkpoint of every run matched.
**Cost.** Two extra builds and a second full lockstep run, about 15 minutes.
**Prevent by.** Having `encoded` in `src/n64/lockstep/mod.rs` bring the timed devices up to date
before it serialises, so `--record`/`--against` compares what the console holds.
**Seen before.** none found.

## A stepped-against-batched test passed without ever running its loop

**What happened.** A test meant to read RSP and RDP registers in a loop stored its results through
`$zero` (`sw v0, 0x2000(zero)`), a KUSEG address with no TLB entry. The first store faulted, both
machines ran off into the same exception path, and `runs_as_stepped` found them equal. It was green
before and after the change; the review found it.
**Why.** `runs_as_stepped` compares two machines and says nothing about what either did.
**Cost.** One review finding and a follow-up commit.
**Prevent by.** In a `runs_as_stepped` test, also asserting that the program reached what the test
is about (a stored value, the pc still in the loop), as this test now does.
**Seen before.** none found.
