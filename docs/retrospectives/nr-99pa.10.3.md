# nr-99pa.10.3 — the N64 CPU's cache line costs (PR #3752)

## What happened: real costs broke four things that leaned on one cycle an instruction

With line fills costing cycles, tests outside the cache work failed: nemu64-test's cart-writing
group (the second of two cartridge writes got through, because the PI's 9-cycle busy time had
covered a 1-cycle gap), its `RSP Timing: Clock CPU vs RDP` (an MFC0 of Count three instructions
before a line end), the CP1ADD golden (captured on the other interlace field), and every unit test
that counted cycles of code run from a cold cache.

**Why:** they measured time between two points that used to be a fixed number of instructions.
**Cost:** most of the bead; tracing fills and clock reads with temporary `eprintln`s.
**Prevent by:** the parts still to come (nr-99pa.10.4, .10.5) running `cargo test --lib n64` right
after their first cost goes in, and budgeting for this in their plans.
**Seen before:** nr-99pa.10.2's part also moved tests that depend on time.

## What happened: the boot steps the CPU without ticking the bus

`Bus::elapse` records cycles that the following `SystemBus::tick` is expected to hold. The boot's
decompressor (`boot.rs`) steps the CPU and never ticks, so the first real tick underflowed. It
showed only in debug builds; the release benchmark run before the fix wrapped silently.

**Why:** "every `cpu.step` is followed by a `tick`" was assumed, not checked.
**Cost:** one full-gate run and one more benchmark run.
**Prevent by:** grepping `cpu.step(` when a change adds state shared between the CPU and the bus.
**Seen before:** nothing found.

## What happened: a benchmark script edited with `sed` ran the runs it meant to delete

A copy of the before-and-after script was cut down to one run with `sed '/^a\|^b/d'`. BSD sed has
no `\|`, so all the runs stayed, the worktree was left detached with `report.rs` edited, and the
push failed.

**Why:** GNU regex syntax on macOS.
**Cost:** a few minutes; the script was stopped by its pid.
**Prevent by:** writing a second short script instead of editing the first.
**Seen before:** nothing found.
