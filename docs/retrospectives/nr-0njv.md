# nr-0njv — retrospective

- **Implementer:** Gambit
- **Date:** 2026-12-02
- **PR:** #3558

## The NMI-clock log showed a two-frame drift that compare_mesen2 under the Mesen2 rule did not have

**What happened.** The bead is measured with `compare_mesen2 --neser-arg=--nes-debug-nmi-rule=mesen2`, but `timing_trace` has no such switch and always runs NESER's default NESdev rule. To trace under Mesen2's rule I changed the default in `Cpu::new` (`branch_nmi_rule: BranchNmiRule::Mesen2`). That had no effect, because `Nes` overwrites it from `config.nes.branch_nmi_rule` (`src/nes/console/nes.rs`, `cpu.set_branch_nmi_rule`). The NMI log then showed NESER entering NMI 601 two frames before Mesen2. I traced that for a while (a `BIT $2002` vblank race in a 17-frame NMI-off gap) before noticing the trace was running the kept nr-046 rule. Patching the config default in `src/nes/console/config/mod.rs` gave logs that agreed up to NMI 1564, which is the real divergence.
**Why.** `timing_trace` reads no configuration and takes no NMI-rule argument, while the README's tracing recipe says to rule out the NMI difference first with a flag that only `neser` accepts.
**Cost.** About half an hour of tracing a divergence that does not exist under the rule the bead is measured with, plus one more `timing_trace` rebuild.
**Prevent by.** A `--nes-debug-nmi-rule` argument on `timing_trace` (`src/platform/timing_trace.rs`, `parse_args` and `load_for_trace`), named in the "Tracing against Mesen2" section of `scripts/reference_capture/README.md` beside the `compare_mesen2` rerun, so the NMI log and the screenshots are taken under the same rule.
**Seen before.** nr-nb0 (the same rule rediscovered by tracing, before the `neser` flag existed).

## A first fix that passed every unit test failed a blargg ROM only in the full gate

**What happened.** The first fix stopped SEI, and a PLP that sets I, from carrying the old I flag into the next instruction. The CPU unit tests and Rampage's 13 checkpoints all passed. The full gate then failed `cpu_interrupts_v2/1-cli_latency` #5 ("CLI SEI should allow only one IRQ just after SEI"). CLI's own carried I had been making SEI's poll see I set, and SEI's carried I happened to cancel that out at the end of SEI. The fix that holds removes the delayed-I state altogether.
**Why.** Two compensating errors in `delayed_i_flag`: each was wrong alone, and together they passed the blargg ROM.
**Cost.** One full-gate run (about 15 minutes) and a second commit.
**Prevent by.** For a change to CPU interrupt polling, run `cargo test --lib cpu_interrupts` (the five `cpu_interrupts_v2` ROMs, about 3 s) together with the unit tests, before the gate. `./scripts/test-dir.sh src/nes/cpu` does not include them.
**Seen before.** none found
