//! *Waiting in idle loops* (nr-99pa.4): how many of a scene's instructions the CPU spends in
//! tight loops that only wait.
//!
//! The loops are seen from outside the CPU, so the timed runs are not touched: [`IdleLoops`] is fed
//! each step's pc, whether its instruction stores to memory, and the pc after it.

use super::Scene;

/// Where a scene's count stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IdleCell {
    Waiting,
    Running {
        second: u64,
        of: u64,
    },
    /// Counted over the scene: instructions in idle loops, all instructions, and frames drawn.
    Counted {
        idle: u64,
        all: u64,
        frames: u64,
    },
    NotRun,
}

/// A scene's row in *Waiting in idle loops*.
#[derive(Debug, Clone, PartialEq)]
pub struct IdleRow {
    pub scene: Scene,
    pub cell: IdleCell,
    /// Why the scene is not counted at all; it then has no running line.
    pub missing: Option<String>,
}

impl IdleRow {
    pub fn new(scene: Scene) -> IdleRow {
        IdleRow {
            scene,
            cell: IdleCell::Waiting,
            missing: None,
        }
    }
}

/// The longest pass, in instructions, of a loop that counts as tight.
pub const TIGHT: u64 = 32;
/// How many of the most recent backward jumps a repeat is looked for among.
const RECENT: usize = 8;

/// Counts the instructions executed inside tight idle loops.
///
/// A loop shows as a backward jump: a step whose next pc is below its own. When a jump repeats
/// one of the last few, the steps since it are one pass of a loop; a pass of at most [`TIGHT`]
/// instructions that stored nothing only waited, and its steps are counted (each step once, so a
/// call's return inside a polling loop and the loop's own branch never count the same steps
/// twice). The first pass through a loop, and the one that falls out of it, are not counted. A
/// loop that stores (a copy, a clear) is work; an interrupt taken during a wait makes that pass
/// long and full of stores, so it is not counted either.
#[derive(Debug, Default, Clone)]
pub struct IdleLoops {
    /// The last backward jumps, (from, to), with the step each was taken at.
    recent: [((u64, u64), u64); RECENT],
    /// Where the next jump goes in `recent`.
    next_slot: usize,
    /// The step of the last store, 0 for none.
    last_store: u64,
    /// The steps up to this one are counted already.
    counted_until: u64,
    idle: u64,
    all: u64,
}

impl IdleLoops {
    /// One step: the pc it ran at, whether that instruction stores to memory, and the pc after it.
    pub fn step(&mut self, pc: u64, store: bool, next: u64) {
        self.all += 1;
        let now = self.all;
        if store {
            self.last_store = now;
        }
        if next >= pc {
            return;
        }
        let jump = (pc, next);
        match self.recent.iter_mut().find(|(j, at)| *j == jump && *at > 0) {
            Some(seen) => {
                let at = seen.1;
                seen.1 = now;
                if now - at <= TIGHT && self.last_store <= at {
                    self.idle += now - at.max(self.counted_until);
                    self.counted_until = now;
                }
            }
            // A new jump takes the oldest slot, even when that one still repeats: a pass of at
            // most TIGHT steps holds far fewer than RECENT distinct backward jumps, so a loop
            // that is waiting keeps its slot.
            None => {
                self.recent[self.next_slot] = (jump, now);
                self.next_slot = (self.next_slot + 1) % RECENT;
            }
        }
    }

    /// The instructions executed inside idle loops.
    pub fn idle(&self) -> u64 {
        self.idle
    }

    /// All the instructions executed.
    pub fn all(&self) -> u64 {
        self.all
    }
}

/// Whether `word` is a store to memory: SB, SH, SWL, SW, SDL, SDR, SWR, SC, SWC1, SCD, SDC1, SD.
pub fn is_store(word: u32) -> bool {
    matches!(word >> 26, 0x28..=0x2E | 0x38 | 0x39 | 0x3C | 0x3D | 0x3F)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `body` (the pcs of one pass, the last one a delay slot) `passes` times, the backward
    /// jump taken from the last pc to the first, then falls out to `body`'s end.
    fn passes(idle: &mut IdleLoops, body: &[(u64, bool)], passes: usize) {
        for pass in 0..passes {
            for (i, &(pc, store)) in body.iter().enumerate() {
                let next = if i + 1 < body.len() {
                    body[i + 1].0
                } else if pass + 1 < passes {
                    body[0].0
                } else {
                    pc + 4
                };
                idle.step(pc, store, next);
            }
        }
    }

    fn straight(idle: &mut IdleLoops, from: u64, steps: u64) {
        for i in 0..steps {
            let pc = from + 4 * i;
            idle.step(pc, false, pc + 4);
        }
    }

    const POLL: [(u64, bool); 3] = [
        (0x8000_1000, false), // lw   t0, 0(a0)
        (0x8000_1004, false), // beq  t0, zero, -2
        (0x8000_1008, false), // nop
    ];

    #[test]
    fn a_tight_loop_counts_from_its_second_pass() {
        let mut idle = IdleLoops::default();
        straight(&mut idle, 0x8000_0f00, 10);
        passes(&mut idle, &POLL, 5);
        straight(&mut idle, 0x8000_100c, 10);
        assert_eq!(idle.all(), 10 + 15 + 10);
        // Four backward jumps: the first ends the first pass, the three after it repeat it, and
        // the fifth pass falls out of the loop without one.
        assert_eq!(idle.idle(), 3 * 3);
    }

    #[test]
    fn a_loop_that_stores_is_not_waiting() {
        let mut idle = IdleLoops::default();
        let clear = [
            (0x8000_1000, true),
            (0x8000_1004, false),
            (0x8000_1008, false),
        ];
        passes(&mut idle, &clear, 100);
        assert_eq!(idle.idle(), 0);
        assert_eq!(idle.all(), 300);
    }

    #[test]
    fn a_loop_longer_than_32_instructions_is_not_tight() {
        let long: Vec<(u64, bool)> = (0..33).map(|i| (0x8000_2000 + 4 * i, false)).collect();
        let mut idle = IdleLoops::default();
        passes(&mut idle, &long, 10);
        assert_eq!(idle.idle(), 0);
        let tight: Vec<(u64, bool)> = (0..32).map(|i| (0x8000_2000 + 4 * i, false)).collect();
        let mut idle = IdleLoops::default();
        passes(&mut idle, &tight, 10);
        assert_eq!(idle.idle(), 8 * 32);
    }

    #[test]
    fn a_call_inside_a_polling_loop_counts_each_step_once() {
        // loop: jal get (with its delay slot), then a branch back; `get` lives above the loop, so
        // its return is a backward jump of its own each pass.
        let pass: [(u64, u64); 6] = [
            (0x8000_1000, 0x8000_1004), // jal get
            (0x8000_1004, 0x8000_3000), // nop (delay slot)
            (0x8000_3000, 0x8000_3004), // jr ra
            (0x8000_3004, 0x8000_1008), // lw v0, flag (delay slot): back to the loop
            (0x8000_1008, 0x8000_100c), // beq v0, zero, loop
            (0x8000_100c, 0x8000_1000), // nop (delay slot): back to the top
        ];
        let mut idle = IdleLoops::default();
        for _ in 0..10 {
            for &(pc, next) in &pass {
                idle.step(pc, false, next);
            }
        }
        assert_eq!(idle.all(), 60);
        // Both jumps repeat from the second pass on; the steps between are counted once.
        assert!(idle.idle() <= 60 - 4, "{}", idle.idle());
        assert!(idle.idle() >= 9 * 6 - 4, "{}", idle.idle());
    }

    #[test]
    fn an_interrupt_in_the_middle_of_a_wait_is_not_waiting() {
        let mut idle = IdleLoops::default();
        // Two passes: the loop's jump is taken once and repeated once.
        for _ in 0..2 {
            idle.step(0x8000_1000, false, 0x8000_1004);
            idle.step(0x8000_1004, false, 0x8000_1008);
            idle.step(0x8000_1008, false, 0x8000_1000);
        }
        let before = idle.idle();
        assert_eq!(before, 3);
        // The next pass is interrupted: to the vector, a short handler that saves registers, and
        // back. The pass is 26 steps, under the length limit, so only its stores keep it out.
        idle.step(0x8000_1000, false, 0x8000_0180);
        for i in 0..20 {
            let pc = 0x8000_0180 + 4 * i;
            idle.step(pc, true, pc + 4);
        }
        idle.step(0x8000_01d0, false, 0x8000_1004);
        idle.step(0x8000_1004, false, 0x8000_1008);
        idle.step(0x8000_1008, false, 0x8000_1000);
        assert_eq!(idle.idle(), before);
    }

    #[test]
    fn straight_line_code_counts_nothing() {
        let mut idle = IdleLoops::default();
        straight(&mut idle, 0x8000_0000, 1000);
        assert_eq!((idle.idle(), idle.all()), (0, 1000));
    }

    #[test]
    fn stores_are_known_by_their_opcode() {
        let op = |code: u32| code << 26;
        for code in [
            0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x38, 0x39, 0x3C, 0x3D, 0x3F,
        ] {
            assert!(is_store(op(code) | 0x1234), "{code:#x}");
        }
        for code in [0x00, 0x04, 0x20, 0x23, 0x2F, 0x31, 0x35, 0x37] {
            assert!(!is_store(op(code)), "{code:#x}");
        }
    }
}
