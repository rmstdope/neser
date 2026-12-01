//! The debugger's hold on the SPC700 (nr-hhfy.5), reached through the
//! console: arm the stops, see where the SPC700 is held, release it, take
//! its trace, and settle it at an instruction boundary. See
//! [`crate::snes::apu::debug`] for how the APU holds it.

use super::Snes;
use crate::snes::apu::SnesApu;
use crate::snes::apu::debug::{SpcDebugHooks, SpcStop};

impl Snes {
    fn apu_mut(&mut self) -> Option<&mut SnesApu> {
        Some(self.cpu.as_mut()?.bus_mut().apu_mut_for_debugger())
    }

    /// Arm the SPC700's stops, or disarm them (`None`).
    pub fn spc_arm(&mut self, hooks: Option<SpcDebugHooks>) {
        if let Some(apu) = self.apu_mut() {
            apu.debug_arm(hooks);
        }
    }

    /// Where the SPC700 is held, if it is.
    pub fn spc_stop(&self) -> Option<SpcStop> {
        self.cpu.as_ref()?.bus().apu_for_debugger().debug_stop()
    }

    /// Release a held SPC700; a PC breakpoint at its PC is skipped once.
    pub fn spc_resume(&mut self) {
        if let Some(apu) = self.apu_mut() {
            apu.debug_resume();
        }
    }

    /// The SPC700 instructions started since the last call.
    pub fn spc_take_trace(&mut self) -> Vec<(u16, [u8; 3])> {
        self.apu_mut()
            .map(SnesApu::debug_take_trace)
            .unwrap_or_default()
    }

    /// Finish the SPC700's instruction in flight, ahead of the clock.
    pub fn spc_settle(&mut self) {
        if let Some(apu) = self.apu_mut() {
            apu.debug_settle();
        }
    }
}

#[cfg(test)]
impl Snes {
    /// Start the SPC700 on `code` placed at `addr`, between instructions.
    pub(crate) fn load_spc_program_for_test(&mut self, addr: u16, code: &[u8]) {
        if let Some(apu) = self.apu_mut() {
            apu.load_spc_program_for_test(addr, code);
        }
    }

    /// Whether the SPC700 is in the middle of an instruction.
    pub(crate) fn spc_in_flight_for_test(&self) -> bool {
        self.cpu
            .as_ref()
            .is_some_and(|cpu| cpu.bus().apu_for_debugger().spc700_in_flight_for_test())
    }
}

#[cfg(test)]
mod tests {
    use crate::platform::emulator::Emulator;
    use crate::snes::apu::debug::{SpcDebugHooks, SpcStop};
    use crate::snes::debugging::test_support::snes_running;

    #[test]
    fn a_write_hook_on_00f4_holds_the_boot_rom_as_it_answers() {
        // The boot ROM's `mov $f4,#$aa` at FFC9 is the first write to the port.
        let mut snes = snes_running(&[0x80, 0xFE]);
        snes.spc_arm(Some(SpcDebugHooks {
            write_breakpoints: vec![0x00F4],
            trace: true,
            ..Default::default()
        }));
        snes.spc_resume();
        for _ in 0..200_000 {
            if snes.spc_stop().is_some() {
                break;
            }
            snes.run_tick();
        }
        assert_eq!(snes.spc_stop(), Some(SpcStop::Write(0x00F4)));
        let view = snes.spc_debug_view().unwrap();
        assert_eq!(view.pc, 0xFFCC);
        assert_eq!(view.ports_out, [0xAA, 0, 0, 0]);
        let trace = snes.spc_take_trace();
        assert_eq!(trace.last(), Some(&(0xFFC9, [0x8F, 0xAA, 0xF4])));
        snes.spc_arm(None);
        assert_eq!(snes.spc_stop(), None);
    }

    #[test]
    fn settling_leaves_the_spc700_between_instructions() {
        let mut snes = snes_running(&[0x80, 0xFE]);
        snes.run_tick();
        snes.spc_settle();
        assert!(!snes.spc_in_flight_for_test());
    }
}
