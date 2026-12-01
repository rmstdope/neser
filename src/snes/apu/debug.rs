//! What the SNES debugger's SPC700 window may read of the audio processor
//! (nr-hhfy.5): its registers and run state, the ports, the timers, and memory
//! read without side effects. Nothing here changes the machine.

use super::SnesApu;

/// Whether the SPC700 runs, or what halted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpcRunState {
    Running,
    /// Halted by SLEEP.
    Sleeping,
    /// Halted by STOP, until reset.
    Stopped,
}

/// One timer as the Registers panel shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpcTimerView {
    /// Its enable bit in CONTROL ($F1).
    pub enabled: bool,
    /// The up-counter that is compared with the target.
    pub counter: u8,
    /// The target ($FA-$FC); 0 means 256.
    pub target: u8,
}

/// The SPC700 and what surrounds it, read at one instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpcDebugView {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub psw: u8,
    pub state: SpcRunState,
    /// SPC700 cycles since power-on (a save state restarts the count).
    pub cycles: u64,
    /// The four bytes the 65816 last wrote to the ports ($2140-$2143).
    pub ports_in: [u8; 4],
    /// The four bytes the SPC700 last wrote to $F4-$F7.
    pub ports_out: [u8; 4],
    pub timers: [SpcTimerView; 3],
}

impl SnesApu {
    pub fn debug_view(&self) -> SpcDebugView {
        let cpu = &self.spc700;
        let state = if !cpu.is_halted() {
            SpcRunState::Running
        } else if self.peek_opcode_at(cpu.pc().wrapping_sub(1)) == 0xFF {
            // Both halts leave the PC past their opcode; only STOP is `FF`.
            SpcRunState::Stopped
        } else {
            SpcRunState::Sleeping
        };
        SpcDebugView {
            a: cpu.a(),
            x: cpu.x(),
            y: cpu.y(),
            sp: cpu.sp(),
            pc: cpu.pc(),
            psw: cpu.psw(),
            state,
            cycles: self.spc_cycles_executed,
            ports_in: self.main_to_spc_latch,
            ports_out: self.spc_to_main_ports,
            timers: std::array::from_fn(|i| {
                let (enabled, counter, target) = self.timers.debug_view(i);
                SpcTimerView {
                    enabled,
                    counter,
                    target,
                }
            }),
        }
    }

    /// The byte the SPC700 would fetch at `addr`: the boot ROM over
    /// $FFC0-$FFFF while it is mapped, the port and $F8/$F9 registers, RAM
    /// elsewhere. Reading it changes nothing.
    pub fn debug_peek_code(&self, addr: u16) -> u8 {
        self.peek_opcode_at(addr)
    }

    /// The audio RAM itself at `addr`.
    pub fn debug_ram(&self, addr: u16) -> u8 {
        self.aram[usize::from(addr)]
    }

    /// The DSP register `reg` (00-7F).
    pub fn debug_dsp_register(&self, reg: u8) -> u8 {
        self.dsp.read_reg(reg & 0x7F)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An APU whose SPC700 is about to run `code` from `addr`.
    fn running(addr: u16, code: &[u8]) -> SnesApu {
        let mut apu = SnesApu::new(None);
        for (i, &byte) in code.iter().enumerate() {
            apu.aram[usize::from(addr) + i] = byte;
        }
        apu.spc700.set_pc_for_test(addr);
        apu
    }

    /// Tick master clocks until `done`, at most `max`.
    fn tick_until(apu: &mut SnesApu, max: u32, done: impl Fn(&SnesApu) -> bool) {
        for _ in 0..max {
            if done(apu) {
                return;
            }
            apu.tick();
        }
        assert!(done(apu), "not reached in {max} master clocks");
    }

    #[test]
    fn view_after_reset_is_at_the_boot_rom_entry() {
        let apu = SnesApu::new(None);
        let v = apu.debug_view();
        assert_eq!(v.pc, 0xFFC0);
        assert_eq!(v.state, SpcRunState::Running);
        assert_eq!((v.ports_in, v.ports_out), ([0; 4], [0; 4]));
        assert!(v.timers.iter().all(|t| !t.enabled));
        assert_eq!(v.cycles, 0);
    }

    #[test]
    fn the_boot_rom_answers_aa_bb_on_its_ports() {
        let mut apu = SnesApu::new(None);
        tick_until(&mut apu, 200_000, |a| {
            a.debug_view().ports_out == [0xAA, 0xBB, 0, 0]
        });
        let v = apu.debug_view();
        assert_eq!(v.sp, 0xEF, "mov x,#$ef ; mov sp,x ran");
        assert!(v.cycles > 0);
        assert_eq!(v.cycles, apu.spc_cycles_executed_for_test());
    }

    #[test]
    fn sleep_and_stop_are_told_apart() {
        for (opcode, state) in [(0xEF, SpcRunState::Sleeping), (0xFF, SpcRunState::Stopped)] {
            let mut apu = running(0x0200, &[0x00, opcode]);
            tick_until(&mut apu, 2_000, |a| {
                a.debug_view().state != SpcRunState::Running
            });
            assert_eq!(apu.debug_view().state, state);
            assert_eq!(
                apu.debug_view().pc,
                0x0202,
                "the PC is past the halting instruction"
            );
        }
    }

    #[test]
    fn timers_read_on_with_counter_and_target_or_off() {
        let mut apu = SnesApu::new(None);
        apu.write_spc_memory_for_test(0x00FA, 0x20);
        apu.write_spc_control_for_test(0x01);
        let timers = apu.debug_view().timers;
        assert_eq!(
            timers[0],
            SpcTimerView {
                enabled: true,
                counter: 0,
                target: 0x20
            }
        );
        assert!(!timers[1].enabled && !timers[2].enabled);
    }

    #[test]
    fn ports_in_are_what_the_65816_last_wrote() {
        let mut apu = SnesApu::new(None);
        apu.write_main_port(0, 0x01);
        apu.write_main_port(3, 0xCC);
        assert_eq!(apu.debug_view().ports_in, [0x01, 0, 0, 0xCC]);
    }

    #[test]
    fn code_ram_and_dsp_reads_change_nothing() {
        let mut apu = SnesApu::new(None);
        apu.aram[0xFFC0] = 0x12;
        apu.aram[0x0200] = 0x34;
        assert_eq!(apu.debug_peek_code(0xFFC0), 0xCD, "the boot ROM is mapped");
        assert_eq!(apu.debug_ram(0xFFC0), 0x12, "the RAM under it");
        assert_eq!(apu.debug_peek_code(0x0200), 0x34);
        assert_eq!(apu.debug_ram(0x0200), 0x34);
        apu.write_spc_memory_for_test(0x00F2, 0x0C); // MVOLL
        apu.write_spc_memory_for_test(0x00F3, 0x7F);
        assert_eq!(apu.debug_dsp_register(0x0C), 0x7F);
        assert_eq!(
            apu.debug_dsp_register(0x8C),
            0x7F,
            "the register number wraps at 7F"
        );
        let before = apu.capture_state();
        let _ = (
            apu.debug_view(),
            apu.debug_peek_code(0x00FD),
            apu.debug_ram(0x00FD),
        );
        assert_eq!(apu.capture_state(), before);
    }
}
