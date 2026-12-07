# nr-qwhh.29

## The "blocker" at the Game Setup list was an unread instruction

**What happened.** The bead was split off because headless runs reached the Game Setup list and no
further. The screen says "Hold START to finish"; the runs only tapped buttons. No emulator change
was needed.

**Why.** `n64_run` screenshots only the end of a run and replays from boot, so each guess cost
minutes and the screen's small footer was easy to overlook.

**Cost.** A bead split and a parked pull request in nr-qwhh.24.

**Prevent by.** `n64_run --every N` (added here). To walk unknown menus, a throwaway binary that
keeps one `N64` running and reads "run N BUTTONS" lines from stdin was far quicker than replays.

**Seen before.** `docs/retrospectives/nr-qwhh.24.md`, first section.
