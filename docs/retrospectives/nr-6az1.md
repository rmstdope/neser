# nr-6az1 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-27
- **PR:** #3801

## The Last game Start button is still unclickable on CI after nr-30ru's taller window

**What happened.** CI run 52043597622, `web-integration (1/8)`, failed two `app-shell` tests on
both tries: "Given an ejected game, when a file that fails to load is picked…" and "Given an
ejected game, when a game's firmware dialog is cancelled…". Both time out clicking `#start`,
with `<header class="app-topbar …">` intercepting pointer events. Both already call
`showLastGameWithoutScrolling`. They passed 15 of 15 locally, and neither runs the code the bead
changed.

**Why.** A captured mouse: a game that did not start kept the pointer lock it had asked for,
and CI's Chromium grants it late enough to hit some runs only. Found and fixed by nr-80h1
(#3802) while this pull request was open; `docs/retrospectives/nr-80h1.md` has the account.

**Cost.** One red CI run and a second one.

**Prevent by.** Done in nr-80h1. Nothing further from this bead.

**Seen before.** nr-30ru (the same button, covered by its own card).

## A claimed bead was left without a builder

**What happened.** A session on this bead stopped during the gate, after rebasing and before
pushing. The next `Cyclops` session was started with a `produce-bead` prompt and no bead, although
`nr-6az1` was still `in_progress` and assigned to `Cyclops`.

**Why.** Not established.

**Cost.** The navigator had to name the bead by hand; the pull request sat unpushed meanwhile.

**Prevent by.** A check in `.cerebro/cerebro/scripts/launch`: a producer that already holds an
`in_progress` bead is started on it, with that bead's skill.

## The content-exclusion guard refused a command it could not parse

**What happened.** The Axis guard's `PreToolUse` hook refused one compound `git` command twice:
"Cannot resolve shell token". The same steps ran as separate plain commands, comparing through
files instead of process substitution, once the navigator allowed it.

**Why.** Not established; the `<( … )` process substitution is the suspect.

**Cost.** Two refused calls and a question to the navigator.

**Prevent by.** In a session under this guard, compare through files in the scratchpad rather
than with `<( … )`, and run `git` steps as separate calls.
