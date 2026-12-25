# nr-obnm

## Frame times in the Chrome extension's tab were three to four times too high

**What happened.** Super Mario 64 measured 50-65 ms a frame and 16-20 fps in a tab driven through
the Claude in Chrome extension, also with the load average down to 5. The same build in a
Playwright-launched Chrome, headless and visible, ran at 14-17 ms a frame and 60 fps.

**Why.** Not established. `document.visibilityState` read `visible`; the guess is that macOS runs
a window nobody is looking at at lower priority.

**Cost.** About five minutes, and a first reading that looked like a regression.

**Prevent by.** *Judge speed from a browser you launched* in
`.claude/skills/verify-neser/SKILL.md`, added with this bead.

**Seen before.** Not in this directory.

## The content-exclusion guard refused commands in the worktree

**What happened.** A command copying and removing `dist/` was refused as "cannot evaluate": a
broken symlink at `web/roms/manual_tests`. The planned before/after comparison was dropped; the
bead's own figures stand as "before".

**Why.** `web/roms/manual_tests` is a tracked link to `roms/nes/manual_tests`, where git tracks no
file, so it is broken in every fresh checkout.

**Cost.** The "before" measurement.

**Prevent by.** Remove or repair the tracked link `web/roms/manual_tests`.

**Seen before.** Not in this directory.

## A commit went through with a failing test

**What happened.** `pnpm test | grep ... && git commit` committed and pushed although a test
failed: the pipe's exit status is `grep`'s.

**Why.** No `set -o pipefail`.

**Cost.** One extra commit.

**Prevent by.** A line in `produce-bead` *Building*: never chain a commit on a piped check.

**Seen before.** Not in this directory.
