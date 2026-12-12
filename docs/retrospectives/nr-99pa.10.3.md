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

## What happened: green before hand-over, red in CI on the game jam's reboot test

`ship` returned the pull request: `n64-lockstep` failed in "The game jam's cargo tests", a step
main had gained (nr-7o1m, #3751) after this branch's base. The release-only EEPROM reboot test
compares two title screens outside a box around the title's random character; this branch's timing
drew a character whose outstretched arm and feet reach 4 pixels past it. The box is now the whole
band under the title's words.

**Why:** neither `gate_fast` nor `gate_full` runs the release-only tests (a debug build ignores
them), the branch was not caught up with main before hand-over, and the box was fitted to the
characters seen so far.
**Cost:** one return from shipping and a second builder's pass.
**Prevent by:** for a change to N64 timing, running CI's command in the plan's *Validation*, after
merging main: `CI=1 cargo test --release --no-default-features --lib -- n64::integration_tests::homebrew`.
**Seen before:** nr-99pa.10.2 moved a second random element into the same comparison, and nr-dcce
(#3750) added the first box.
