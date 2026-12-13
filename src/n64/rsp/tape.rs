//! The RSP's tasks, recorded while a game plays and replayed with the RSP alone (nr-99pa.3).
//!
//! A task runs from the CPU clearing the RSP's halt to the RSP halting. While recording, the RSP
//! keeps what it needs to run the task again on its own: its state and DMEM+IMEM at the start,
//! every value it read from outside itself (MFC0 of the SP and DP registers, which depend on the
//! CPU, the RDP and the DMA engine's timing), every DMA copy into DMEM/IMEM with the step it came
//! before, and how it ended. Replaying feeds the recorded reads back and lays each copy down
//! before its step, so the task runs exactly as it did, with nothing but the RSP: no RDP command
//! is run and no DMA is programmed. [`super::replay`] runs them.
//!
//! A scene runs thousands of tasks that poll and copy the same things over and over, so the
//! recording is kept small: what only a replay's check needs (the MTC0s, the copies out of
//! DMEM/IMEM, the end of DMEM/IMEM) is kept as a hash, the reads as runs of one value, and the
//! bytes copied in and DMEM/IMEM at each start (in 256-byte pages) once each, in a pool of blobs.

use super::Rsp;
use super::dma::Transfer;
use super::vector::Vu;
use std::collections::HashMap;

/// DMEM/IMEM at a task's start is kept in pages of this many bytes.
pub const PAGE: usize = 256;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01B3;

/// FNV-1a, 64-bit.
pub(super) fn hash(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(FNV_OFFSET, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(FNV_PRIME)
    })
}

/// Adds an MTC0 to the hash of the ones before it.
pub(super) fn hash_write(h: u64, reg: u32, value: u32) -> u64 {
    (h ^ (u64::from(reg) << 32 | u64::from(value))).wrapping_mul(FNV_PRIME)
}

/// What a DMA copy carried.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Data {
    /// Into DMEM/IMEM: the blob holding the bytes, as they lay there right after the copy.
    In(u32),
    /// Out of DMEM/IMEM, which a replay only checks: how many bytes, and their hash.
    Out { len: u32, hash: u64 },
}

/// A DMA copy made during a task.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Copy {
    /// How many of the task's steps had run when it was made.
    pub before_step: u64,
    /// Bit 12 selects IMEM, bits 11..0 the first address; the copy wraps inside its bank.
    pub spaddr: u32,
    pub data: Data,
}

/// How a task ended, which a replay must match exactly.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct End {
    pub gpr: [u32; 32],
    pub pc: u32,
    pub vu: Vu,
    /// DMEM then IMEM.
    pub sp_hash: u64,
    /// Every MTC0, in order.
    pub writes_hash: u64,
}

/// One recorded task.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Task {
    /// The RSP as the halt was cleared.
    pub start: Rsp,
    /// DMEM then IMEM as the halt was cleared: the blob of each page.
    pub sp: Vec<u32>,
    /// What the MFC0s read, in order, as runs: a value and how many reads in a row read it.
    pub reads: Vec<(u32, u32)>,
    pub copies: Vec<Copy>,
    /// Instructions run.
    pub steps: u64,
    pub end: End,
}

/// The tasks of a stretch of play, and the blobs they share.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Recording {
    pub blobs: Vec<Vec<u8>>,
    pub tasks: Vec<Task>,
}

/// Keeps each distinct blob once.
#[derive(Debug, Clone, Default)]
struct Pool {
    blobs: Vec<Vec<u8>>,
    by_hash: HashMap<u64, Vec<u32>>,
}

impl Pool {
    fn add(&mut self, bytes: Vec<u8>) -> u32 {
        let same = self.by_hash.entry(hash(bytes.iter().copied())).or_default();
        if let Some(&found) = same.iter().find(|&&i| self.blobs[i as usize] == bytes) {
            return found;
        }
        let index = self.blobs.len() as u32;
        self.blobs.push(bytes);
        same.push(index);
        index
    }
}

/// What the RSP does with its outside accesses besides running.
#[derive(Debug, Clone)]
pub(super) enum Probe {
    Recording(Recorder),
    Replaying(Cursor),
}

#[derive(Debug, Clone, Default)]
pub(super) struct Recorder {
    pool: Pool,
    open: Option<Box<Task>>,
    done: Vec<Task>,
}

/// A replay's place in its task's recorded reads, and the hash of its writes so far.
#[derive(Debug, Clone)]
pub(super) struct Cursor {
    reads: Vec<(u32, u32)>,
    run: usize,
    /// Reads made of the current run.
    used: u32,
    writes_hash: u64,
    /// A read past the recorded ones.
    diverged: bool,
}

impl Cursor {
    /// A cursor over a task's reads, which it holds until [`Rsp::end_replay`] gives them back.
    pub(super) fn new(reads: Vec<(u32, u32)>) -> Cursor {
        Cursor {
            reads,
            run: 0,
            used: 0,
            writes_hash: FNV_OFFSET,
            diverged: false,
        }
    }

    fn next_read(&mut self) -> Option<u32> {
        let &(value, times) = self.reads.get(self.run)?;
        self.used += 1;
        if self.used == times {
            self.run += 1;
            self.used = 0;
        }
        Some(value)
    }

    /// Every recorded read was made, and no more.
    fn matched(&self) -> bool {
        !self.diverged && self.run == self.reads.len()
    }
}

/// The bytes a transfer covers in DMEM/IMEM, in transfer order.
fn covered(spaddr: u32, len: usize, sp: &[u8]) -> impl Iterator<Item = u8> + '_ {
    let bank = (spaddr & 0x1000) as usize;
    let first = (spaddr & 0xFFF) as usize;
    (0..len).map(move |i| sp[bank + ((first + i) & 0xFFF)])
}

/// Writes a copy's bytes back where they were, wrapping inside the bank.
pub(super) fn lay_down(spaddr: u32, bytes: &[u8], sp: &mut [u8]) {
    let bank = (spaddr & 0x1000) as usize;
    let first = (spaddr & 0xFFF) as usize;
    for (i, &b) in bytes.iter().enumerate() {
        sp[bank + ((first + i) & 0xFFF)] = b;
    }
}

/// Whether DMEM/IMEM still hold what a copy out of them carried.
pub(super) fn still_holds(spaddr: u32, len: u32, expected: u64, sp: &[u8]) -> bool {
    hash(covered(spaddr, len as usize, sp)) == expected
}

impl Rsp {
    /// Starts recording every task the RSP runs from now on.
    pub fn record_tasks(&mut self) {
        self.probe = Some(Box::new(Probe::Recording(Recorder::default())));
        self.recording = true;
    }

    /// Stops recording and hands over the tasks that ended; a task still running is dropped.
    pub fn take_recording(&mut self) -> Recording {
        self.recording = false;
        match self.probe.take().map(|probe| *probe) {
            Some(Probe::Recording(r)) => Recording {
                blobs: r.pool.blobs,
                tasks: r.done,
            },
            other => {
                self.probe = other.map(Box::new);
                Recording::default()
            }
        }
    }

    /// The RSP's state with no probe, as a task's start keeps it.
    fn bare(&mut self) -> Rsp {
        let probe = self.probe.take();
        let mut copy = self.clone();
        copy.code = Default::default();
        copy.recording = false;
        self.probe = probe;
        copy
    }

    pub(super) fn end(&self, sp: &[u8], writes_hash: u64) -> End {
        End {
            gpr: self.gpr,
            pc: self.pc,
            vu: self.vu.clone(),
            sp_hash: hash(sp.iter().copied()),
            writes_hash,
        }
    }

    /// A CPU write changed the halt: a task opens or closes.
    #[cold]
    pub(super) fn probe_halt_changed(&mut self, sp: &[u8]) {
        let start = (!self.halted).then(|| self.bare());
        if self.halted {
            self.close_task(sp);
        }
        if let Some(start) = start
            && let Some(Probe::Recording(r)) = self.probe.as_deref_mut()
        {
            let pages = sp.chunks(PAGE).map(|p| r.pool.add(p.to_vec())).collect();
            r.open = Some(Box::new(Task {
                start,
                sp: pages,
                reads: Vec::new(),
                copies: Vec::new(),
                steps: 0,
                end: End {
                    gpr: [0; 32],
                    pc: 0,
                    vu: Vu::new(),
                    sp_hash: 0,
                    writes_hash: FNV_OFFSET,
                },
            }));
        }
    }

    fn close_task(&mut self, sp: &[u8]) {
        let Some(Probe::Recording(r)) = self.probe.as_deref_mut() else {
            return;
        };
        let Some(mut task) = r.open.take() else {
            return;
        };
        let writes_hash = task.end.writes_hash;
        task.end = self.end(sp, writes_hash);
        if let Some(Probe::Recording(r)) = self.probe.as_deref_mut() {
            r.done.push(*task);
        }
    }

    /// After each step: count it, and close the task if the RSP halted itself.
    #[cold]
    pub(super) fn probe_stepped(&mut self, sp: &[u8]) {
        if let Some(Probe::Recording(r)) = self.probe.as_deref_mut()
            && let Some(task) = r.open.as_mut()
        {
            task.steps += 1;
            if self.halted {
                self.close_task(sp);
            }
        }
    }

    /// An MFC0 of register `reg`: recorded, or, replaying, the recorded value with no side
    /// effect.
    #[cold]
    pub(super) fn probe_mfc0(&mut self, reg: u32, env: &mut super::Env) -> u32 {
        if let Some(Probe::Replaying(c)) = self.probe.as_deref_mut() {
            let value = c.next_read();
            c.diverged |= value.is_none();
            return value.unwrap_or(0);
        }
        let value = self.mfc0(reg, env);
        if let Some(Probe::Recording(r)) = self.probe.as_deref_mut()
            && let Some(task) = r.open.as_mut()
        {
            match task.reads.last_mut() {
                Some((last, times)) if *last == value => *times += 1,
                _ => task.reads.push((value, 1)),
            }
        }
        value
    }

    /// An MTC0: recorded (and made), or, replaying, hashed like the recorded ones and made only
    /// when it is to SP_STATUS. True when the replay took it.
    #[cold]
    pub(super) fn probe_mtc0(&mut self, reg: u32, value: u32) -> bool {
        match self.probe.as_deref_mut() {
            Some(Probe::Replaying(c)) => {
                c.writes_hash = hash_write(c.writes_hash, reg, value);
                if reg == 4 {
                    self.write_status(value);
                }
                true
            }
            Some(Probe::Recording(r)) => {
                if let Some(task) = r.open.as_mut() {
                    task.end.writes_hash = hash_write(task.end.writes_hash, reg, value);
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
            let spaddr = t.spaddr & 0x1FF8;
            let len = t.total_bytes();
            let bytes = covered(spaddr, len as usize, sp);
            let data = if t.to_sp {
                Data::In(r.pool.add(bytes.collect()))
            } else {
                Data::Out {
                    len,
                    hash: hash(bytes),
                }
            };
            task.copies.push(Copy {
                before_step: task.steps,
                spaddr,
                data,
            });
        }
    }

    /// Ends a replay, handing back the reads its cursor held.
    pub(super) fn end_replay(&mut self) -> Vec<(u32, u32)> {
        match self.probe.take().map(|probe| *probe) {
            Some(Probe::Replaying(c)) => c.reads,
            _ => Vec::new(),
        }
    }

    /// Whether a replay's reads matched the recording; the hash of its writes.
    pub(super) fn replay_matched(&self) -> Option<u64> {
        match self.probe.as_deref() {
            Some(Probe::Replaying(c)) if c.matched() => Some(c.writes_hash),
            _ => None,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::Env;
    use super::*;
    use crate::n64::rdp::Rdp;
    use crate::n64::rdram::Rdram;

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
        pub rdram: Rdram,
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
                rdram: Rdram::from((0..=255u8).cycle().take(0x1000).collect::<Vec<u8>>()),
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
        let recording = rig.rsp.take_recording();
        assert_eq!(recording.tasks.len(), 1);
        let task = &recording.tasks[0];
        let page = |n: usize| &recording.blobs[task.sp[n] as usize];
        assert_eq!(task.sp.len(), 0x2000 / PAGE);
        assert_eq!(page(1)[0], 0xEE, "DMEM as the task started");
        assert_eq!(page(16)[..4], dma_program()[0].to_be_bytes(), "IMEM");
        assert!(!task.start.is_halted());
        assert_eq!(task.reads, [(0, 1)], "SP_STATUS: running, nothing set");
        let writes = [(0, 0x100), (1, 0x200), (2, 7)]
            .into_iter()
            .fold(FNV_OFFSET, |h, (r, v)| hash_write(h, r, v));
        assert_eq!(task.end.writes_hash, writes);
        let [copy] = &task.copies[..] else {
            panic!("one copy: {:?}", task.copies)
        };
        assert_eq!((copy.before_step, copy.spaddr), (6, 0x100));
        let Data::In(blob) = copy.data else {
            panic!("a copy in")
        };
        assert_eq!(recording.blobs[blob as usize], rig.rdram.be(0x200..0x208));
        assert_eq!(task.steps, 9);
        assert_eq!(task.end.gpr[5], 0x0001_0203);
        assert_eq!(task.end.pc, 9 * 4);
        assert_eq!(task.end.sp_hash, hash(rig.sp.iter().copied()));
        assert!(
            rig.rsp.take_recording().tasks.is_empty(),
            "recording stopped"
        );
    }

    #[test]
    fn the_same_bytes_are_kept_once() {
        let mut rig = Rig::new(&dma_program());
        rig.rsp.record_tasks();
        rig.run_task();
        rig.run_task();
        let recording = rig.rsp.take_recording();
        assert_eq!(recording.tasks.len(), 2);
        // The second task starts from what the first left: only the DMA's page differs.
        let shared = (0..recording.tasks[0].sp.len())
            .filter(|&n| recording.tasks[0].sp[n] == recording.tasks[1].sp[n])
            .count();
        assert_eq!(shared, 0x2000 / PAGE - 1);
        assert_eq!(recording.tasks[0].copies, recording.tasks[1].copies);
    }

    #[test]
    fn a_copy_queued_behind_another_is_recorded_at_the_step_it_started() {
        // Two SP_DMA_RDLEN writes back to back: the second waits for the first, and starts from
        // the DMA engine's tick, between steps. Then a wait, then a load of what it brought.
        let mut program = vec![
            addiu(1, 0, 0x100),
            mtc0(1, 0),
            addiu(1, 0, 0x200),
            mtc0(1, 1),
            addiu(2, 0, 7),
            mtc0(2, 2),
            addiu(1, 0, 0x300),
            mtc0(1, 0),
            addiu(1, 0, 0x208),
            mtc0(1, 1),
            mtc0(2, 2),
        ];
        program.extend([0; 40]);
        program.extend([0x8C05_0300, BREAK]); // lw r5, 0x300(r0)
        let mut rig = Rig::new(&program);
        rig.rsp.record_tasks();
        rig.rsp.set_pc(0);
        rig.cpu_write(4, 1);
        for _ in 0..200 {
            rig.tick(3);
        }
        let recording = rig.rsp.take_recording();
        let task = &recording.tasks[0];
        let [first, second] = &task.copies[..] else {
            panic!("two copies: {:?}", task.copies)
        };
        assert_eq!(first.before_step, 5);
        assert_eq!(second.spaddr, 0x300);
        assert!(
            (11..51).contains(&second.before_step),
            "after its write, before the load: {}",
            second.before_step
        );
        assert_eq!(task.end.gpr[5], 0x0809_0A0B);
        let mut replay = super::super::replay::Replay::new(recording);
        let mut t = 0.0;
        let matched = replay.time_tasks(0, 1, &mut || {
            t += 1.0;
            t
        });
        assert!(matched.is_ok());
    }

    #[test]
    fn repeated_reads_are_kept_as_runs() {
        // mfc0 r1,c6 (DMA busy) three times, then c4.
        let program = [mfc0(1, 6), mfc0(1, 6), mfc0(1, 6), mfc0(1, 4), BREAK];
        let mut rig = Rig::new(&program);
        rig.rsp.record_tasks();
        rig.run_task();
        assert_eq!(rig.rsp.take_recording().tasks[0].reads, [(0, 4)]);
    }

    #[test]
    fn a_copy_out_of_dmem_is_kept_as_a_hash() {
        // SP_DMA_WRLEN: 8 bytes of DMEM 0 out to RDRAM 0.
        let program = [mtc0(0, 0), mtc0(0, 1), addiu(1, 0, 7), mtc0(1, 3), BREAK];
        let mut rig = Rig::new(&program);
        rig.sp[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        rig.rsp.record_tasks();
        rig.run_task();
        let copies = &rig.rsp.take_recording().tasks[0].copies;
        assert_eq!(
            copies[0].data,
            Data::Out {
                len: 8,
                hash: hash([1, 2, 3, 4, 5, 6, 7, 8])
            }
        );
    }

    #[test]
    fn a_tasks_start_carries_no_decoded_imem() {
        let mut rig = Rig::new(&[BREAK]);
        rig.rsp.record_tasks();
        rig.run_task();
        rig.cpu_write(4, 1 << 2); // CLR_BROKE
        rig.run_task();
        let recording = rig.rsp.take_recording();
        assert!(recording.tasks[1].start.code.is_untouched());
        let bytes = crate::n64::rsp::replay::Replay::to_bytes(&recording);
        let read: Recording = postcard::from_bytes(&bytes).unwrap();
        assert!(read.tasks[1].start.code.is_untouched());
    }

    #[test]
    fn a_task_the_cpu_halts_ends_there() {
        // An endless loop: j 0 ; nop.
        let mut rig = Rig::new(&[0x0800_0000, 0]);
        rig.rsp.record_tasks();
        rig.run_task();
        rig.cpu_write(4, 2); // SET_HALT
        let recording = rig.rsp.take_recording();
        assert_eq!(recording.tasks.len(), 1);
        assert!(recording.tasks[0].steps > 0);
    }

    #[test]
    fn a_task_still_running_when_the_recording_is_taken_is_dropped() {
        let mut rig = Rig::new(&[0x0800_0000, 0]);
        rig.rsp.record_tasks();
        rig.run_task();
        assert!(rig.rsp.take_recording().tasks.is_empty());
    }

    #[test]
    fn nothing_is_recorded_unless_asked() {
        let mut rig = Rig::new(&dma_program());
        rig.run_task();
        assert!(rig.rsp.take_recording().tasks.is_empty());
    }
}
