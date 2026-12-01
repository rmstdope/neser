# nr-hhfy.5 — retrospective

- **Implementer:** Storm
- **Date:** 2026-12-01
- **PR:** #3525

## Stopping a second processor at its own instruction boundaries took three review rounds

**What happened.** The SPC700 runs one bus cycle per tick inside the 65816's steps. Its debugger holds it at an instruction boundary and "settles" it (finishes the instruction in flight ahead of the clock) at every other pause. The three paths that move the SPC700 forward each judged a different set of stops:
- the tick loop judged every stop;
- the settle judged none, then only PC and Write;
- the release decided what to skip.

The paths disagreed, and the reviews found three gaps one at a time:
- Round 1: a 65816 step never stopped at an SPC700 PC breakpoint, because the settle crossed that boundary unjudged and the release then skipped it.
- Round 2: my first fix (skip only a held breakpoint) swallowed the first SPC700 step from a settled breakpoint.
- Round 3: Cycle breakpoints crossed during a settle were lost.

The unit tests stepped the SPC700 with the APU alone, so none of them combined a settle with a release.

**Why.** Each path that advances the SPC700 judged a different set of stops, and no test exercised them together. Every case was easy to see once a test drove a 65816 step with an SPC700 breakpoint armed.

**Cost.** Two extra review rounds and three fix commits, roughly an hour and a half.

**Prevent by.** For any debugger that stops a processor stepped inside another's step (the SA-1, the GSU and the DSP coprocessors are next), the plan's *Test plan* should list one controller test per stop kind (PC, Write, Cycle, Frame) for each path that advances it:
- the host's step;
- its own step;
- Continue;
- the pause.

It should also route all of them through one boundary judgement. `produce-bead` *The plan* could ask for this matrix when a bead adds stops to a second processor.

**Seen before.** None found.

## A resizable egui window grew by its frame margins every frame

**What happened.** The SPC700 window reuses the CPU window's two-column layout, which sizes each column from `ui.available_width()` and wraps it in `Frame::group`. In the fixed-size CPU window the overflow (about 36 points) was clipped and nobody noticed. In a resizable window egui grew the window to fit, every frame. A test clicking `Step over` missed, because the window crept up and left between frames.

**Why.** `Frame::group` draws its margins outside the size it is given, and `horizontal_top` adds item spacing between the columns. The layout never subtracted either.

**Cost.** About twenty minutes, found by a probe printing the window's rect over six frames.

**Prevent by.** `src/snes/debugging/panels.rs` now subtracts `Frame::group(..).total_margin()` and the row's item spacing. `spc_ui::tests::the_window_opens_on_screen_and_stays_put` asserts the rect is unchanged between frames. A new resizable debugger window should get the same settle test.

**Seen before.** None found.

## A fix on main met the branch as one textual conflict, but also needed new behaviour

**What happened.** `ship` sent PR #3525 back for conflicts. The last of them was with nr-famo, which added `SnesDebuggerController::game_reset`. Resolving the text and the changed signature was not enough: a console reset left the APU's debugger stops armed, so an SPC700 held at a breakpoint stayed held in the restarted game, and the pause after the reset reported the old breakpoint again. Resolved by Cyclops, who added a test for it.

**Why.** nr-famo was written without the SPC700 debugger, and this branch without a reset path in the debugger. Neither side's tests combined the two.

**Cost.** One more return from shipping and a rerun of the full gate.

**Prevent by.** `SnesApu::reset` now disarms the debugger's stops, and `controller::tests::game_reset_releases_a_held_spc700_and_drops_its_breakpoint_hit` pins it. When a merge brings in a new way for the machine to change under a stop (reset, state load), a branch that holds state for a stopped processor should add a test of the two together.

**Seen before.** None found.
