use super::*;

impl Cpu {
    pub(super) fn should_skip_first_input_clock(read_address: u16, dmc_address: u16) -> bool {
        let is_controller_read = matches!(read_address, 0x4016 | 0x4017);
        is_controller_read && (dmc_address & 0x1F) == (read_address & 0x1F)
    }

    /// The joypad register a DMC get activates besides its own address, when the CPU
    /// is halted on a $4000-$401F read: the 2A03 takes bits 15-5 from the 6502 core
    /// and bits 4-0 from the DMA address (NESdev "DMA", Register conflicts). A fetch
    /// that names the very register being read is `should_skip_first_input_clock`'s
    /// case instead: one contiguous read, no extra clock. A region whose CPU does not
    /// activate aliased registers (the PAL 2A07, `RegionParams`) gets `None`.
    pub(super) fn other_joypad_activated_by_dma(
        activates_aliased_registers: bool,
        read_address: u16,
        dmc_address: u16,
    ) -> Option<u16> {
        let activated = Self::register_aliased_by_dma(read_address, dmc_address)?;
        (activates_aliased_registers
            && matches!(activated, 0x4016 | 0x4017)
            && activated != read_address)
            .then_some(activated)
    }

    /// Whether a DMC get makes the 2A03 read $4015 internally and ignore the external
    /// byte: halted on a $4000-$401F read, a fetch from an address whose low 5 bits are
    /// $15 activates $4015 (NESdev "DMA", Register conflicts: "DMA reads from $C015, 2A03
    /// reads from $4015 internally"). Unlike the joypads, a halted $4015 read itself is
    /// no exception: the internal read still replaces the DMC's byte (Mesen2
    /// `ProcessDmaRead`).
    pub(super) fn status_read_by_dma(
        activates_aliased_registers: bool,
        read_address: u16,
        dmc_address: u16,
    ) -> bool {
        activates_aliased_registers
            && Self::register_aliased_by_dma(read_address, dmc_address) == Some(0x4015)
    }

    /// The 2A03 register a DMA address activates while the 6502 core is halted on
    /// `read_address`: bits 15-5 come from the core, so only a halted $4000-$401F read
    /// puts the DMA address's bits 4-0 onto the register page.
    fn register_aliased_by_dma(read_address: u16, dmc_address: u16) -> Option<u16> {
        ((read_address & 0xFFE0) == 0x4000).then_some(0x4000 | (dmc_address & 0x1F))
    }

    /// If an OAM DMA is pending (triggered by a write to $4014), execute it and
    /// return the number of CPU cycles consumed.
    ///
    /// This is a cycle-accurate implementation that:
    /// - Allows DMC DMA to interrupt the OAM DMA mid-transfer
    /// - Properly handles alignment cycles
    /// - Maintains correct get/put cycle semantics for DMC DMA collision
    ///
    /// Cycle cost (without DMC collision):
    /// - 513 cycles when DMA starts on a "put" cycle (odd total_cycles at DMA start)
    /// - 514 cycles when DMA starts on a "get" cycle (even total_cycles at DMA start)
    ///
    /// NES DMA timing:
    /// - DMA begins on the next CPU cycle after $4014 write
    /// - If $4014 written on even cycle: DMA starts on odd cycle = "put" = no extra align = 513
    /// - If $4014 written on odd cycle: DMA starts on even cycle = "get" = needs align = 514
    ///
    /// With DMC DMA collision:
    /// - DMC and OAM share cycles where possible
    /// - Extra 2-4 cycles depending on when collision occurs
    pub fn handle_oam_dma_if_pending(&mut self) -> Option<u16> {
        let page = self.bus.borrow_mut().take_oam_dma_page()?;

        let cycles_before = self.total_cycles;

        // Halt cycle - hijack the read the CPU was trying to do
        // This is shared by both OAM and DMC DMA if both are pending
        self.tick_single_dma_cycle();

        // Run the OAM DMA transfer with DMC collision handling
        self.run_oam_dma_internal_no_nmi(page);

        let dma_cycles = (self.total_cycles - cycles_before) as u16;

        // Check for NMI after DMA (outside of cycle count for backward compatibility)
        if self.ppu.borrow_mut().poll_nmi() {
            self.trigger_nmi_without_bus_cycles();
            self.tick_ppu_apu_for_cpu_cycles(7);
            self.add_cycles(7);
        }

        Some(dma_cycles)
    }

    /// Tick a single DMA cycle (advances PPU/APU by one CPU cycle).
    /// Also increments the internal CPU cycle counter for get/put cycle tracking.
    fn tick_single_dma_cycle(&mut self) {
        self.master_clock.advance_cpu_cycles(1);
        let ppu_cycles = self.master_clock.ppu_cycles_since_last();
        self.ppu.borrow_mut().run_ppu_cycles(ppu_cycles);

        let expansion = if self.mapper_has_expansion_audio {
            self.bus.borrow().mapper_expansion_audio_sample()
        } else {
            0.0
        };
        self.apu.borrow_mut().clock_with_expansion(expansion);

        // Synthetic cycles (DMA stalls) still advance mapper IRQ counters and expansion audio.
        self.bus.borrow_mut().mapper_cpu_cycle();
        self.end_cpu_cycle_latch_irq_line_only();

        // Increment internal cycle counter for get/put cycle tracking
        self.total_cycles += 1;
    }

    /// Start a DMC DMA transfer.
    /// Called when the DMC sample buffer becomes empty and needs refilling.
    pub(super) fn start_dmc_dma(&mut self) {
        self.dmc_dma_phase = DmcDmaPhase::Halt;
    }

    fn cpu_visible_dmc_dma_pending(&self) -> bool {
        matches!(self.dmc_dma_phase, DmcDmaPhase::Idle) && {
            let mut apu = self.apu.borrow_mut();
            apu.dmc_mut().cpu_dma_pending()
        }
    }

    /// Process any pending DMC DMA during a CPU read cycle.
    /// This is called from `read()` and handles the DMA state machine.
    ///
    /// DMC DMA sequence (per NESdev wiki):
    /// 1. Halt cycle: CPU read is repeated (discarded), consumes _needHalt
    /// 2. Dummy read cycle: CPU read is repeated (discarded), consumes _needDummyRead
    /// 3. Optional alignment cycle: if not on a "get" cycle, repeat read
    /// 4. Get cycle: actual DMC sample byte read
    pub(super) fn process_pending_dmc_dma(&mut self, read_address: u16) {
        // Loop until DMC DMA completes
        while !matches!(self.dmc_dma_phase, DmcDmaPhase::Idle) {
            match self.dmc_dma_phase {
                DmcDmaPhase::Idle => break,
                DmcDmaPhase::Halt => {
                    self.before_cpu_cycle(false);
                    let _ = self.bus.borrow_mut().read(read_address, true);
                    self.after_cpu_cycle(false);
                    self.dmc_dma_phase = DmcDmaPhase::Dummy;
                }
                DmcDmaPhase::Dummy => {
                    self.before_cpu_cycle(false);
                    let _ = self.bus.borrow_mut().read(read_address, true);
                    self.after_cpu_cycle(false);
                    self.dmc_dma_phase = DmcDmaPhase::Aligning;
                }
                DmcDmaPhase::Aligning => {
                    if !self.total_cycles.is_multiple_of(2) {
                        self.before_cpu_cycle(false);
                        let _ = self.bus.borrow_mut().read(read_address, true);
                        self.after_cpu_cycle(false);
                    }
                    self.dmc_dma_phase = DmcDmaPhase::Reading;
                }
                DmcDmaPhase::Reading => {
                    let dma_addr = {
                        let mut apu = self.apu.borrow_mut();
                        apu.dmc_mut().dma_address()
                    };

                    if let Some(addr) = dma_addr {
                        self.before_cpu_cycle(false);
                        let activates = self.dma_activates_aliased_registers;
                        let value = if Self::status_read_by_dma(activates, read_address, addr) {
                            self.bus.borrow_mut().read_dma_with_status_conflict(addr)
                        } else if let Some(joypad) =
                            Self::other_joypad_activated_by_dma(activates, read_address, addr)
                        {
                            self.bus
                                .borrow_mut()
                                .read_dma_with_joypad_conflict(addr, joypad)
                        } else {
                            self.bus.borrow_mut().read(addr, false)
                        };
                        self.log_access(false, addr, value, self.total_cycles);
                        self.after_cpu_cycle(false);
                        self.apu.borrow_mut().dmc_mut().complete_dma_read(value);
                    }

                    self.dmc_dma_phase = DmcDmaPhase::Idle;
                }
            }
        }
    }

    /// Process any pending DMA (OAM and/or DMC) during a CPU read cycle.
    /// Returns whether DMA ran, in which case the caller retries the halted read.
    pub(super) fn process_pending_dma(&mut self, read_address: u16) -> DmaReadOutcome {
        // Check if OAM DMA is pending
        let oam_dma_pending = self.bus.borrow().oam_dma_pending();
        let dmc_dma_pending = self.cpu_visible_dmc_dma_pending();

        if !oam_dma_pending && !dmc_dma_pending {
            return DmaReadOutcome::NoDma;
        }

        // Note: The caller (read()) has already called before_cpu_cycle().
        // We complete that cycle here with the halt read and after_cpu_cycle().

        // If only DMC is pending (no OAM), handle it separately with existing logic
        if !oam_dma_pending && dmc_dma_pending {
            self.start_dmc_dma();

            let dmc_dma_address = {
                let mut apu = self.apu.borrow_mut();
                apu.dmc_mut().dma_address()
            };

            // The halted $4016/$4017 read and the resumed one are separate contiguous
            // reads, so the pad sees one extra clock and the game loses a bit (NESdev
            // "DMA", Register conflicts; Mesen2 the same, nr-8px). The CPU then re-runs
            // the halted read on both ports, never taking the DMC byte as its result
            // (nr-xgb).
            let use_dummy_halt_read = dmc_dma_address
                .map(|address| Self::should_skip_first_input_clock(read_address, address))
                .unwrap_or(false);

            // Halt cycle: complete the CPU cycle started by read() - the read value is discarded
            let _ = self
                .bus
                .borrow_mut()
                .read(read_address, use_dummy_halt_read);
            self.after_cpu_cycle(false);
            self.dmc_dma_phase = DmcDmaPhase::Dummy;

            // Process remaining DMC DMA cycles, then retry the halted read
            self.process_pending_dmc_dma(read_address);

            return DmaReadOutcome::RetryRead;
        }

        // OAM DMA is pending (possibly with DMC collision)
        // Halt cycle: complete the CPU cycle started by read() - the read value is discarded
        let _ = self.bus.borrow_mut().read(read_address, false);
        self.after_cpu_cycle(false);

        // Now run the OAM DMA (which handles DMC collision internally)
        let page = self.bus.borrow_mut().take_oam_dma_page();
        if let Some(page) = page {
            self.run_oam_dma_internal(page);
        }

        DmaReadOutcome::RetryRead
    }

    /// Run OAM DMA internally (called from process_pending_dma or handle_oam_dma_if_pending).
    /// This is the actual OAM DMA loop with DMC collision handling.
    ///
    /// If `handle_nmi` is true, checks for and handles NMI after DMA completes.
    ///
    /// Note: The caller is responsible for the halt cycle. If DMC is pending at start,
    /// it shares that halt cycle which the caller has already consumed.
    fn run_oam_dma_internal_impl(&mut self, page: u8, handle_nmi: bool) {
        let source_base = (page as u16) << 8;

        // Check if DMC DMA is also pending at the start
        let dmc_pending_at_start = self.cpu_visible_dmc_dma_pending();

        // DMC DMA progress states (like Pinky)
        const DMC_IDLE: u8 = 0;
        const DMC_HALT_DONE: u8 = 1;
        const DMC_READY_TO_READ: u8 = 2;

        // OAM size in bytes
        const OAM_SIZE: u16 = 256;

        // Track DMC DMA progress
        // If DMC is pending at start, it shares the halt cycle that the caller consumed
        let mut dmc_progress: u8 = if dmc_pending_at_start {
            DMC_HALT_DONE
        } else {
            DMC_IDLE
        };
        let mut sprite_dma_value: Option<u8> = None;
        let mut sprite_offset: u16 = 0;
        let mut sprite_dma_done = false;

        loop {
            // Check DMC progress
            let dmc_pending = self.cpu_visible_dmc_dma_pending();

            // If DMC becomes pending during OAM DMA, start tracking it
            if dmc_pending && dmc_progress == DMC_IDLE {
                dmc_progress = DMC_HALT_DONE; // halt done (shared with OAM cycle)
            }

            // Helper: are we on a get or put phase?
            let on_get_phase = self.total_cycles.is_multiple_of(2);
            let on_put_phase = !on_get_phase;

            // Can DMC read this cycle?
            let dmc_ready_to_read =
                dmc_pending && dmc_progress >= DMC_READY_TO_READ && on_get_phase;

            // Can OAM read this cycle?
            let oam_ready_to_read = !sprite_dma_done && sprite_dma_value.is_none() && on_get_phase;

            // Can OAM write this cycle?
            let oam_ready_to_write = !sprite_dma_done && sprite_dma_value.is_some() && on_put_phase;

            if dmc_ready_to_read {
                // DMC takes priority - do the DMC read
                let dma_addr = {
                    let mut apu = self.apu.borrow_mut();
                    apu.dmc_mut().dma_address()
                };

                if let Some(addr) = dma_addr {
                    let value = self.bus.borrow_mut().read(addr, false);
                    self.log_access(false, addr, value, self.total_cycles + 1);
                    self.apu.borrow_mut().dmc_mut().complete_dma_read(value);
                }
                self.tick_single_dma_cycle();
                dmc_progress = DMC_IDLE; // DMC done
            } else if oam_ready_to_read {
                // OAM read cycle - also counts as DMC dummy if DMC is waiting
                if dmc_pending && dmc_progress == DMC_HALT_DONE {
                    dmc_progress = DMC_READY_TO_READ; // dummy done
                }
                let addr = source_base.wrapping_add(sprite_offset);
                let value = self.bus.borrow_mut().read(addr, false);
                self.log_access(false, addr, value, self.total_cycles + 1);
                sprite_dma_value = Some(value);
                self.tick_single_dma_cycle();
            } else if oam_ready_to_write {
                // OAM write cycle - also counts as DMC alignment if DMC is waiting
                if dmc_pending && dmc_progress == DMC_HALT_DONE {
                    dmc_progress = DMC_READY_TO_READ; // alignment done
                }
                let value = sprite_dma_value.take().unwrap();
                self.log_access(true, 0x2004, value, self.total_cycles + 1);
                self.ppu.borrow_mut().write_oam_data_dma(value);
                self.tick_single_dma_cycle();
                sprite_offset += 1;
                if sprite_offset >= OAM_SIZE {
                    sprite_dma_done = true;
                }
            } else if dmc_pending || !sprite_dma_done {
                // Alignment/dummy cycle
                if dmc_pending && dmc_progress == DMC_HALT_DONE {
                    dmc_progress = DMC_READY_TO_READ;
                }
                self.tick_single_dma_cycle();
            } else {
                // All done
                break;
            }
        }

        // Check for NMI after DMA (only if requested)
        if handle_nmi && self.ppu.borrow_mut().poll_nmi() {
            self.trigger_nmi_without_bus_cycles();
            self.tick_ppu_apu_for_cpu_cycles(7);
            self.add_cycles(7);
        }
    }

    /// Run OAM DMA without NMI handling (for handle_oam_dma_if_pending which handles NMI separately)
    fn run_oam_dma_internal_no_nmi(&mut self, page: u8) {
        self.run_oam_dma_internal_impl(page, false);
    }

    /// Run OAM DMA with NMI handling (for process_pending_dma)
    fn run_oam_dma_internal(&mut self, page: u8) {
        self.run_oam_dma_internal_impl(page, true);
    }
}
