# Requirements

Agreed with the navigator 2026-11-29. Each requirement keeps its ID for ever;
a dropped one is struck, never renumbered.

## NES (NES)

NES-1  A player can run NES and Famicom games, and the well-known CPU, PPU and APU test ROMs
       under roms/nes behave as on the console.
       Proven by: src/nes/integration_tests (cpu_tests.rs, ppu_tests.rs, apu_audio_tests.rs, apu_visual_tests.rs)
NES-2  Every supported mapper, in each of its submappers, behaves as nesdev.org specifies,
       checked by a verification ROM written from the specification alone.
       Proven by: src/nes/integration_tests/mapper_tests.rs
NES-3  A player can play with a standard controller, a SNES controller through an adapter, a SNES
       mouse, or Famicom controllers, and each button reaches the game.
       Proven by: src/nes/integration_tests/input_tests.rs, src/nes/integration_tests/miscellaneous_tests.rs (allpads)
NES-4  A game plays the same way every time from the same input, so recordings replay exactly.
       Proven by: src/nes/integration_tests/determinism_tests.rs

## Game Boy and Game Boy Color (GMB)

GMB-1  A player can run Game Boy and Game Boy Color games, and the blargg, mooneye, SameSuite,
       acid and mealybug test ROMs behave as on the console.
       Proven by: src/gb/integration_tests
GMB-2  A player can choose whether an original Game Boy game runs on Game Boy or Game Boy Color
       hardware.
       Proven by: web/integration/specs/gb-hardware-choice.integration.spec.ts
GMB-3  A player can pick the original Game Boy's shade palette or a Game Boy Color tint (F8 on the
       desktop, the palette button in the browser).
       Proven by: web/integration/specs/palette-button.integration.spec.ts
GMB-4  A player can switch Game Boy Color colour correction on or off.
       Proven by: web/integration/specs/cgb-color-correction.integration.spec.ts

## Game Boy Advance (GBA)

GBA-1  A player can run Game Boy Advance games, and the mGBA test suite and the other GBA test ROMs
       behave as on the console.
       Proven by: src/gba/integration_tests/gba_suite_tests.rs
GBA-2  A game starts through the console's intro with NESER's built-in BIOS; no BIOS file is needed.
       Proven by: nothing yet
GBA-3  A player can pick one of the Game Boy Advance's five looks (colour filters).
       Proven by: web/integration/specs/gba-filter.integration.spec.ts

## Super Nintendo (SFC)

SFC-1  A player can run Super Nintendo games, NTSC and PAL, and the 65816, SPC700, PPU, DMA and
       HDMA test ROMs behave as on the console.
       Proven by: src/snes/integration_tests
SFC-2  Games with an SA-1, Super FX, Cx4, S-DD1, OBC1 or DSP chip run.
       Proven by: src/snes/integration_tests (sa1_*, peterlemon_gsu_tests.rs, cx4_tests.rs, sdd1_tests.rs, obc1_tests.rs, dsp_tests.rs)
SFC-3  A DSP-chip game asks the player for the chip's genuine firmware: once in the browser, or from
       ~/.neser/firmware on the desktop, and says so if it is missing or wrong.
       Proven by: web/integration/specs/settings-panel.integration.spec.ts, web/integration/specs/app-shell.integration.spec.ts (browser only)
SFC-4  A player can play with a standard controller, the SNES mouse, a multitap or the Super Scope.
       Proven by: src/snes/integration_tests (input_standard_controller_tests.rs, input_mouse_tests.rs, input_multitap_tests.rs, input_super_scope_tests.rs)

## Desktop app (DSK)

DSK-1  Started with no ROM, the desktop app opens the ROM browser; started with a path, it loads
       that ROM.
       Proven by: nothing yet
DSK-2  A player can pause, reset, go fullscreen, change volume, cycle the shader preset, save and
       load state, and cycle the palette from the keyboard (Space, Ctrl+R, Ctrl+F, F2/F3, F4,
       F6/F7, F8).
       Proven by: nothing yet
DSK-3  A player can play with the keyboard or a gamepad, B on the left key and A on the right, and
       rebind keys.
       Proven by: nothing yet
DSK-4  Settings come from the built-in defaults, ~/.neser/neser.conf, ./neser.conf, --config and
       the command line, each overriding the one before.
       Proven by: nothing yet

## Browser app (WEB)

WEB-1  A player opens the page, picks a .nes, .gb/.gbc, .gba or .sfc/.smc file from their own disk,
       and it runs; Pause, Reset, Stop and Eject act on it.
       Proven by: web/integration/specs/emulation-lifecycle.integration.spec.ts, web/integration/specs/control-bar.integration.spec.ts
WEB-2  The library keeps the games played, with a picture, across reloads, and a click plays one
       again.
       Proven by: web/integration/specs/recent-games.integration.spec.ts
WEB-3  A player can change settings and see the keys and controls for the running console in panels
       that open centred.
       Proven by: web/integration/specs/settings-panel.integration.spec.ts, web/integration/specs/dialog-centring.integration.spec.ts
WEB-4  On a phone the picture fills the screen with a touch controller under it, and a sheet holds
       the actions, pausing the game while open.
       Proven by: web/integration/specs/phone-layout.integration.spec.ts

## Save states (SAV)

SAV-1  In the browser a player can save a NES, Game Boy or SNES game's state and load it later, even
       after a reload, with a preview of the saved moment; on a GBA game Save and Load say why they
       are not there yet.
       Proven by: web/integration/specs/save-state-flows.integration.spec.ts, web/integration/specs/save-preview.integration.spec.ts, web/integration/specs/save-state-snes.integration.spec.ts
SAV-2  On the desktop a player can save and load state (F6/F7) for every console, and a loaded state
       carries on exactly where the save was taken.
       Proven by: src/gba/integration_tests/save_state_tests.rs (GBA only)
SAV-3  A game's battery save (cartridge RAM) is kept between sessions.
       Proven by: nothing yet

## Play together (NET)

NET-1  Two players in two browsers connect by the host's room code; the host presses Start game and
       both play the host's NES or SNES game as players 1 and 2 after a 3-2-1 count, without the
       joiner needing a copy.
       Proven by: web/integration/specs/play-together.integration.spec.ts
NET-2  While playing together, Pause, Reset, Settings and Keys and controls act on both games and
       each player is told who did it; Save, Load, Eject and Library are greyed with their reason.
       Proven by: web/integration/specs/play-together.integration.spec.ts
NET-3  If the two games drift apart, both stop, resync to the host's moment and play on; if that
       takes over 15 seconds, playing together ends.
       Proven by: web/integration/specs/play-together.integration.spec.ts, src/nes/integration_tests/netplay_tests.rs, src/snes/integration_tests/netplay_tests.rs
NET-4  Players who cannot connect directly are relayed and told so; when one leaves or ends it, the
       other is told.
       Proven by: web/integration/specs/play-together.integration.spec.ts

## Recording and replay (REC)

REC-1  On the desktop a player can record a NES, Game Boy, Game Boy Color or GBA run with
       checkpoints and replay it headless, every checkpoint's picture verified.
       Proven by: src/nes/integration_tests/autorun_tests.rs, src/frontends/native/event_loop.rs (gb_autorun, gba_autorun)
REC-2  A replay can start from one of its checkpoints, and a recording whose checkpoint pictures
       have gone stale can have them recalculated.
       Proven by: src/frontends/native/event_loop.rs (gb_autorun)

## Headless capture (HDL)

HDL-1  A developer can run any console's ROM with --headless and get the frame N picture as a PNG,
       plus every K-th frame with --capture-every; the exit code says whether it worked.
       Proven by: src/platform/headless_capture.rs
HDL-2  The same ROM and frame count give byte-identical PNGs across runs and builds, in the same
       palette the window uses.
       Proven by: src/platform/headless_capture.rs
HDL-3  A developer can write NES and SNES timing traces and compare them line by line with
       Mesen2's, which names the first divergence.
       Proven by: scripts/test_diff_timing_traces.py

## Releases and hosting (REL)

REL-1  A player can download a release archive for their desktop, or install the crate, and it runs
       with the shaders and files it needs.
       Proven by: scripts/test_verify_release_package.py, scripts/test_package_release.py
REL-2  The hosted browser app at neser.rmstdope.eu serves the build that passed CI, and its
       production container answers and plays as a local build does.
       Proven by: deploy/smoke.mjs (CI web-container job)
