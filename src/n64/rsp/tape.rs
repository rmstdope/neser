//! The RSP's tasks, recorded while a game plays and replayed with the RSP alone (nr-99pa.3).
//!
//! A task runs from the CPU clearing the RSP's halt to the RSP halting. While recording, the RSP
//! keeps what it needs to run the task again on its own: its state and DMEM+IMEM at the start,
//! every value it read from outside itself (MFC0 of the SP and DP registers, which depend on the
//! CPU, the RDP and the DMA engine's timing), every MTC0 it made, every DMA copy into or out of
//! DMEM/IMEM with the step it came before, and how it ended. Replaying feeds the recorded reads
//! back and lays each copy down before its step, so the task runs exactly as it did, with nothing
//! but the RSP: no RDP command is run and no DMA is programmed. [`super::replay`] runs them.

use super::Rsp;
use super::dma::Transfer;
use super::vector::Vu;

/// A DMA copy made during a task.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Copy {
    /// How many of the task's steps had run when it was made.
    pub before_step: u64,
    /// Bit 12 selects IMEM, bits 11..0 the first address; the copy wraps inside its bank.
    pub spaddr: u32,
    /// Into DMEM/IMEM (from RDRAM) rather than out of it.
    pub to_sp: bool,
    /// The bytes as they lay in DMEM/IMEM right after the copy.
    pub bytes: Vec<u8>,
}

/// How a task ended, which a replay must match exactly.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct End {
    pub gpr: [u32; 32],
    pub pc: u32,
    pub vu: Vu,
    /// FNV-1a of DMEM then IMEM.
    pub sp_hash: u64,
}

/// One recorded task.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Task {
    /// The RSP as the halt was cleared.
    pub start: Rsp,
    /// DMEM then IMEM, as the halt was cleared.
    pub sp: Vec<u8>,
    /// What each MFC0 read, in order.
    pub reads: Vec<u32>,
    /// Each MTC0: the register and the value.
    pub writes: Vec<(u8, u32)>,
    pub copies: Vec<Copy>,
    /// Instructions run.
    pub steps: u64,
    pub end: End,
}

/// What the RSP does with its outside accesses besides running.
#[derive(Debug, Clone)]
pub(super) enum Probe {
    Recording(Recorder),
    Replaying(Cursor),
}

#[derive(Debug, Clone, Default)]
pub(super) struct Recorder {
    open: Option<Box<Task>>,
    done: Vec<Task>,
}

/// A replay's place in its task's recorded reads and writes.
#[derive(Debug, Clone)]
pub(super) struct Cursor {
    reads: Vec<u32>,
    next_read: usize,
    writes: Vec<(u8, u32)>,
    next_write: usize,
    /// A read past the recorded ones, or a write unlike the recorded one.
    diverged: bool,
}

impl Cursor {
    pub(super) fn new(task: &Task) -> Cursor {
        Cursor {
            reads: task.reads.clone(),
            next_read: 0,
            writes: task.writes.clone(),
            next_write: 0,
            diverged: false,
        }
    }

    /// Every recorded read and write was made, and nothing else.
    pub(super) fn matched(&self) -> bool {
        !self.diverged && self.next_read == self.reads.len() && self.next_write == self.writes.len()
    }
}

/// FNV-1a, 64-bit.
pub(super) fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

/// The bytes a transfer covers in DMEM/IMEM, in transfer order.
fn covered(t: &Transfer, sp: &[u8]) -> Vec<u8> {
    let bank = (t.spaddr & 0x1000) as usize;
    let first = (t.spaddr & 0xFF8) as usize;
    (0..t.total_bytes() as usize)
        .map(|i| sp[bank + ((first + i) & 0xFFF)])
        .collect()
}

/// Writes a copy's bytes back where they were, wrapping inside the bank.
pub(super) fn lay_down(copy: &Copy, sp: &mut [u8]) {
    let bank = (copy.spaddr & 0x1000) as usize;
    let first = (copy.spaddr & 0xFFF) as usize;
    for (i, &b) in copy.bytes.iter().enumerate() {
        sp[bank + ((first + i) & 0xFFF)] = b;
    }
}

/// Whether DMEM/IMEM still hold what a copy out of them carried.
pub(super) fn still_holds(copy: &Copy, sp: &[u8]) -> bool {
    let bank = (copy.spaddr & 0x1000) as usize;
    let first = (copy.spaddr & 0xFFF) as usize;
    copy.bytes
        .iter()
        .enumerate()
        .all(|(i, &b)| sp[bank + ((first + i) & 0xFFF)] == b)
}

impl Rsp {
    /// Starts recording every task the RSP runs from now on.
    pub fn record_tasks(&mut self) {
        self.probe = Some(Box::new(Probe::Recording(Recorder::default())));
    }

    /// The tasks that ended since recording started (or since the last call); a task still
    /// running is kept for the next.
    pub fn take_tasks(&mut self) -> Vec<Task> {
        match self.probe.as_deref_mut() {
            Some(Probe::Recording(r)) => std::mem::take(&mut r.done),
            _ => Vec::new(),
        }
    }

    /// The RSP's state with no probe, as a task's start keeps it.
    fn bare(&mut self) -> Rsp {
        let probe = self.probe.take();
        let copy = self.clone();
        self.probe = probe;
        copy
    }

    /// A CPU write changed the halt: a task opens or closes.
    #[cold]
    pub(super) fn probe_halt_changed(&mut self, sp: &[u8]) {
        let halted = self.halted;
        let start = (!halted).then(|| self.bare());
        let end = halted.then(|| self.end(sp));
        if let Some(Probe::Recording(r)) = self.probe.as_deref_mut() {
            if let Some(end) = end
                && let Some(mut task) = r.open.take()
            {
                task.end = end;
                r.done.push(*task);
            }
            if let Some(start) = start {
                let end = End {
                    gpr: [0; 32],
                    pc: 0,
                    vu: Vu::new(),
                    sp_hash: 0,
                };
                r.open = Some(Box::new(Task {
                    start,
                    sp: sp.to_vec(),
                    reads: Vec::new(),
                    writes: Vec::new(),
                    copies: Vec::new(),
                    steps: 0,
                    end,
                }));
            }
        }
    }

    pub(super) fn end(&self, sp: &[u8]) -> End {
        End {
            gpr: self.gpr,
            pc: self.pc,
            vu: self.vu.clone(),
            sp_hash: hash(sp),
        }
    }

    /// After each step: count it, and close the task if the RSP halted itself.
    #[cold]
    pub(super) fn probe_stepped(&mut self, sp: &[u8]) {
        let end = self.halted.then(|| self.end(sp));
        if let Some(Probe::Recording(r)) = self.probe.as_deref_mut()
            && let Some(task) = r.open.as_mut()
        {
            task.steps += 1;
            if let Some(end) = end {
                let mut task = r.open.take().unwrap();
                task.end = end;
                r.done.push(*task);
            }
        }
    }

    /// An MFC0 of register `reg`: recorded, or, replaying, the recorded value with no side
    /// effect.
    #[cold]
    pub(super) fn probe_mfc0(&mut self, reg: u32, env: &mut super::Env) -> u32 {
        if let Some(Probe::Replaying(c)) = self.probe.as_deref_mut() {
            let value = c.reads.get(c.next_read).copied();
            c.next_read += 1;
            c.diverged |= value.is_none();
            return value.unwrap_or(0);
        }
        let value = self.mfc0(reg, env);
        if let Some(Probe::Recording(r)) = self.probe.as_deref_mut()
            && let Some(task) = r.open.as_mut()
        {
            task.reads.push(value);
        }
        value
    }

    /// An MTC0: recorded (and made), or, replaying, compared with the recorded one and made only
    /// when it is to SP_STATUS. True when the replay took it.
    #[cold]
    pub(super) fn probe_mtc0(&mut self, reg: u32, value: u32) -> bool {
        match self.probe.as_deref_mut() {
            Some(Probe::Replaying(c)) => {
                c.diverged |= c.writes.get(c.next_write) != Some(&(reg as u8, value));
                c.next_write += 1;
                if reg == 4 {
                    self.write_status(value);
                }
                true
            }
            Some(Probe::Recording(r)) => {
                if let Some(task) = r.open.as_mut() {
                    task.writes.push((reg as u8, value));
                }
                false
            }
            None => false,
        }
    }

    /// A DMA transfer was made.
    #[cold]
    pub(super) fn probe_copied(&mut self, t: &Transfer, sp: &[u8]) {
        if let Some(Probe::Recording(r)) = self.probe.as_deref_mut()
            && let Some(task) = r.open.as_mut()
        {
            task.copies.push(Copy {
                before_step: task.steps,
                spaddr: t.spaddr & 0x1FF8,
                to_sp: t.to_sp,
                bytes: covered(t, sp),
            });
        }
    }

    /// Whether a replay's reads and writes matched the recording.
    pub(super) fn replay_matched(&self) -> bool {
        match self.probe.as_deref() {
            Some(Probe::Replaying(c)) => c.matched(),
            _ => false,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::Env;
    use super::*;
    use crate::n64::rdp::Rdp;

    pub(crate) const BREAK: u32 = 0x0000_000D;
    pub(crate) fn addiu(rt: u32, rs: u32, imm: u16) -> u32 {
        0x2400_0000 | rs << 21 | rt << 16 | imm as u32
    }
    pub(crate) fn mfc0(rt: u32, rd: u32) -> u32 {
        0x4000_0000 | rt << 16 | rd << 11
    }
    pub(crate) fn mtc0(rt: u32, rd: u32) -> u32 {
        0x4080_0000 | rt << 16 | rd << 11
    }

    pub(crate) struct Rig {
        pub rsp: Rsp,
        pub sp: Vec<u8>,
        pub rdram: Vec<u8>,
        pub dp: Rdp,
    }

    impl Rig {
        pub fn new(program: &[u32]) -> Rig {
            let mut sp = vec![0; 0x2000];
            for (i, w) in program.iter().enumerate() {
                sp[0x1000 + 4 * i..0x1004 + 4 * i].copy_from_slice(&w.to_be_bytes());
            }
            Rig {
                rsp: Rsp::new(),
                sp,
                rdram: (0..=255u8).cycle().take(0x1000).collect(),
                dp: Rdp::new(),
            }
        }

        /// A CPU write to an SP register.
        pub fn cpu_write(&mut self, reg: u32, v: u32) {
            let mut env = Env {
                sp: &mut self.sp,
                rdram: &mut self.rdram,
                dp: &mut self.dp,
                dp_synced: false,
            };
            self.rsp.write_reg(reg, v, &mut env);
        }

        pub fn tick(&mut self, cycles: u64) {
            let mut env = Env {
                sp: &mut self.sp,
                rdram: &mut self.rdram,
                dp: &mut self.dp,
                dp_synced: false,
            };
            self.rsp.tick(cycles, &mut env);
        }

        /// Runs the program from PC 0 as a task: the CPU clears the halt, the RSP runs.
        pub fn run_task(&mut self) {
            self.rsp.set_pc(0);
            self.cpu_write(4, 1);
            self.tick(1000);
        }
    }

    /// Reads SP_STATUS, DMAs 8 bytes from RDRAM 0x200 to DMEM 0x100, loads them, and breaks.
    pub(crate) fn dma_program() -> Vec<u32> {
        vec![
            mfc0(1, 4),
            addiu(2, 0, 0x100),
            mtc0(2, 0),
            addiu(3, 0, 0x200),
            mtc0(3, 1),
            addiu(4, 0, 7),
            mtc0(4, 2),
            0x8C05_0100, // lw r5, 0x100(r0)
            BREAK,
        ]
    }

    #[test]
    fn a_task_is_recorded_from_the_halt_cleared_to_its_break() {
        let mut rig = Rig::new(&dma_program());
        rig.sp[0x100] = 0xEE;
        rig.rsp.record_tasks();
        rig.run_task();
        let tasks = rig.rsp.take_tasks();
        assert_eq!(tasks.len(), 1);
        let task = &tasks[0];
        assert_eq!(task.sp[0x100], 0xEE, "DMEM as the task started");
        assert!(!task.start.is_halted());
        assert_eq!(task.reads, [0], "SP_STATUS: running, nothing set");
        assert_eq!(task.writes, [(0, 0x100), (1, 0x200), (2, 7)]);
        assert_eq!(
            task.copies,
            [Copy {
                before_step: 6,
                spaddr: 0x100,
                to_sp: true,
                bytes: rig.rdram[0x200..0x208].to_vec(),
            }]
        );
        assert_eq!(task.steps, 9);
        assert_eq!(task.end.gpr[5], 0x0001_0203);
        assert_eq!(task.end.pc, 9 * 4);
        assert_eq!(task.end.sp_hash, hash(&rig.sp));
        assert!(rig.rsp.take_tasks().is_empty(), "taken once");
    }

    #[test]
    fn a_task_the_cpu_halts_ends_there() {
        // An endless loop: j 0 ; nop.
        let mut rig = Rig::new(&[0x0800_0000, 0]);
        rig.rsp.record_tasks();
        rig.run_task();
        assert!(rig.rsp.take_tasks().is_empty(), "still running");
        rig.cpu_write(4, 2); // SET_HALT
        let tasks = rig.rsp.take_tasks();
        assert_eq!(tasks.len(), 1);
        assert!(tasks[0].steps > 0);
    }

    #[test]
    fn nothing_is_recorded_unless_asked() {
        let mut rig = Rig::new(&dma_program());
        rig.run_task();
        assert!(rig.rsp.take_tasks().is_empty());
    }
}
