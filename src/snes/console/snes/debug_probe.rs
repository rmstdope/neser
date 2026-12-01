//! What the SNES debugger may read of a running console, and nothing more:
//! the 65816's registers and wait state, the PPU's position and interrupt
//! settings, the CPU's stores of its last step, the SPC700's registers, ports
//! and timers (nr-hhfy.5), and memory read without side effects. Nothing here
//! changes the machine.

use std::path::PathBuf;

use super::Snes;
use crate::snes::apu::debug::SpcDebugView;

/// The main CPU and the timing around it, read at one instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnesDebugProbe {
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    pub d: u16,
    pub db: u8,
    pub pb: u8,
    pub pc: u16,
    pub p: u8,
    /// Emulation mode (the hidden E flag).
    pub emulation: bool,
    /// Halted by WAI until an interrupt.
    pub waiting: bool,
    /// A waiting WAI wakes in the next step (and, with IRQs masked, runs the next instruction).
    pub wakes: bool,
    /// Halted by STP until reset.
    pub stopped: bool,
    /// Master clocks since power-on.
    pub master_clock: u64,
    /// Frames completed since the game was loaded.
    pub frame: u64,
    pub scanline: u16,
    pub dot: u16,
    /// NMITIMEN bit 7.
    pub nmi_enabled: bool,
    /// NMITIMEN bits 4–5: bit 0 H, bit 1 V.
    pub irq_mode: u8,
    pub in_vblank: bool,
    pub in_hblank: bool,
    /// TIMEUP ($4211 bit 7), the H/V timer IRQ flag, read without acknowledging it.
    pub timeup: bool,
    /// Timer matches so far, TIMEUP acknowledged between them or not.
    pub timer_irq_matches: u64,
    /// Instructions executed since power-on (interrupt entries and waits do not count).
    pub instructions: u64,
}

impl SnesDebugProbe {
    /// PB:PC as one 24-bit address.
    pub fn pc24(&self) -> u32 {
        (u32::from(self.pb) << 16) | u32::from(self.pc)
    }
}

impl Snes {
    /// The CPU and timing state, or `None` with no game loaded.
    pub fn debug_probe(&self) -> Option<SnesDebugProbe> {
        use crate::snes::bus::SnesBus as _;
        let cpu = self.cpu.as_ref()?;
        let bus = cpu.bus();
        let ppu = bus.ppu_for_debugger();
        let position = ppu.position();
        Some(SnesDebugProbe {
            a: cpu.read_a(),
            x: cpu.read_x(),
            y: cpu.read_y(),
            s: cpu.read_s(),
            d: cpu.read_d(),
            db: cpu.read_dbr(),
            pb: cpu.read_pbr(),
            pc: cpu.read_pc(),
            p: cpu.read_p(),
            emulation: cpu.emulation_mode(),
            waiting: cpu.is_waiting(),
            wakes: cpu.wakes_next_step(),
            stopped: cpu.is_stopped(),
            master_clock: bus.master_clock(),
            frame: self.frames,
            scanline: position.scanline,
            dot: position.dot,
            nmi_enabled: ppu.nmi_enabled(),
            irq_mode: ppu.irq_mode(),
            in_vblank: ppu.in_vblank(),
            in_hblank: ppu.in_hblank(),
            timeup: ppu.timeup_flag(),
            timer_irq_matches: ppu.timer_irq_matches(),
            instructions: cpu.instructions_executed(),
        })
    }

    /// The PPU's video state for the PPU Viewer, or `None` with no game
    /// loaded; `with_screens` also composes the main and sub screens.
    pub fn ppu_video_state(
        &self,
        with_screens: bool,
    ) -> Option<crate::snes::ppu::viewer::PpuVideoState> {
        let cpu = self.cpu.as_ref()?;
        Some(cpu.bus().ppu_for_debugger().video_state(with_screens))
    }

    /// The byte at a CPU address, read without side effects; `None` where the
    /// memory map has nothing, or where reading would change the machine.
    pub fn debug_peek(&self, addr: u32) -> Option<u8> {
        self.cpu.as_ref()?.bus().debug_peek(addr)
    }

    /// The addresses the CPU stored to during its last step (DMA not included).
    pub fn cpu_writes(&self) -> &[u32] {
        self.cpu.as_ref().map_or(&[], |cpu| cpu.cpu_writes())
    }

    /// The first CPU address of the cartridge's save RAM, or `None` without one.
    pub fn sram_cpu_address(&self) -> Option<u32> {
        self.cpu.as_ref()?.bus().sram_cpu_address()
    }

    /// The SPC700 and its ports and timers, or `None` with no game loaded.
    pub fn spc_debug_view(&self) -> Option<SpcDebugView> {
        Some(self.cpu.as_ref()?.bus().apu_for_debugger().debug_view())
    }

    /// The byte the SPC700 would fetch at `addr`, read without side effects.
    pub fn spc_peek_code(&self, addr: u16) -> Option<u8> {
        Some(
            self.cpu
                .as_ref()?
                .bus()
                .apu_for_debugger()
                .debug_peek_code(addr),
        )
    }

    /// The audio RAM at `addr`.
    pub fn spc_ram(&self, addr: u16) -> Option<u8> {
        Some(self.cpu.as_ref()?.bus().apu_for_debugger().debug_ram(addr))
    }

    /// The DSP register `reg` (00-7F).
    pub fn dsp_register(&self, reg: u8) -> Option<u8> {
        Some(
            self.cpu
                .as_ref()?
                .bus()
                .apu_for_debugger()
                .debug_dsp_register(reg),
        )
    }

    /// The `.debug` file beside the game: its breakpoints and watches.
    pub fn debug_path(&self) -> Option<PathBuf> {
        self.rom_path
            .as_ref()
            .map(|path| path.with_extension("debug"))
    }
}

#[cfg(test)]
mod tests {
    use crate::platform::emulator::Emulator;
    use crate::snes::debugging::test_support::{
        CODE, lorom_with_code, snes_running, snes_with_rom,
    };

    #[test]
    fn debug_probe_reads_the_cpu_just_after_reset() {
        let snes = snes_running(&[0xEA]);
        let p = snes.debug_probe().expect("a game is loaded");
        assert!(p.emulation);
        assert_eq!(p.s, 0x01FF);
        assert_eq!(p.pc24(), CODE);
        assert_eq!(p.db, 0);
        assert_eq!(p.p & 0x34, 0x34, "M, X and I set");
        assert!(!p.waiting && !p.stopped);
        assert_eq!(p.frame, 0);
        assert!(!p.nmi_enabled);
        assert_eq!(p.irq_mode, 0);
        assert!(p.master_clock >= 186, "the reset startup delay has run");
        assert_eq!(p.instructions, 0);
    }

    #[test]
    fn ppu_video_state_reads_the_ppu_after_a_store() {
        // sep #$20 ; lda #$05 ; sta $2105 (BGMODE = 5) ; nop
        let mut snes = snes_running(&[0xE2, 0x20, 0xA9, 0x05, 0x8D, 0x05, 0x21, 0xEA]);
        for _ in 0..3 {
            snes.run_tick();
        }
        let state = snes.ppu_video_state(false).expect("a game is loaded");
        assert_eq!(state.bg_mode, 5);
        assert!(state.screens.is_none());
        assert!(snes.ppu_video_state(true).unwrap().screens.is_some());
        let none =
            crate::snes::console::Snes::new(crate::snes::test_support::snes_test_app_context());
        assert_eq!(none.ppu_video_state(false), None);
    }

    #[test]
    fn no_game_no_probe() {
        let snes =
            crate::snes::console::Snes::new(crate::snes::test_support::snes_test_app_context());
        assert_eq!(snes.debug_probe(), None);
        assert_eq!(snes.debug_peek(0x7E_0000), None);
        assert!(snes.cpu_writes().is_empty());
    }

    #[test]
    fn cpu_writes_lists_the_stores_of_one_step() {
        // lda #$12 ; sta $0010 ; nop
        let mut snes = snes_running(&[0xA9, 0x12, 0x8D, 0x10, 0x00, 0xEA]);
        snes.run_tick();
        assert!(snes.cpu_writes().is_empty());
        snes.run_tick();
        assert_eq!(snes.cpu_writes(), &[0x00_0010]);
        assert_eq!(snes.debug_peek(0x7E_0010), Some(0x12));
        snes.run_tick();
        assert!(snes.cpu_writes().is_empty(), "the next step starts afresh");
        assert_eq!(snes.debug_probe().unwrap().instructions, 3);
    }

    #[test]
    fn debug_peek_is_none_where_nothing_is_or_reading_would_change_the_game() {
        let snes = snes_running(&[0xA9, 0x12]);
        assert_eq!(snes.debug_peek(0x00_8000), Some(0xA9), "ROM");
        assert_eq!(snes.debug_peek(0x00_0010), Some(0x00), "WRAM mirror");
        assert_eq!(snes.debug_peek(0x7F_FFFF), Some(0x00), "WRAM");
        assert_eq!(snes.debug_peek(0x70_0000), None, "no save RAM");
        assert_eq!(snes.debug_peek(0x00_2100), None, "write-only PPU register");
        assert_eq!(
            snes.debug_peek(0x00_4210),
            None,
            "RDNMI acknowledges on read"
        );
        assert_eq!(
            snes.debug_peek(0x00_4211),
            None,
            "TIMEUP acknowledges on read"
        );
        assert_eq!(
            snes.debug_peek(0x00_2180),
            None,
            "WMDATA advances its address"
        );
        assert!(
            snes.debug_peek(0x00_4300).is_some(),
            "DMA registers read freely"
        );
        assert!(
            snes.debug_peek(0x00_4216).is_some(),
            "math results read freely"
        );
    }

    #[test]
    fn save_ram_has_an_address_and_reads_when_the_game_has_it() {
        let with = snes_with_rom(&lorom_with_code(&[0xEA], true));
        assert_eq!(with.sram_cpu_address(), Some(0x70_0000));
        assert!(with.debug_peek(0x70_0000).is_some());
        let without = snes_running(&[0xEA]);
        assert_eq!(without.sram_cpu_address(), None);
    }

    #[test]
    fn wai_and_stp_show_in_the_probe() {
        let mut waiting = snes_running(&[0xCB]);
        waiting.run_tick();
        assert!(waiting.debug_probe().unwrap().waiting);
        let mut stopped = snes_running(&[0xDB]);
        stopped.run_tick();
        assert!(stopped.debug_probe().unwrap().stopped);
    }

    #[test]
    fn frames_count_every_completed_frame() {
        let mut snes = snes_running(&[0x80, 0xFE]); // bra *
        for _ in 0..2 {
            while !snes.is_ready_to_render() {
                snes.run_tick();
            }
            snes.clear_ready_to_render();
        }
        let p = snes.debug_probe().unwrap();
        assert_eq!(p.frame, 2);
        assert!(p.scanline < 262);
    }

    #[test]
    fn the_spc700_is_read_through_the_console() {
        use crate::snes::apu::debug::SpcRunState;
        let mut snes = snes_running(&[0x80, 0xFE]); // bra *
        let v = snes.spc_debug_view().expect("a game is loaded");
        assert!(v.pc >= 0xFFC0, "in the boot ROM: {:04X}", v.pc);
        assert_eq!(v.state, SpcRunState::Running);
        assert_eq!(snes.spc_peek_code(0xFFC0), Some(0xCD), "the boot ROM");
        while snes.spc_debug_view().unwrap().ports_out != [0xAA, 0xBB, 0, 0] {
            snes.run_tick();
        }
        assert_eq!(
            snes.spc_ram(0x00EF),
            Some(0),
            "the boot ROM cleared the zero page"
        );
        assert!(snes.dsp_register(0x6C).is_some());
        let empty =
            crate::snes::console::Snes::new(crate::snes::test_support::snes_test_app_context());
        assert_eq!(empty.spc_debug_view(), None);
        assert_eq!(empty.spc_ram(0), None);
    }

    #[test]
    fn the_debug_file_sits_beside_the_game() {
        let mut snes = snes_running(&[0xEA]);
        snes.load_rom(&lorom_with_code(&[0xEA], false), "/games/mario.sfc")
            .unwrap();
        assert_eq!(
            snes.debug_path(),
            Some(std::path::PathBuf::from("/games/mario.debug"))
        );
    }
}
