# nr-gghl.2: Web GBA players record and replay runs

## A GBA run stored 17.7 MB per checkpoint, and nothing before review measured it

**What happened.** I built GBA recording on the web by reusing the NES path unchanged: one checkpoint every 300 frames, holding `save_state_bytes()`. Every test passed. The cold review measured the file. A 650-frame run with 3 checkpoints was 53,325,205 bytes, which comes to about 210 MB a minute, all built in wasm memory, so saving a recording of a few minutes would likely run out of memory. The navigator chose to deflate the checkpoint states (`pack_state`/`unpack_state`, `miniz_oxide`). The same run was then 883 KB (#3418; rebuilt in #3457).

**Why.** A GBA save state is JSON, with EWRAM, VRAM and the framebuffer as number arrays, so it is about 1.5 MB. The run file then stores those bytes again as a JSON number array. An NES state is small enough that nobody had noticed the doubling. My plan reused a system-neutral format without asking what one checkpoint costs on the new system.

**Cost.** A second build round and a navigator question after review. Two follow-up beads were filed: nr-qyim (the desktop reads packed states) and nr-thfz.

**Prevent by.** `produce-bead`, *The plan*, *Validation*: when a bead carries an existing per-frame or per-checkpoint format to a new system, the plan names one measured unit size (one checkpoint, one frame) for that system, and a test pins a bound on it. This bead's version is `a_gba_run_keeps_its_checkpoint_states_small` in `src/frontends/web/web_console.rs`.

**Seen before.** Not in `docs/retrospectives/`. nr-zdy.4 hit a different cost of GB state size (a wasm stack overflow when parsing).

## I implemented a review finding that was false

**What happened.** The first review said that restoring a GBA checkpoint overrides the player's Colors choice, and I added a line to re-apply it. The follow-up review showed that `GbaSaveState::load_state` already keeps the choice (nr-zdy.3, pinned by `test_load_state_keeps_current_color_correction_choice`). The line was a no-op with a false comment, so I removed it.

**Why.** I treated the finding as fact. I did not write a failing test or read the restore path first. My reason for skipping the test, that it was hard to drive in the browser, also hid the fact that the defect did not exist.

**Cost.** One commit, one review question, and a corrected plan amendment.

**Prevent by.** `produce-bead`, *The review loop*: a finding that claims a defect is answered with a failing test, or, where no test can be written, a reading of the code path cited in the reply, before it is fixed. "Every finding gets a change or a posted reply" should say that the reply can be "not reproduced".

**Seen before.** Not in `docs/retrospectives/`.

## Two sibling beads agreed different words for the same moments, and the second came back to UX

**What happened.** PR #3418 (the first build, written down above) was sent back from shipping as conflicting, because nr-r1ki had moved web autorun into `WebConsole`. Before it could be rebuilt, the rebase showed a second clash. nr-516e.2 (the Game Boy) had shipped its own agreed tips and refusal sentence, and they contradicted this bead's ("…so it can’t be replayed on…" against "…It can’t play on…", and different console lists in the greyed tip). The bead went back to UX, the navigator re-agreed one shared set of words, and the UX filing then failed once at push. The rebuild on main (#3457) kept only what the GBA still needed: the page routing, GBA detection in `autorun_file.ts`, and the packed checkpoints, now inside `WebConsole`.

**Why.** Each sibling's acceptance was agreed separately, but both quote strings that are shared on screen (the greyed tip and the other-console refusal). Nothing checked one sibling's agreed strings against another's still-open acceptance.

**Cost.** Two extra round trips through UX, one full rebuild and gate (about 30 minutes on a loaded machine), and a third review. Most of #3418's Rust was discarded.

**Prevent by.** `agree-experience`: when a bead's agreed words include a string another open bead also quotes (search `bd list --json` acceptances for the sentence), agree both together or note the shared string on both beads. The code side of this (an in-flight refactoring) is already in nr-516e.2's retrospective.

**Seen before.** nr-516e.2 §2 (the same conflict, from the Game Boy's side); nr-zdy.2 §1.
