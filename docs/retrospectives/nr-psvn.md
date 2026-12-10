# nr-psvn

## The prepared worktree arrived with every submodule empty, cerebro's included

**What happened.** The tree from `scripts/prepare-worktree` showed `m .cerebro/cerebro` and `m roms/snes/automated_tests/snes_test_roms`, and `vendor/slang-shaders` was not initialised. Both registered submodule directories were empty. So `.cerebro/cerebro/scripts/agent-state` did not exist in the tree, and the first state write failed. The first fast gate went red on 6 Rust tests (5 SNES ROM tests and `gb_lcd_preset_colour_palette_texture_is_replaced`) with `NotFound`. `git submodule update --init --force --recursive` fixed it, and the rerun was green.

**Why.** Not established. The prepare step's `install` is said to run `git submodule update --init --recursive`. Here it either did not run or left the working directories unpopulated.

**Cost.** One wasted fast-gate run, about 10 minutes, and running the fleet scripts from the root checkout by absolute path.

**Prevent by.** `scripts/prepare-worktree` checking that every submodule in `git submodule status` is populated, with no `-` prefix and a non-empty directory, before it hands the tree over. Failing that, `scripts/producer-brief` listing an empty submodule as a trap in the brief.

**Seen before.** nr-kds (334 SNES tests failed until submodules were checked out) and nr-i5pl (the shader submodule was at the wrong commit). This is the third time.
