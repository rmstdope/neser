# nr-99pa.20: the N64 skips texture and colour work for hidden pixels

- **PR:** #3770

## The prepared worktree had neither submodule files nor its install step

**What happened.** At the start, `.cerebro/cerebro` and `snes_test_roms` held only their `.git`
files, so the state-file script did not exist and git listed both as modified.
`vendor/slang-shaders` was not initialised, and there was no `node_modules` and no `.venv`: the full
gate stopped at once with `no .venv/bin/python`. Running the commands of `install_shell` by hand
fixed all of it.
**Why.** Not established. `install_shell` declares every missing step, so the preparation appears to
have stopped before or during it, and the session was started anyway.
**Cost.** A few minutes, and one gate run that failed at once.
**Prevent by.** `scripts/prepare-worktree` (or the launcher) refusing to start a session in a tree
whose install did not finish.
**Seen before.** The missing `.venv` alone: nr-273, nr-630, nr-6e9 and others, from before
`install_shell` built it.
