# nr-r1ki — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-11-29
- **PR:** #3419

## A VS System run, recorded through the generic joypad getter, replayed with Start and Select swapped

**What happened.** Web autorun moved onto `Emulator::get_joypad_button_states` (record) and
`set_joypad_button_states` (replay), the pair the desktop already used. Every host test passed. The
cold review found the defect with a probe: on a VS System game, Start pressed was recorded as 4 (the
Select bit) and replayed as 8.

**Why.** On the NES the two calls were not inverses. `Bus::set_button` applies the VS remap
(Start↔Select on every VS game, and the d-pad/action port swap on a swapped cabinet), but
`Bus::get_joypad_button_states` read the physical controller. So a recorded mask went through the
remap a second time on replay. The desktop pairs the same calls, so its VS recordings carried the
same fault, and no test ever ran a recording on a VS config.

**Cost.** One review round and a fix commit in `src/nes/bus/bus.rs`, about 40 minutes.

**Prevent by.** For any core whose `set_button` remaps, a round-trip test that sets each button on
each port and reads it back through `get_joypad_button_states`. These now exist for the NES as
`nes::bus::bus::tests::*joypad_states_read_back_as_pressed`. A bead that gives autorun to a new
console (nr-516e.2, nr-gghl.2, nr-ughd.2) adds the same read-back test for that core in the same
pull request.

**Seen before.** none found

## The web's NES overscan was assumed to be 0; the default is 8 vertical lines

**What happened.** The plan said web NES checkpoints (crc32 of the cropped picture) equal
`screen_crc32` because the web runs at zero overscan. The pinning test failed:
`Config::default()` has `vertical_overscan: 8`. So web-recorded NES runs had never verified on the
desktop, which checks `screen_crc32` over the whole screen and exits 1 on a mismatch.

**Why.** The plan read the horizontal default (0) and assumed the vertical one was the same. Nothing
on the web reported a checkpoint result, so the mismatch had never surfaced.

**Cost.** About 15 minutes, and an amended plan. The test-first pin caught it before any code relied
on it.

**Prevent by.** State a compatibility claim in a plan as a test, and write that test before the
claim is relied on. This one is now `web_console::tests::an_nes_checkpoint_has_the_crc_the_desktop_verifies`.

**Seen before.** none found

## A unit test through the real Game Boy core ran for 17 minutes

**What happened.** The first autorun tests in `web_console.rs` recorded and replayed more than 300
frames, the checkpoint interval, through the real `GameBoy` core. `cargo test --lib web_console`
was still running after 17 minutes, at about one frame a second in a debug build.

**Why.** A real core in an unoptimised build is far too slow for a 300-frame interval.

**Cost.** About 25 minutes of waiting, then a rewrite of the tests onto a `FakeCore: Emulator`. With
it the 20 autorun tests run in 0.05 s.

**Prevent by.** Test frame-loop logic that needs more than a handful of frames against a fake
`Emulator` (the `FakeCore` in `web_console.rs`'s tests), and keep real cores for tests of a few
frames or for integration tests.

**Seen before.** none found
