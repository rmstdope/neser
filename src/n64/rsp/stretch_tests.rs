//! [`Rsp::run_stretch`] against the one-cycle ticks it stands in for (nr-99pa.19), and
//! [`Rsp::run_lagged`] against the ticks of the CPU's steps (nr-99pa.23).

use super::*;

/// The console's side of an RSP, ticked as `SystemBus::tick` ticks it.
#[derive(Clone)]
struct Rig {
    rsp: Rsp,
    sp: Vec<u8>,
    rdram: Rdram,
    dp: Rdp,
    /// CPU cycles so far.
    time: u64,
}

/// What the rest of the console sees of the RSP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    halted: bool,
    interrupt: bool,
    synced: bool,
}

impl Rig {
    fn new(program: &[u32]) -> Self {
        let mut sp = vec![0; 0x2000];
        for (i, w) in program.iter().enumerate() {
            sp[0x1000 + 4 * i..0x1004 + 4 * i].copy_from_slice(&w.to_be_bytes());
        }
        let mut rig = Self {
            rsp: Rsp::new(),
            sp,
            rdram: Rdram::new(0x1000),
            dp: Rdp::new(),
            time: 0,
        };
        // A Sync Full at RDRAM 0x800, for a program that points the RDP there.
        rig.rdram.write32(0x800, 0x2900_0000);
        rig.write(4, 1);
        rig
    }

    fn env<'a>(sp: &'a mut [u8], rdram: &'a mut Rdram, dp: &'a mut Rdp) -> Env<'a> {
        Env {
            sp,
            rdram,
            dp,
            dp_synced: false,
        }
    }

    fn write(&mut self, reg: u32, v: u32) {
        let mut env = Self::env(&mut self.sp, &mut self.rdram, &mut self.dp);
        self.rsp.write_reg(reg, v, &mut env);
    }

    /// One CPU cycle; true when a Sync Full ran in it.
    fn tick(&mut self) -> bool {
        self.time += 1;
        if !self.rsp.needs_tick() || self.rsp.bank(1) {
            return false;
        }
        self.dp.clock3 = self.time * 2;
        let mut env = Self::env(&mut self.sp, &mut self.rdram, &mut self.dp);
        self.rsp.tick(1, &mut env);
        env.dp_synced
    }

    /// Up to `most` cycles in one stretch: how many ran, and whether a Sync Full did.
    fn stretch(&mut self, most: u64) -> (u64, bool) {
        let mut env = Self::env(&mut self.sp, &mut self.rdram, &mut self.dp);
        let ran = self.rsp.run_stretch(most, self.time * 2, &mut env);
        let synced = env.dp_synced;
        self.time += ran;
        (ran, synced)
    }

    fn seen(&self, synced: bool) -> Seen {
        Seen {
            halted: self.rsp.is_halted(),
            interrupt: self.rsp.interrupt(),
            synced,
        }
    }

    fn state(&self) -> Vec<u8> {
        let mut rdram = vec![0; self.rdram.len()];
        for (at, byte) in rdram.iter_mut().enumerate() {
            *byte = self.rdram.get8(at).unwrap();
        }
        postcard::to_allocvec(&(&self.rsp, &self.sp, rdram, &self.dp, self.time))
            .expect("serialises")
    }

    /// Runs one stretch of up to `most` and the same cycles ticked, and compares the two: the
    /// machine is the same, nothing was seen before the last cycle, and a short stretch is one
    /// that saw something or cannot go on.
    fn check(&mut self, most: u64) -> u64 {
        let mut ticked = self.clone();
        let before = self.seen(false);
        let dma_busy = self.rsp.dma.is_busy();
        let (ran, synced) = self.stretch(most);
        assert!(ran <= most);
        let mut seen_synced = false;
        for cycle in 1..=ran {
            seen_synced |= ticked.tick();
            if cycle < ran {
                assert_eq!(
                    ticked.seen(seen_synced),
                    before,
                    "seen at cycle {cycle} of {ran}"
                );
                assert_eq!(
                    ticked.rsp.dma.is_busy(),
                    dma_busy,
                    "DMA at cycle {cycle} of {ran}"
                );
            }
        }
        assert_eq!(synced, seen_synced);
        assert!(
            self.state() == ticked.state(),
            "after {ran} of {most} cycles"
        );
        if ran == 0 {
            // The cycle it would not run is ticked, as the bus does.
            self.tick();
            return 1;
        }
        if ran < most {
            let after = self.seen(synced);
            assert!(
                after != before
                    || (!dma_busy && self.rsp.dma.is_busy())
                    || self.rsp.dma.cycles_left() == 1,
                "stopped after {ran} of {most} for nothing"
            );
        }
        ran
    }
}

const BREAK: u32 = 0x0000_000D;

fn addiu(rt: u32, rs: u32, imm: u16) -> u32 {
    0x2400_0000 | rs << 21 | rt << 16 | imm as u32
}
fn mtc0(rt: u32, reg: u32) -> u32 {
    0x4080_0000 | rt << 16 | reg << 11
}
fn mfc0(rt: u32, reg: u32) -> u32 {
    0x4000_0000 | rt << 16 | reg << 11
}
/// `j 0 ; nop`.
const AGAIN: [u32; 2] = [0x0800_0000, 0];

/// A counting loop around `body`.
fn looping(body: &[u32]) -> Vec<u32> {
    let mut program = vec![addiu(9, 9, 1)];
    program.extend_from_slice(body);
    program.extend(AGAIN);
    program
}

fn whole_in_one(program: &[u32], most: u64) -> (Rig, u64) {
    let mut rig = Rig::new(program);
    let ran = rig.check(most);
    (rig, ran)
}

#[test]
fn a_stretch_of_a_running_program_runs_every_cycle() {
    for most in 1..40 {
        assert_eq!(whole_in_one(&looping(&[]), most).1, most);
    }
}

#[test]
fn a_stretch_ends_with_the_cycle_that_halts_the_rsp() {
    let (rig, ran) = whole_in_one(&[addiu(1, 0, 1), BREAK], 1000);
    assert!(rig.rsp.is_halted());
    assert_eq!(ran, 3);
}

#[test]
fn a_stretch_ends_with_the_cycle_of_a_break_that_interrupts() {
    let mut rig = Rig::new(&[addiu(1, 0, 1), BREAK]);
    rig.write(4, 1 << 8); // SET_INTBREAK
    assert_eq!(rig.check(1000), 3);
    assert!(rig.rsp.is_halted() && rig.rsp.interrupt());
}

#[test]
fn a_stretch_ends_with_the_cycle_that_moves_the_interrupt() {
    // addiu r1,r0,SET_INTR ; mtc0 r1,SP_STATUS ; then CLR_INTR.
    let program = looping(&[addiu(1, 0, 0x10), mtc0(1, 4), addiu(2, 0, 8), mtc0(2, 4)]);
    let mut rig = Rig::new(&program);
    rig.check(1000);
    assert!(rig.rsp.interrupt());
    rig.check(1000);
    assert!(!rig.rsp.interrupt());
}

#[test]
fn a_stretch_ends_with_the_cycle_that_runs_a_sync_full() {
    // addiu r1,r0,0x800 ; mtc0 r1,DPC_START ; addiu r2,r0,0x808 ; mtc0 r2,DPC_END
    let program = looping(&[
        addiu(1, 0, 0x800),
        mtc0(1, 8),
        addiu(2, 0, 0x808),
        mtc0(2, 9),
    ]);
    let mut rig = Rig::new(&program);
    assert!(rig.check(1000) < 10);
}

#[test]
fn a_stretch_ends_with_the_cycle_that_starts_a_dma_and_before_the_one_that_ends_it() {
    // mtc0 r0,DMA_SPADDR ; addiu r1,r0,0x100 ; mtc0 r1,DMA_RAMADDR ; addiu r2,r0,0xFF ;
    // mtc0 r2,DMA_RDLEN ; then a second, queued, and a wait for both.
    let program = [
        mtc0(0, 0),
        addiu(1, 0, 0x100),
        mtc0(1, 1),
        addiu(2, 0, 0xFF),
        mtc0(2, 2),
        mtc0(2, 2),
        mfc0(3, 6),
        0x1460_FFFE, // bne r3,r0,-2
        0,
        BREAK,
    ];
    let mut rig = Rig::new(&program);
    assert!(rig.check(1000) < 10, "starts the first");
    assert!(rig.rsp.dma.is_busy());
    let mut calls = 0;
    while !rig.rsp.is_halted() {
        rig.check(1000);
        calls += 1;
        assert!(calls < 20, "the stretches are long ones");
    }
}

#[test]
fn a_halted_rsp_runs_no_stretch() {
    let mut rig = Rig::new(&[BREAK]);
    rig.check(10);
    assert_eq!(rig.stretch(10).0, 0);
}

#[test]
fn stretches_of_random_programs_leave_what_ticks_leave() {
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut random = move |below: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 32) as u32 % below
    };
    for case in 0..400 {
        let program: Vec<u32> = (0..64)
            .map(|_| {
                let (rt, rs) = (1 + random(7), random(8));
                match random(12) {
                    0 => mtc0(rt, random(16)),
                    1 => mfc0(rt, random(16)),
                    2 => addiu(rt, rs, random(0x1000) as u16),
                    3 => addiu(rt, 0, [2, 8, 0x10, 0x100, 0x800, 0x808][random(6) as usize]),
                    4 => 0x8C00_0000 | rs << 21 | rt << 16, // lw
                    5 => 0xAC00_0000 | rs << 21 | rt << 16, // sw
                    6 if random(4) == 0 => BREAK,
                    7 => 0x0800_0000 | random(64), // j
                    _ => addiu(rt, rt, 1),
                }
            })
            .collect();
        let mut rig = Rig::new(&program);
        let mut cycles = 0;
        for _ in 0..50 {
            if rig.rsp.is_halted() && !rig.rsp.dma.is_busy() {
                rig.write(4, 1);
            }
            cycles += rig.check(1 + u64::from(random(100)));
        }
        assert!(cycles > 0, "case {case}");
    }
}

// ---- A CPU that works beside the RSP (nr-99pa.23). ----

impl Rig {
    /// The RSP's part of `SystemBus::tick` for a CPU step of `cycles`.
    fn step_of_cpu(&mut self, cycles: u64) {
        self.time += cycles;
        if !self.rsp.needs_tick() || self.rsp.bank(cycles) {
            return;
        }
        self.dp.clock3 = self.time * 2;
        let mut env = Self::env(&mut self.sp, &mut self.rdram, &mut self.dp);
        self.rsp.tick(cycles, &mut env);
    }
}

/// An RSP let lag as the bus lets it: the cycles it owes, how many it may, and whether the last
/// of them was a step of one cycle.
#[derive(Default)]
struct Lag {
    lag: u64,
    slack: u64,
    single: bool,
    /// The longest lag seen.
    longest: u64,
}

impl Lag {
    fn step(&mut self, rig: &mut Rig, cycles: u64) {
        if self.lag + cycles < self.slack {
            self.lag += cycles;
            self.single = cycles == 1;
            self.longest = self.longest.max(self.lag);
            rig.time += cycles;
            return;
        }
        let lag = std::mem::take(&mut self.lag);
        if lag == 0 {
            rig.step_of_cpu(cycles);
        } else {
            // The steps left behind and this one, at once.
            rig.time += cycles;
            let end = rig.time * 2;
            let mut env = Rig::env(&mut rig.sp, &mut rig.rdram, &mut rig.dp);
            rig.rsp.run_lagged(lag + cycles, cycles == 1, end, &mut env);
        }
        self.slack = rig.rsp.quiet_cycles(&rig.sp);
    }

    fn sync(&mut self, rig: &mut Rig) {
        let lag = std::mem::take(&mut self.lag);
        self.slack = 0;
        if lag > 0 {
            let end = rig.time * 2;
            let mut env = Rig::env(&mut rig.sp, &mut rig.rdram, &mut rig.dp);
            rig.rsp.run_lagged(lag, self.single, end, &mut env);
        }
    }
}

#[test]
fn lagging_over_the_rsps_own_work_leaves_what_the_cpus_steps_leave() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = move |below: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 32) as u32 % below
    };
    let mut longest = 0;
    for case in 0..2000 {
        // Every other case has little to reach outside with, so its lags are long ones.
        let outside = if case % 2 == 0 { 12 } else { 60 };
        let program: Vec<u32> = (0..64)
            .map(|_| {
                let (rt, rs) = (1 + random(7), random(8));
                match random(outside) {
                    0 => mtc0(rt, random(16)),
                    1 => mfc0(rt, random(16)),
                    2 => addiu(rt, rs, random(0x1000) as u16),
                    3 => addiu(rt, 0, [2, 8, 0x10, 0x20, 0x100, 0x808][random(6) as usize]),
                    4 => 0x8C00_0000 | rs << 21 | rt << 16, // lw
                    5 => 0xAC00_0000 | rs << 21 | rt << 16, // sw
                    6 if random(4) == 0 => BREAK,
                    7 => 0x0800_0000 | random(64), // j
                    8 => 0x1400_0000 | rs << 21 | rt << 16 | (random(16).wrapping_sub(8) & 0xFFFF),
                    9 if random(4) == 0 => 0x0000_0008 | rs << 21, // jr
                    _ => addiu(rt, rt, 1),
                }
            })
            .collect();
        let mut ticked = Rig::new(&program);
        let mut lagged = ticked.clone();
        let mut lag = Lag::default();
        for step in 0..600 {
            if ticked.rsp.is_halted() && !ticked.rsp.dma.is_busy() {
                lag.sync(&mut lagged);
                ticked.write(4, 1);
                lagged.write(4, 1);
            }
            // Mostly the one cycle a step of the CPU's takes.
            let cycles = 1 + u64::from(random(2) * random(6));
            ticked.step_of_cpu(cycles);
            lag.step(&mut lagged, cycles);
            // The CPU looks at the RSP now and then.
            if random(16) == 0 || step == 599 {
                lag.sync(&mut lagged);
                assert!(
                    lagged.state() == ticked.state(),
                    "case {case}, after step {step}"
                );
            }
        }
        longest = longest.max(lag.longest);
    }
    assert!(longest > 16, "it lags: {longest}");
}

#[test]
fn the_rsp_may_lag_until_the_cycle_that_would_reach_outside() {
    // Six of its own instructions, then MFC0: the seventh is due at the eleventh cycle.
    let mut program = vec![addiu(1, 0, 1); 6];
    program.push(mfc0(2, 4));
    let mut rig = Rig::new(&program);
    assert_eq!(rig.rsp.quiet_cycles(&rig.sp), 11);
}

#[test]
fn an_rsp_halted_interrupting_transferring_or_single_stepping_may_not_lag() {
    let quiet = |change: &dyn Fn(&mut Rig)| {
        let mut rig = Rig::new(&[0; 16]);
        change(&mut rig);
        rig.rsp.quiet_cycles(&rig.sp)
    };
    assert!(quiet(&|_| {}) > 0);
    assert_eq!(quiet(&|r| r.write(4, 2)), 0, "halted");
    assert_eq!(quiet(&|r| r.write(4, 1 << 4)), 0, "interrupt up");
    assert_eq!(quiet(&|r| r.write(2, 7)), 0, "DMA busy");
    assert_eq!(quiet(&|r| r.write(4, 1 << 6)), 0, "single step");
}
