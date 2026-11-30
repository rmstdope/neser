use super::*;

impl Cpu {
    pub(super) fn tick_ppu_apu_for_cpu_cycles(&mut self, cpu_cycles: u16) {
        self.master_clock.advance_cpu_cycles(cpu_cycles as u64);
        let ppu_cycles = self.master_clock.ppu_cycles_since_last();
        self.ppu.borrow_mut().run_ppu_cycles(ppu_cycles);

        for _ in 0..cpu_cycles {
            let expansion = if self.mapper_has_expansion_audio {
                self.bus.borrow().mapper_expansion_audio_sample()
            } else {
                0.0
            };
            self.apu.borrow_mut().clock_with_expansion(expansion);

            // Synthetic cycles still advance mapper IRQ counters and expansion audio.
            self.bus.borrow_mut().mapper_cpu_cycle();
            self.end_cpu_cycle_latch_irq_line_only();
        }
    }

    pub(super) fn internal_cycle(&mut self) {
        // Advance the CPU/PPU/APU by one CPU cycle without performing a bus read/write.
        if let Some((ref mut tick, total)) = self.current_tick_info {
            trace_cpu!(2;
                "tick ({}/{}) cyc={} [internal]",
                *tick,
                total,
                self.total_cycles
            );
            let _ = total;
            *tick += 1;
        } else {
            trace_cpu!(2; "tick cyc={} [internal]", self.total_cycles);
        }
        self.before_cpu_cycle(false);
        self.after_cpu_cycle(false);
    }

    /// Check if two addresses are on different pages
    pub(super) fn page_crossed(addr1: u16, addr2: u16) -> bool {
        (addr1 & 0xFF00) != (addr2 & 0xFF00)
    }

    pub(super) fn before_cpu_cycle(&mut self, is_write: bool) {
        self.master_clock.before_cpu_cycle(is_write);
        self.total_cycles += 1;
        let ppu_cycles = self.master_clock.ppu_cycles_since_last();
        self.ppu.borrow_mut().run_ppu_cycles(ppu_cycles);

        // CPU-cycle mapper hooks (Konami VRC IRQ counters, expansion audio) run at the start
        // of the cycle, before its bus access (Mesen2 NesCpu::StartCpuCycle). A register write
        // in this cycle lands after this cycle's clock: the write that enables a VRC IRQ is
        // first clocked on the next cycle, and NESER's VRC IRQs came one cycle early (nr-hzgo).
        self.bus.borrow_mut().mapper_cpu_cycle();

        let expansion = if self.mapper_has_expansion_audio {
            self.bus.borrow().mapper_expansion_audio_sample()
        } else {
            0.0
        };
        self.apu.borrow_mut().clock_with_expansion(expansion);
    }

    pub(super) fn after_cpu_cycle(&mut self, is_write: bool) {
        self.master_clock.after_cpu_cycle(is_write);
        let ppu_cycles = self.master_clock.ppu_cycles_since_last();
        self.ppu.borrow_mut().run_ppu_cycles(ppu_cycles);

        // Latch interrupt lines at the end of each CPU cycle.
        // Some edge cases require skipping latching for a single cycle.
        if self.skip_interrupt_latch_this_cycle {
            self.skip_interrupt_latch_this_cycle = false;
            // Mesen2 skips only the IRQ latch here (nr-046); a debug switch (nr-dt39).
            if self.branch_nmi_rule == BranchNmiRule::Mesen2 {
                self.latch_nmi_line();
            }
        } else {
            self.end_cpu_cycle_latch_interrupt_lines();
        }
    }
}
