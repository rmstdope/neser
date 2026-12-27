# nr-30ru — retrospective

- **Implementer:** Wolverine
- **Date:** 2026-12-26
- **PR:** #3796

## A spec red on `main` sent the pull request back from shipping

**What happened.** Pull request #3796 was refused after a re-run: `app-shell` "Given an ejected
game, when a file that fails to load is picked, then Last game still names the game that loaded"
and `leave-recording` "Given a replay, when another game is chosen…". Neither path is changed by the
bead, and both had gone red on `main` the same day (runs 51980265458 and 51979407241).

**Why.** Read from the run's Playwright traces:

- The first clicks Start below the 720 px fold. Playwright's click point matched the scroll
  position of each attempt, but the page hit-tested the event against another one, for 45 s, and
  reported the button covered by its own card or by the recent row. Why Chromium on the runner
  holds the old scroll position is not established.
- The second gave the GB game 5 s to open. The runner took about 8 s; the other waits in that file
  already allow 30 s (nr-kj0x).

**Cost.** One return from shipping and a second build pass.

**Prevent by.** In `web/integration/specs/`, a spec that is not about scrolling sets a window in
which its target needs none, and a wait for a game to open passes an explicit long timeout.

**Seen before.** nr-kj0x (the same file's 5 s waits on a loaded machine).

## Local browser runs say nothing under a very high load

**What happened.** With a load average of 127, four specs failed here with `main`'s sources as
well as the branch's.

**Why.** Other sessions were building on the machine.

**Cost.** Two full local runs that decided nothing.

**Prevent by.** Run `uptime` before reading a local browser red as a fault; compare with CI's
traces (`gh run download <run> -n web-integration-test-results-<shard>`).

**Seen before.** Nothing found.

**Later (nr-80h1):** the stale scroll position was not the cause. A captured mouse was: see
`docs/retrospectives/nr-80h1.md` before acting on the advice above.
