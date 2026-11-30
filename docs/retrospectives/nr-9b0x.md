# nr-9b0x — the test PPU has no CHR memory to write to

**What happened:** The first PPU-level reproduction test wrote a sprite tile through `$2006`/`$2007` at `$0010` on `Ppu::new_for_testing`. The writes went nowhere. With no cartridge, `PpuMemory::read_chr` returns 0 and CHR writes are dropped, so the tile stayed blank. The setup assert ("line 183 draws sprite 0") failed, not the bug assert.

**Why:** `Ppu::new_for_testing` attaches no cartridge. CHR lives in the mapper, so a test PPU has neither CHR ROM nor CHR RAM. Writing CHR through `$2007` looks right and fails silently.

**Cost:** One wasted test build (about 3 minutes) and a misleading red.

**Prevent by:** A PPU test that needs pattern data attaches a cartridge holding it: `ppu.set_cartridge(Rc::new(RefCell::new(Cartridge::from_parts(prg, chr, layout))))`, with the tile already in `chr`, as `run_rendering_pause_over_line_185` in `src/nes/ppu/ppu.rs` does. Also assert the setup (the sprite draws before the event under test) before asserting the bug.

**Seen before:** No.
