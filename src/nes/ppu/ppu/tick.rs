use super::Ppu;
use crate::nes::cartridge::PpuBusAccess;
use crate::nes::ppu::color_effects::{apply_color_emphasis, apply_grayscale};
use crate::nes::ppu::timing::{
    BG_PREFETCH_END, BG_PREFETCH_SHIFT_START, BG_PREFETCH_START, DUMMY_NT_FETCH_1,
    DUMMY_NT_FETCH_2, FINE_Y_INCREMENT_PIXEL, FIRST_DOT, FIRST_VISIBLE_PIXEL,
    HORIZONTAL_BITS_COPY_PIXEL, LAST_DOT, LAST_VISIBLE_PIXEL, LAST_VISIBLE_SCANLINE_PLUS_ONE,
    SPRITE_TILE_LOAD_END, SPRITE_TILE_LOAD_START, VBLANK_NMI_LATCH_PIXEL, VERTICAL_BITS_COPY_END,
    VERTICAL_BITS_COPY_START,
};
use crate::platform::debugging::ppu_trace_level;

#[cfg(test)]
use crate::nes::ppu::timing::FIRST_VISIBLE_SCANLINE;
use crate::trace_ppu;

#[inline(always)]
fn is_rendering_pixel(pixel: u16) -> bool {
    (FIRST_VISIBLE_PIXEL..=LAST_VISIBLE_PIXEL).contains(&pixel)
}

#[inline(always)]
fn is_bg_fetch_pixel(pixel: u16) -> bool {
    (FIRST_VISIBLE_PIXEL..=LAST_VISIBLE_PIXEL).contains(&pixel)
        || (BG_PREFETCH_START..=BG_PREFETCH_END).contains(&pixel)
}

#[inline(always)]
fn should_trace_vblank_enter(
    scanline: u16,
    vblank_scanline: u16,
    pixel: u16,
    vblank_suppressed: bool,
) -> bool {
    scanline == vblank_scanline && pixel == FIRST_VISIBLE_PIXEL && !vblank_suppressed
}

#[inline(always)]
fn should_trace_vblank_exit(scanline: u16, prerender_scanline: u16, pixel: u16) -> bool {
    scanline == prerender_scanline && pixel == FIRST_VISIBLE_PIXEL
}

pub(super) fn tick(ppu: &mut Ppu) {
    // Trace PPU tick with scanline and pixel position
    trace_ppu!(5;
        "tick y={} x={} v={:04X} t={:04X} x={} w={} ctrl={:02X} mask={:02X} status={:02X} oam={:02X} rd={} bg={} sp={} frame={} cyc={}",
        ppu.timing.scanline(),
        ppu.timing.pixel(),
        ppu.registers.v(),
        ppu.registers.t(),
        ppu.registers.x(),
        ppu.registers.w(),
        ppu.registers.control(),
        ppu.registers.mask(),
        ppu.status.peek_status(),
        ppu.registers.oam_address,
        ppu.registers.is_rendering_enabled(),
        ppu.registers.is_background_enabled(),
        ppu.registers.is_sprite_enabled(),
        ppu.timing.frame_count(),
        ppu.timing.total_cycles(),
    );

    tick_timing(ppu);
    tick_vblank_and_nmi(ppu);
    // The bus goes out before the fetches read it, so a mapper that switches banks on what it
    // sees (mapper 165's MMC2-style latch) has done so by the read, as with `Memory::read_chr`
    // notifying first before nr-42pa.
    tick_bus(ppu);
    tick_background(ppu);
    tick_sprites(ppu);
    tick_pixel_output(ppu);
    tick_delayed_updates(ppu);
}

/// Phase 1: Advance timing, detect frame boundaries, and notify mappers.
fn tick_timing(ppu: &mut Ppu) {
    let is_rendering_enabled = ppu.registers.is_rendering_enabled();
    let prerender = ppu.timing.region().prerender_scanline;
    let scanline_before_tick = ppu.timing.scanline();
    let pixel_before_tick = ppu.timing.pixel();

    ppu.sprites.tick_oam_decay();

    // Advance timing
    let skipped = ppu.timing.tick(is_rendering_enabled);
    ppu.skipped_last_prerender_dot = skipped;

    // New frame begins when the pre-render scanline wraps back to scanline 0.
    // This also includes the NTSC odd-frame skip path.
    let frame_wrapped =
        skipped || (scanline_before_tick == prerender && pixel_before_tick == LAST_DOT);

    if frame_wrapped {
        trace_ppu!(1; "frame wrap y={} x={} frame={} cyc={}",
            scanline_before_tick,
            pixel_before_tick,
            ppu.timing.frame_count(),
            ppu.timing.total_cycles(),
        );
        if ppu_trace_level() >= 1 {
            trace_ppu!(1; "frame crc={:08X}", ppu.rendering.screen_buffer_crc32());
        }
        ppu.with_mapper_mut(|mapper| mapper.ppu_end_frame());
    }

    // Notify mapper at scanline boundaries (start of scanline: pixel == 0).
    // This is a PPU-driven hook for mappers with scanline counters (e.g., MMC5).
    if ppu.timing.pixel() == 0 {
        let scanline = ppu.timing.scanline();
        ppu.with_mapper_mut(|mapper| mapper.ppu_scanline(scanline, is_rendering_enabled));
    }

    // Tick the registers for decay timing
    ppu.registers.tick();
}

/// Phase 2: VBlank enter/exit and NMI generation.
fn tick_vblank_and_nmi(ppu: &mut Ppu) {
    let scanline = ppu.timing.scanline();
    let pixel = ppu.timing.pixel();
    let prerender = ppu.timing.region().prerender_scanline;
    let vblank_start = ppu.timing.region().vblank_start_scanline;

    // Enter VBlank at the VBlank start scanline, pixel 1.
    // Note: reading PPUSTATUS right at VBlank set time can suppress VBlank for the frame.
    if should_trace_vblank_enter(
        scanline,
        vblank_start,
        pixel,
        ppu.vblank_suppressed_for_frame,
    ) {
        trace_ppu!(1; "vblank enter y={} x={} status={:02X}",
            scanline,
            pixel,
            ppu.status.peek_status(),
        );
    }

    if scanline == vblank_start && pixel == FIRST_VISIBLE_PIXEL {
        // The frame is always complete at the VBlank start boundary, even when the CPU-visible
        // VBlank flag is suppressed. Without this, the emulator render loop would spin forever
        // when VBlank suppression is triggered (e.g., by reading $2002 at dot 241/0).
        ppu.status.set_frame_complete(true);

        if !ppu.vblank_suppressed_for_frame {
            // Hardware quirk/timing: VBlank flag is set at dot 1, but the NMI edge is observed
            // slightly later. We latch the NMI edge at dot 2 (see below).
            ppu.status.enter_vblank();
            ppu.set_vblank_for_nmi();
        }
    }

    // Latch the VBlank-start NMI edge one dot after the VBlank flag is set.
    if scanline == vblank_start
        && pixel == VBLANK_NMI_LATCH_PIXEL
        && !ppu.vblank_suppressed_for_frame
        && ppu.status.is_in_vblank()
        && ppu.registers.should_generate_nmi()
    {
        trace_ppu!(2; "vblank nmi edge y={} x={} status={:02X}",
            scanline,
            pixel,
            ppu.status.peek_status(),
        );
        ppu.status.trigger_nmi();
    }

    // Exit VBlank at the pre-render scanline, pixel 1.
    if should_trace_vblank_exit(scanline, prerender, pixel) {
        trace_ppu!(1; "vblank exit y={} x={} status={:02X}",
            scanline,
            pixel,
            ppu.status.peek_status(),
        );
    }

    if scanline == prerender && pixel == 1 {
        ppu.status.exit_vblank();
    }

    // Clear sprite 0 hit and sprite overflow at dot 0 of pre-render scanline
    // For sprite_hit timing test: clear_time = 6819 cycles after VBL = scanline 261, pixel 0
    if scanline == prerender && pixel == 0 {
        ppu.status.clear_sprite_flags();

        // For immediate-NMI enable behavior, treat VBlank as ending slightly earlier
        // than the readable $2002 flag clear timing.
        ppu.clear_vblank_for_nmi();

        // New frame is about to start; clear any VBlank suppression state.
        ppu.vblank_suppressed_for_frame = false;
    }
}

/// Phase 3: Background rendering pipeline (tile fetches, shift registers, scroll updates).
fn tick_background(ppu: &mut Ppu) {
    let scanline = ppu.timing.scanline();
    let pixel = ppu.timing.pixel();
    let prerender = ppu.timing.region().prerender_scanline;
    let is_rendering_enabled = ppu.registers.is_rendering_enabled();
    // The v-register scroll updates see a $2001 toggle only a few dots after the write
    // (nr-nwy): Micro Machines disables rendering at dot 327 and relies on the end-of-line
    // coarse X increment still running.
    let is_scroll_enabled = ppu.timing.delayed_rendering_enabled();
    let is_visible_scanline = scanline < LAST_VISIBLE_SCANLINE_PLUS_ONE;
    let is_prerender = scanline == prerender;
    let is_rendering_scanline = is_visible_scanline || is_prerender;
    let is_shift_reload_pixel = pixel % 8 == 1
        && pixel > FIRST_VISIBLE_PIXEL
        && (pixel <= HORIZONTAL_BITS_COPY_PIXEL || pixel >= BG_PREFETCH_SHIFT_START);

    // Background rendering pipeline during rendering cycles
    // Fetches happen during pixels 1-256 (visible) and 321-336 (pre-fetch for next scanline)
    // Also during pixels 337-340 (two single nametable byte fetches)
    if is_rendering_enabled && is_rendering_scanline {
        let cartridge = &ppu.cartridge;
        let should_fetch = is_bg_fetch_pixel(pixel);

        if should_fetch {
            // Perform background tile fetches based on cycle (every 8 pixels)
            // Each memory access takes 2 PPU cycles:
            //   Cycles 1-2 (pixels 1-2): Nametable byte
            //   Cycles 3-4 (pixels 3-4): Attribute byte
            //   Cycles 5-6 (pixels 5-6): Pattern table tile low
            //   Cycles 7-8 (pixels 7-8): Pattern table tile high
            //
            // The nametable and attribute bytes are read on the second dot of their
            // fetch, the pattern bytes on the first (below). tick_bus drives every
            // address on the second dot, where MMC3's A12 timing is measured.
            let cycle_in_tile = (pixel - 1) % 8;
            let fetch_step = cycle_in_tile / 2;

            let is_second_cycle_of_fetch = cycle_in_tile % 2 == 1;
            let bg_pattern_table = ppu.registers.bg_pattern_table_addr();

            // A pattern byte is read in the first dot of its fetch, so a CHR bank switch landing
            // after that dot leaves the tile in the old bank (nr-goip; Mesen2 NesPpu.cpp
            // LoadTileInfo reads at dots 8n+5 and 8n+7). The mapper still hears the address on
            // the second dot, where tick_bus drives it for MMC3's A12 timing (nr-42pa). A mapper
            // that defers a latch to the next address it hears must also take it from the next
            // nametable fetch, or the next tile's low plane is read before it (mapper 165).
            match cycle_in_tile {
                4 => ppu.background.fetch_pattern_lo(|addr| {
                    Ppu::notify_chr_fetch_kind(cartridge, false);
                    ppu.memory.read_chr(addr, cartridge)
                }),
                6 => ppu.background.fetch_pattern_hi(|addr| {
                    Ppu::notify_chr_fetch_kind(cartridge, false);
                    ppu.memory.read_chr(addr, cartridge)
                }),
                _ => {}
            }

            if is_second_cycle_of_fetch {
                // The address went out on the bus in the fetch's first dot (nr-3jh).
                let v = ppu.background.take_fetch_address(ppu.registers.v());
                match fetch_step {
                    0 => {
                        // Fetch nametable byte (cycle 2 of tile).
                        // The pattern-table base and fine-Y are latched here
                        // so that a mid-tile $2000 write does not affect this
                        // tile's pattern fetch (matching real HW / Mesen).
                        ppu.background.fetch_nametable(v, bg_pattern_table, |addr| {
                            ppu.memory.read_nametable_mapped(addr, cartridge)
                        });
                    }
                    1 => {
                        // Fetch attribute byte (cycle 4 of tile)
                        ppu.background.fetch_attribute(v, |addr| {
                            ppu.memory.read_nametable_mapped(addr, cartridge)
                        });
                    }
                    _ => {}
                }
            }
        }

        // Load shift registers every 8 pixels
        // Per NES Dev wiki: "The shifters are reloaded during ticks 9, 17, 25, ..., 257"
        // In our pixel numbering (pixel 1 = cycle 1), this is pixels 9, 17, 25, ..., 257
        // Also pre-fetch loads at pixels 329, 337 (cycles 329, 337)
        // Note: pixel 321 is % 8 == 1 but should NOT load (fetch not complete yet)
        if is_shift_reload_pixel {
            ppu.background.load_shift_registers();
        }
    }

    // Coarse X increments on the last dot of each fetch, the dot before the reload: 8, 16, ...,
    // 256, then 328 and 336 (NESDev PPU frame timing, "Inc. hori(v)"; Mesen2 NesPpu.cpp). A
    // delayed $2006 copy landing at the end of such a dot replaces the increment (nr-h7w3).
    // On the delayed rendering flag.
    let is_coarse_x_increment_pixel = pixel.is_multiple_of(8)
        && pixel > FIRST_DOT
        && (pixel <= FINE_Y_INCREMENT_PIXEL
            || (BG_PREFETCH_START..=BG_PREFETCH_END).contains(&pixel));
    if is_scroll_enabled && is_rendering_scanline && is_coarse_x_increment_pixel {
        ppu.registers.increment_coarse_x();
    }

    if is_rendering_enabled && is_rendering_scanline {
        // During pre-fetch, shift happens during cycles 329-336 (8 shifts total)
        // Pixels 321-328: fetch first tile (no shifts)
        // Pixel 329: load first tile, then shift (shift 1/8)
        // Pixels 330-336: continue shifting (shifts 2-8/8)
        // Pixel 337: load second tile
        // This applies to ALL rendering scanlines, not just pre-render!
        if (BG_PREFETCH_SHIFT_START..=BG_PREFETCH_END).contains(&pixel) {
            ppu.background.shift_registers();
        }

        if pixel == DUMMY_NT_FETCH_1 || pixel == DUMMY_NT_FETCH_2 {
            // Two dummy nametable fetches at pixels 337 and 339
            // (The NES PPU does these but they're not used). Driven here rather than in
            // `tick_bus`, from v after the prefetch's coarse X increments.
            let v = ppu.registers.v();
            ppu.drive_bus(0x2000 | (v & 0x0FFF), PpuBusAccess::NametableFetch);
            let cartridge = &ppu.cartridge;
            let bg_pt = ppu.registers.bg_pattern_table_addr();
            ppu.background.fetch_nametable(v, bg_pt, |addr| {
                ppu.memory.read_nametable_mapped(addr, cartridge)
            });
        }
    }

    // Fine Y increment and horizontal copy, on the delayed rendering flag.
    if is_scroll_enabled && is_rendering_scanline {
        // Handle scroll register updates during visible pixels
        if pixel == FINE_Y_INCREMENT_PIXEL {
            // Increment fine Y at end of visible scanline
            trace_ppu!(3; "fine_y inc y={} x={} t_before={:04X} v_before={:04X}",
                scanline,
                pixel,
                ppu.registers.t(),
                ppu.registers.v(),
            );
            ppu.registers.increment_fine_y();
            trace_ppu!(3; "fine_y inc y={} x={} t_after={:04X} v_after={:04X}",
                scanline,
                pixel,
                ppu.registers.t(),
                ppu.registers.v(),
            );
        } else if pixel == HORIZONTAL_BITS_COPY_PIXEL {
            // Copy horizontal bits from t to v
            trace_ppu!(3; "hcopy y={} x={} t={:04X} v_before={:04X}",
                scanline,
                pixel,
                ppu.registers.t(),
                ppu.registers.v(),
            );
            ppu.registers.copy_horizontal_bits();
            trace_ppu!(3; "hcopy y={} x={} t={:04X} v_after={:04X}",
                scanline,
                pixel,
                ppu.registers.t(),
                ppu.registers.v(),
            );
        }
    }

    // Copy vertical bits during the pre-render scanline. The horizontal copy at 257 is in the
    // delayed block above; the vertical copy stays on the live flag, as in Mesen2.
    if is_rendering_enabled
        && is_prerender
        && (VERTICAL_BITS_COPY_START..=VERTICAL_BITS_COPY_END).contains(&pixel)
    {
        // Copy vertical bits from t to v during pixels 280-304
        trace_ppu!(3; "vcopy y={} x={} t={:04X} v_before={:04X}",
            scanline,
            pixel,
            ppu.registers.t(),
            ppu.registers.v(),
        );
        ppu.registers.copy_vertical_bits();
        trace_ppu!(3; "vcopy y={} x={} t={:04X} v_after={:04X}",
            scanline,
            pixel,
            ppu.registers.t(),
            ppu.registers.v(),
        );
    }

    // A nametable or attribute fetch takes its address from v in its first dot, after this
    // dot's scroll updates and before a delayed $2006 update lands at the end of the dot
    // (nr-3jh; Mesen2 NesPpu.cpp LoadTileInfo reads at dots 8n+1 and 8n+3).
    let starts_address_fetch = is_rendering_enabled
        && is_rendering_scanline
        && is_bg_fetch_pixel(pixel)
        && matches!((pixel - 1) % 8, 0 | 2);
    ppu.background
        .latch_fetch_address(starts_address_fetch.then(|| ppu.registers.v()));
}

/// Phase 4: Sprite evaluation, OAM handling, and sprite pattern fetching.
fn tick_sprites(ppu: &mut Ppu) {
    let scanline = ppu.timing.scanline();
    let pixel = ppu.timing.pixel();
    let prerender = ppu.timing.region().prerender_scanline;
    let is_rendering_enabled = ppu.registers.is_rendering_enabled();
    let is_visible_scanline = scanline < LAST_VISIBLE_SCANLINE_PLUS_ONE;
    let is_prerender = scanline == prerender;
    let is_rendering_scanline = is_visible_scanline || is_prerender;
    let sprite_height = ppu.registers.sprite_height();

    // OAM corruption bug: If OAMADDR >= 8 when sprite tile loading starts,
    // copy 8 bytes from (OAMADDR & 0xF8) to OAM[0..7]
    // This happens at pixel 257 of the pre-render scanline
    if is_rendering_enabled && is_prerender && pixel == SPRITE_TILE_LOAD_START {
        let oam_address = ppu.registers.oam_address;
        if oam_address >= 8 {
            let source_addr = (oam_address & 0xF8) as usize;
            // Copy 8 bytes from source to OAM[0..7]
            for i in 0..8 {
                let value = ppu.sprites.read_oam((source_addr + i) as u8);
                ppu.sprites.write_oam(i as u8, value);
            }
        }
    }

    // Clear OAMADDR during sprite tile loading (pixels 257-320) on visible and pre-render scanlines
    // This is critical NES PPU hardware behavior
    if is_rendering_enabled
        && is_rendering_scanline
        && (SPRITE_TILE_LOAD_START..=SPRITE_TILE_LOAD_END).contains(&pixel)
    {
        ppu.registers.oam_address = 0;
    }

    // Sprite evaluation during visible scanlines only (NOT pre-render)
    // Only happens when rendering is enabled (either sprites or background)
    // Per NESdev: "Sprite evaluation does not happen on the pre-render scanline"
    if is_visible_scanline && is_rendering_enabled {
        if pixel == FIRST_DOT {
            // Reset sprite evaluation at start of scanline
            ppu.sprites.reset_evaluation();
        } else if (1..=64).contains(&pixel) {
            // Initialize secondary OAM
            ppu.sprites.initialize_secondary_oam_byte(pixel);
        } else if (65..=LAST_VISIBLE_PIXEL).contains(&pixel) {
            // Evaluate sprites for next scanline
            let overflow = ppu.sprites.evaluate_sprites(pixel, scanline, sprite_height);

            // Set overflow flag immediately when detected during evaluation
            if overflow {
                ppu.status.set_sprite_overflow();
            }

            if pixel == LAST_VISIBLE_PIXEL {
                // Finalize evaluation
                ppu.sprites.finalize_evaluation();
            }
        } else if pixel == BG_PREFETCH_START {
            // Swap sprite buffers for rendering
            ppu.sprites.mark_buffers_ready();
            ppu.sprites.swap_buffers();
        }
    }

    // Per NESdev: no sprites are rendered on the first scanline, since evaluation does
    // not happen on the pre-render line. Drop the set line 239 evaluated for line 240.
    if is_prerender && pixel == BG_PREFETCH_START {
        ppu.sprites.clear_sprites_for_first_scanline();
    }

    // Sprite pattern fetching happens on ALL rendering scanlines (including pre-render)
    // This is critical for MMC3 IRQ timing - the A12 transition from BG ($0xxx) to
    // sprite ($1xxx) pattern fetches must happen 241 times per frame.
    // Note: The PPU fetches 8 sprite patterns even on pre-render, using tile $FF
    // for any sprites not found (since evaluation doesn't happen on pre-render).
    if is_rendering_enabled
        && is_rendering_scanline
        && (SPRITE_TILE_LOAD_START..=SPRITE_TILE_LOAD_END).contains(&pixel)
    {
        let sprite_pattern_table = ppu.registers.sprite_pattern_table_addr();
        let cartridge = &ppu.cartridge;
        ppu.sprites.fetch_sprite_pattern(
            pixel,
            scanline,
            prerender,
            sprite_height,
            sprite_pattern_table,
            |addr| {
                Ppu::notify_chr_fetch_kind(cartridge, true);
                ppu.memory.read_chr(addr, cartridge)
            },
        );
    }

    // During cycles 321-340, the PPU repeatedly reads secondary_oam[0] on the
    // internal OAM bus. This is visible via $2004 reads during rendering.
    if is_rendering_enabled && is_rendering_scanline && pixel > SPRITE_TILE_LOAD_END && pixel <= 340
    {
        ppu.sprites.update_idle_oam_latch();
    }
}

/// Phase 2b: what the PPU puts on its address bus this dot (nr-42pa). This is the one place
/// a rendering dot changes the bus: `Ppu::drive_bus` keeps it, tells the mapper, and a $2007
/// read during rendering refills its buffer from it (nr-6wgi). It runs before the fetch
/// phases, so the mapper hears each address before it is read. A fetch's address is on the
/// bus for both of its dots; NESER drives it on the second, where the fetch reads it, because
/// MMC3's IRQ timing is measured there (mmc3_test_2 4-scanline_timing fails a dot earlier).
/// So: the nametable, attribute and two pattern fetches of each background tile at dots
/// 8n+2, +4, +6 and +8, from the v the fetch latched in its first dot; per sprite slot the
/// garbage nametable and attribute fetches at 258+8k and 260+8k, and both pattern planes at
/// 262+8k, low then high, as Mesen2 NesPpu.cpp LoadSprite fetches them, so the high plane
/// goes out two dots before `fetch_sprite_pattern` reads it at 264+8k (A12 is the same for
/// both planes); at dot 0 of a visible line, the
/// pattern address of the tile the dot-339 fetch named (NESdev, PPU rendering, cycle 0; not
/// at line 0 after an odd frame skipped the pre-render line's last dot), and v at dot 0 of
/// the pre-render line. At the start of vblank (line 240, dot 1; Mesen2, after Visual NES)
/// the bus goes back to v, so PPU A12 through vblank is bit 12 of v and MMC3 sees a vblank
/// $2006/$2007 access as a rising edge only from there (nr-5ex). The register sites ($2001,
/// $2006, $2007) drive it in `Ppu`, and the dummy nametable fetches at 337 and 339 drive it
/// at their fetch site in `tick_background`, after that dot's coarse X increment.
fn tick_bus(ppu: &mut Ppu) {
    let scanline = ppu.timing.scanline();
    let pixel = ppu.timing.pixel();
    if scanline == LAST_VISIBLE_SCANLINE_PLUS_ONE && pixel == FIRST_VISIBLE_PIXEL {
        ppu.drive_bus(ppu.registers.v(), PpuBusAccess::Idle);
        return;
    }
    let prerender = ppu.timing.region().prerender_scanline;
    let is_visible_scanline = scanline < LAST_VISIBLE_SCANLINE_PLUS_ONE;
    if !ppu.registers.is_rendering_enabled() || !(is_visible_scanline || scanline == prerender) {
        return;
    }
    let v = ppu.registers.v();
    // A background fetch reads the v latched in its first dot, before a $2006 copy that lands
    // at the end of that dot (nr-3jh), and the bus carries what it reads.
    let fetch_v = ppu.background.fetch_address(v);
    let nametable = |v: u16| 0x2000 | (v & 0x0FFF);
    let attribute = |v: u16| 0x23C0 | (v & 0x0C00) | ((v >> 4) & 0x38) | ((v >> 2) & 0x07);
    match pixel {
        0 if is_visible_scanline && !ppu.skipped_last_prerender_dot => {
            ppu.drive_bus(ppu.background.tile_addr(), PpuBusAccess::Idle);
        }
        0 if is_visible_scanline => {}
        0 => ppu.drive_bus(v, PpuBusAccess::Idle),
        1..=256 | 321..=336 => match (pixel - 1) % 8 {
            1 => ppu.drive_bus(nametable(fetch_v), PpuBusAccess::NametableFetch),
            3 => ppu.drive_bus(attribute(fetch_v), PpuBusAccess::NametableFetch),
            5 => ppu.drive_bus(ppu.background.tile_addr(), PpuBusAccess::PatternFetch),
            7 => ppu.drive_bus(
                ppu.background.tile_addr() | 0x08,
                PpuBusAccess::PatternFetch,
            ),
            _ => {}
        },
        257..=320 => match (pixel - 257) % 8 {
            1 => ppu.drive_bus(nametable(v), PpuBusAccess::NametableFetch),
            3 => ppu.drive_bus(attribute(v), PpuBusAccess::NametableFetch),
            5 => {
                let low_plane = ppu.sprites.pattern_bus_address(
                    usize::from((pixel - 257) / 8),
                    scanline,
                    prerender,
                    ppu.registers.sprite_height(),
                    ppu.registers.sprite_pattern_table_addr(),
                );
                ppu.drive_bus(low_plane, PpuBusAccess::PatternFetch);
                ppu.drive_bus(low_plane + 8, PpuBusAccess::PatternFetch);
            }
            _ => {}
        },
        _ => {}
    }
}

/// Phase 5: Pixel composition and screen output.
fn tick_pixel_output(ppu: &mut Ppu) {
    let scanline = ppu.timing.scanline();
    let pixel = ppu.timing.pixel();
    let is_visible_scanline = scanline < LAST_VISIBLE_SCANLINE_PLUS_ONE;
    let rendering_pixel = is_rendering_pixel(pixel);

    // Render pixels to screen buffer during visible scanlines and pixels
    if is_visible_scanline && rendering_pixel {
        let is_rendering_enabled = ppu.registers.is_rendering_enabled();
        let palette_base: u16 = 0x3F00;
        let screen_x = (pixel - 1) as u32;
        let screen_y = scanline as u32;
        let screen_x_i16 = screen_x as i16;

        if is_rendering_enabled {
            let bg_enabled = ppu.registers.is_background_enabled();
            let sp_enabled = ppu.registers.is_sprite_enabled();
            let show_sprites_left = ppu.registers.show_sprites_left();
            let show_background_left = ppu.registers.show_background_left();
            let grayscale = ppu.registers.is_grayscale();
            let color_emphasis = ppu.registers.color_emphasis();
            let sprite_height = ppu.registers.sprite_height();
            let sprite_0_y = ppu.sprites.sprite_0_oam_y();

            // Get background pixel (only if background rendering is enabled)
            // Note: Shift registers were shifted above, after load (if any) but before reading
            let fine_x = ppu.registers.x();
            // PPUMASK bit 1 clear hides the background in x=0-7: the pixel there is
            // transparent, so the backdrop (or a sprite, whatever its priority) shows.
            let bg_pixel = if bg_enabled && (show_background_left || screen_x >= 8) {
                ppu.background.get_pixel(fine_x)
            } else {
                0 // Background disabled or hidden in the left column, treat as transparent
            };

            // Get sprite pixel (only if sprite rendering is enabled)
            let sprite_pixel = if sp_enabled {
                ppu.sprites.get_pixel(screen_x_i16, show_sprites_left)
            } else {
                None
            };
            let has_sprite_pixel = sprite_pixel.is_some();
            let (sprite_palette_idx, sprite_is_foreground) =
                if let Some((idx, _sprite_idx, fg)) = sprite_pixel {
                    (idx, fg)
                } else {
                    (0, false)
                };

            // Determine final palette index
            let palette_index = if has_sprite_pixel {
                if bg_pixel == 0 || sprite_is_foreground {
                    sprite_palette_idx // Background transparent or sprite in foreground
                } else {
                    bg_pixel // Sprite in background
                }
            } else {
                bg_pixel // No sprite
            };
            let palette_index_u16 = u16::from(palette_index);

            ppu.track_recent_pixel(screen_x, screen_y, palette_index);

            // Look up color in palette (convert index to address)
            let palette_addr = palette_base + palette_index_u16;
            let mut color_value = ppu.memory.read_palette(palette_addr);
            // PPUMASK grayscale removes color by masking the palette *value* (hardware behavior),
            // which affects only chroma while preserving brightness selection.
            color_value = apply_grayscale(color_value, grayscale);
            let (r, g, b) = ppu.lookup_system_palette(color_value);

            // Apply color emphasis/tint
            let (final_r, final_g, final_b) = apply_color_emphasis(
                color_value,
                r,
                g,
                b,
                color_emphasis,
                ppu.timing.region().swaps_red_green_emphasis,
                ppu.vs_palette.is_some(),
            );

            // Write pixel to screen buffer
            ppu.rendering
                .screen_buffer_mut()
                .set_pixel(screen_x, screen_y, final_r, final_g, final_b);

            // Per NES Dev wiki: "On every dot in these background fetch regions, a 4-bit pixel
            // is selected by the fine x register from the low 8 bits of the pattern and
            // attributes shift registers, which are then shifted."
            // So shift happens AFTER rendering, on every visible pixel
            //Shift registers first
            ppu.background.shift_registers();

            // Sprite 0 hit detection respects the clipping settings:
            // - If sprite clipping is enabled (show_sprites_left=false), sprite pixels
            //   in the leftmost 8 screen pixels (X=0-7) do not trigger hits
            // - If background clipping is enabled (show_background_left=false), background
            //   pixels in the leftmost 8 screen pixels (X=0-7) do not trigger hits
            // - Sprite 0 with Y >= 239 (0xEF) never triggers hits
            // Check for sprite 0 hit AFTER shift_registers (timing fix attempt)
            if bg_enabled && sp_enabled {
                let left_edge = screen_x < 8;
                let show_bg_left = show_background_left;
                let show_sp_left = show_sprites_left;

                // Sprite 0 hit never occurs when sprite 0's OAM Y >= 239
                if sprite_0_y < 0xEF {
                    // Sprite 0 must be on this scanline to trigger hit
                    // Sprites render starting at scanline (Y+1), so check range
                    // Use actual sprite height (8 or 16) from PPUCTRL
                    let sprite_render_start = (sprite_0_y as u16).wrapping_add(1);
                    let sprite_render_end = sprite_render_start.wrapping_add(sprite_height as u16);
                    let in_y_range =
                        scanline >= sprite_render_start && scanline < sprite_render_end;

                    if in_y_range {
                        // Check if clipping should prevent the hit at this screen position
                        let bg_clipped = left_edge && !show_bg_left;
                        let sp_clipped = left_edge && !show_sp_left;

                        // Only check for hit if neither sprite nor background is clipped here
                        if !bg_clipped && !sp_clipped {
                            let sprite_0_present = ppu.sprites.sprite_0_pixel_at(screen_x_i16);

                            // Sprite 0 hit when both background and sprite have non-transparent pixels
                            if sprite_0_present && bg_pixel != 0 {
                                ppu.status.set_sprite_0_hit();
                            }
                        }
                    }
                }
            }

            ppu.sprites.retire_slots_drawn_through(screen_x as u8);
        } else {
            // When rendering is disabled, if v points into palette space ($3F00-$3FFF),
            // output that palette entry; otherwise output universal backdrop ($3F00).
            let v_addr = ppu.registers.v() & 0x3FFF;
            let mut color_value = if (0x3F00..=0x3FFF).contains(&v_addr) {
                ppu.memory.read_palette(v_addr)
            } else {
                ppu.memory.read_palette(palette_base)
            };
            color_value = apply_grayscale(color_value, ppu.registers.is_grayscale());
            let (r, g, b) = ppu.lookup_system_palette(color_value);
            let (final_r, final_g, final_b) = apply_color_emphasis(
                color_value,
                r,
                g,
                b,
                ppu.registers.color_emphasis(),
                ppu.timing.region().swaps_red_green_emphasis,
                ppu.vs_palette.is_some(),
            );

            // Write backdrop color to screen buffer
            ppu.rendering
                .screen_buffer_mut()
                .set_pixel(screen_x, screen_y, final_r, final_g, final_b);

            // The background shifters keep shifting on visible dots with rendering off; only
            // the fetches and reloads stop. Rendering turned back on mid-line then draws the
            // shifted-in constants until the next reload (NESdev "PPU rendering" leaves this
            // open; Mesen2 NesPpu.cpp ProcessScanlineImpl shifts on every visible dot; nr-e4hz).
            ppu.background.shift_registers();
        }
    }
}

/// Phase 6: Process delayed register updates (runs at end of each PPU cycle).
///
/// The second write to $2006 does NOT update v immediately on real hardware.
/// Instead, t is copied to v after a 3 PPU cycle delay (based on Visual NES
/// findings, ref Mesen2 NesPpu.cpp `_updateVramAddrDelay`).
///
/// The v increment after a $2007 read or write lands here too, at the end of
/// the first PPU cycle after the access (ref Mesen2 `_needVideoRamIncrement`),
/// and a $2007 write made during rendering at the end of the fifth (nr-p4zo).
fn tick_delayed_updates(ppu: &mut Ppu) {
    ppu.ignore_vram_read = ppu.ignore_vram_read.saturating_sub(1);
    ppu.apply_pending_vram_increment();
    match ppu.update_vram_addr_delay {
        0 => {}
        1 => {
            ppu.land_pending_vram_addr();
            trace_ppu!(3; "delayed v=t applied v={:04X} y={} x={}",
                ppu.registers.v(),
                ppu.timing.scanline(),
                ppu.timing.pixel(),
            );
        }
        _ => ppu.update_vram_addr_delay -= 1,
    }
    match ppu.ppudata_write_delay {
        0 => {}
        1 => {
            ppu.ppudata_write_delay = 0;
            ppu.land_ppudata_write();
        }
        _ => ppu.ppudata_write_delay -= 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_rendering_pixel_bounds() {
        assert!(!is_rendering_pixel(FIRST_DOT));
        assert!(is_rendering_pixel(FIRST_VISIBLE_PIXEL));
        assert!(is_rendering_pixel(LAST_VISIBLE_PIXEL));
        assert!(!is_rendering_pixel(HORIZONTAL_BITS_COPY_PIXEL));
    }

    #[test]
    fn test_is_bg_fetch_pixel_bounds() {
        assert!(!is_bg_fetch_pixel(FIRST_DOT));
        assert!(is_bg_fetch_pixel(FIRST_VISIBLE_PIXEL));
        assert!(is_bg_fetch_pixel(LAST_VISIBLE_PIXEL));
        assert!(!is_bg_fetch_pixel(HORIZONTAL_BITS_COPY_PIXEL));
        assert!(is_bg_fetch_pixel(BG_PREFETCH_START));
        assert!(is_bg_fetch_pixel(BG_PREFETCH_END));
        assert!(!is_bg_fetch_pixel(DUMMY_NT_FETCH_1));
        assert!(!is_bg_fetch_pixel(LAST_DOT));
    }

    #[test]
    fn test_should_trace_vblank_enter() {
        assert!(should_trace_vblank_enter(
            crate::nes::region::NTSC.vblank_start_scanline,
            crate::nes::region::NTSC.vblank_start_scanline,
            FIRST_VISIBLE_PIXEL,
            false
        ));
        assert!(!should_trace_vblank_enter(
            crate::nes::region::NTSC.vblank_start_scanline,
            crate::nes::region::NTSC.vblank_start_scanline,
            FIRST_VISIBLE_PIXEL,
            true
        ));
        assert!(!should_trace_vblank_enter(
            LAST_VISIBLE_SCANLINE_PLUS_ONE - 1,
            crate::nes::region::NTSC.vblank_start_scanline,
            FIRST_VISIBLE_PIXEL,
            false
        ));
        assert!(!should_trace_vblank_enter(
            crate::nes::region::NTSC.vblank_start_scanline,
            crate::nes::region::NTSC.vblank_start_scanline,
            VBLANK_NMI_LATCH_PIXEL,
            false
        ));
    }

    #[test]
    fn test_should_trace_vblank_exit() {
        let prerender = crate::nes::region::NTSC.prerender_scanline;
        assert!(should_trace_vblank_exit(
            prerender,
            prerender,
            FIRST_VISIBLE_PIXEL
        ));
        assert!(!should_trace_vblank_exit(prerender, prerender, FIRST_DOT));
        // Test that scanline 0 (FIRST_VISIBLE_SCANLINE) is not the pre-render scanline
        assert!(!should_trace_vblank_exit(
            FIRST_VISIBLE_SCANLINE,
            prerender,
            FIRST_VISIBLE_PIXEL
        ));
    }
}
