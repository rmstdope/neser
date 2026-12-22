# nr-99pa.19 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-22
- **PR:** #3769

## The benchmark could not see the change while other producers were working

**What happened.** Three other producers were building and testing (load average 6 to 60). Over
6 full and 16 native-only `n64_bench` runs, one build's slowest second ranged from 28% to 100% of
real time, and the bead's target could not be judged. On the same machine at load 2 to 6, 8 runs
agreed to within 2 points and showed a 3 to 12% gain with no overlap.
**Why.** `n64_bench` times wall-clock seconds; the gain was far smaller than what the load moved.
**Cost.** About 4 hours of benchmark runs and a question to the navigator, left unanswered
overnight.
**Prevent by.** A step in `.claude/skills/produce-bead/SKILL.md`, *Building*: before a
wall-clock comparison, read `uptime`; with a 1-minute load above about 6, do not start, and ask
the navigator for a quiet machine at once.
**Seen before.** nr-99pa.18, nr-99pa.21.
