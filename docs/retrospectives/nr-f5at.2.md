# nr-f5at.2 — the GBA PPU Viewer on the desktop

## A headless egui test cannot see a tooltip after a click

**What happened:** the window test for a greyed layer button clicks the button (nothing should
happen), then checks that hovering it shows "Mode 1 has no BG3". The tooltip never appeared.
Setting `tooltip_delay = 0` and `show_tooltips_only_when_still = false` did not help.

**Why:** egui 0.34's `Tooltip::should_show_tooltip` hides tooltips while
`time_since_last_click < time_since_last_pointer_movement + 0.1`. A headless `RawInput` without
`time` never moves the clock forward, so after any click in the same `egui::Context` that
condition stays true for good.

**Cost:** three test runs and a read of egui's tooltip source, about ten minutes.

**Prevent by:** in a headless egui test, check hover text in a fresh `egui::Context` with no click
in its history, or set `RawInput::time` so it moves forward between frames. The GBA viewer's
`a_layer_the_mode_lacks_is_greyed_and_cannot_be_pressed` (`src/gba/debugging/ppu_viewer_ui.rs`)
does the first.

**Seen before:** no.
