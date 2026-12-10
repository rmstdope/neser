# nr-psvn

## The prepared worktree arrived with every submodule empty, cerebro's included

**What happened.** The tree from `scripts/prepare-worktree` showed `m .cerebro/cerebro` and `m roms/snes/automated_tests/snes_test_roms`, and `vendor/slang-shaders` was not initialised. Both registered submodule directories were empty. So `.cerebro/cerebro/scripts/agent-state` did not exist in the tree, and the first state write failed. The first fast gate went red on 6 Rust tests (5 SNES ROM tests and `gb_lcd_preset_colour_palette_texture_is_replaced`) with `NotFound`. `git submodule update --init --force --recursive` fixed it, and the rerun was green.

**Why.** Not established. The prepare step's `install` is said to run `git submodule update --init --recursive`. Here it either did not run or left the working directories unpopulated.

**Cost.** One wasted fast-gate run, about 10 minutes, and running the fleet scripts from the root checkout by absolute path.

**Prevent by.** `scripts/prepare-worktree` checking that every submodule in `git submodule status` is populated, with no `-` prefix and a non-empty directory, before it hands the tree over. Failing that, `scripts/producer-brief` listing an empty submodule as a trap in the brief.

**Seen before.** nr-kds (334 SNES tests failed until submodules were checked out) and nr-i5pl (the shader submodule was at the wrong commit). This is the third time.

## Green at the fast gate, red in CI: a Playwright spec still asserted the old empty line

**What happened.** The first PR (#3711) changed the library's empty line when a console filter matches nothing. The Vitest cases and the fast gate were green, and the cold review found nothing. CI's `web-integration (1/8)` then failed twice: `app-shell.integration.spec.ts` › "searches the bundled list and filters it by system" presses GB, searches "zzz", and expected "No test ROMs match “zzz”.". The page, correctly, now said "No GB test ROMs match “zzz”.". `ship` sent the bead back after a re-run.

**Why.** `./scripts/gate-full.sh --fast` runs no Playwright specs, and the plan's test plan named only Vitest. Neither the producer nor the reviewer searched `web/integration/` for the string being changed.

**Cost.** One shipping round trip: about 9 minutes of CI twice, a re-run, and a fresh producer pass with a local `pnpm run build` and Playwright run.

**Prevent by.** A user-visible string change searches the whole tree for the old wording, `web/integration/specs/` included (`grep -rn "<old text>" web/`), and lists every hit in the plan's *The test plan*. The fix here also extends that spec to press All and expect today's line, so the system test pins both states.

**Seen before.** nr-n8gn (three specs still asserted the old default keys) and nr-yjxh.3 (a spec pinned the panel's chips). This is the third time. Both proposed the same grep, or putting `test:integration:web` into `gate-full.sh` when `web/` changes, and neither has landed.
