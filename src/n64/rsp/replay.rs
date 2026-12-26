//! Recorded RSP tasks ([`super::tape`]) replayed with the RSP alone and timed (nr-99pa.3), so
//! the RSP's speed can be measured on its own, natively and in the browser, per vector
//! instruction.
//!
//! Nothing here reads a clock: whoever replays passes its own (`Instant` natively,
//! `performance.now()` in the browser) as `now`, in seconds, so both places share one formula.

use super::tape::{Cursor, Data, PAGE, Probe, Recording, lay_down, still_holds};
use super::vector::Vu;
use super::{Env, Rsp};
use crate::n64::rdp::Rdp;
use crate::n64::rdram::Rdram;

/// The vector unit's instructions (COP2 computational ops), by their function field.
pub const VECTOR_NAMES: [&str; 64] = [
    "VMULF", "VMULU", "VRNDP", "VMULQ", "VMUDL", "VMUDM", "VMUDN", "VMUDH", // 0x00
    "VMACF", "VMACU", "VRNDN", "VMACQ", "VMADL", "VMADM", "VMADN", "VMADH", // 0x08
    "VADD", "VSUB", "VSUT", "VABS", "VADDC", "VSUBC", "VADDB", "VSUBB", // 0x10
    "VACCB", "VSUCB", "VSAD", "VSAC", "VSUM", "VSAR", "VACC", "VSUC", // 0x18
    "VLT", "VEQ", "VNE", "VGE", "VCL", "VCH", "VCR", "VMRG", // 0x20
    "VAND", "VNAND", "VOR", "VNOR", "VXOR", "VNXOR", "V056", "V057", // 0x28
    "VRCP", "VRCPL", "VRCPH", "VMOV", "VRSQ", "VRSQL", "VRSQH", "VNOP", // 0x30
    "VEXTT", "VEXTQ", "VEXTN", "V073", "VINST", "VINSQ", "VINSN", "VNULL", // 0x38
];

/// How many samples of real operands each vector instruction keeps for its timing.
const SAMPLES: usize = 16;
/// The shortest stretch a vector instruction's timing may take, in seconds: well above the
/// browser's clock resolution.
const MIN_TIMED: f64 = 0.005;
/// Timings are taken this many times and the fastest kept.
const TIMINGS: usize = 3;

/// A vector instruction the replayed tasks ran.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorTime {
    pub name: &'static str,
    /// How many times the tasks ran it.
    pub count: u64,
    /// Host seconds one run takes.
    pub each: f64,
}

impl Recording {
    /// A recording as [`Replay::to_bytes`] wrote it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Recording, String> {
        postcard::from_bytes(bytes)
            .map_err(|e| format!("the recorded RSP tasks could not be read: {e}"))
    }
}

/// The vector instructions seen while checking, with samples of their operands.
struct Counter {
    counts: [u64; 64],
    /// The instruction word and the vector unit just before it ran, at its 1st, 2nd, 4th, 8th …
    /// run, so the samples spread over the whole replay.
    samples: Vec<Vec<(u32, Vu)>>,
}

impl Counter {
    fn see(&mut self, rsp: &Rsp, sp: &[u8]) {
        let word = Rsp::imem_word(sp, rsp.pc);
        // COP2 with bit 25 set: a computational vector instruction.
        if word >> 25 != 0x25 {
            return;
        }
        let op = (word & 0x3F) as usize;
        self.counts[op] += 1;
        if self.counts[op].is_power_of_two() && self.samples[op].len() < SAMPLES {
            self.samples[op].push((word, rsp.vu.clone()));
        }
    }
}

/// A scene's recorded tasks, ready to replay.
pub struct Replay {
    recording: Recording,
    rsp: Rsp,
    sp: Vec<u8>,
    /// Never written: a replay runs no RDP command.
    dp: Rdp,
    counter: Counter,
}

impl Replay {
    pub fn new(recording: Recording) -> Replay {
        Replay {
            recording,
            rsp: Rsp::new(),
            sp: vec![0; 0x2000],
            dp: Rdp::new(),
            counter: Counter {
                counts: [0; 64],
                samples: vec![Vec::new(); 64],
            },
        }
    }

    /// A recording as [`Replay::to_bytes`] wrote it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Replay, String> {
        Recording::from_bytes(bytes).map(Replay::new)
    }

    pub fn to_bytes(recording: &Recording) -> Vec<u8> {
        postcard::to_allocvec(recording).expect("a recording serializes")
    }

    pub fn tasks(&self) -> usize {
        self.recording.tasks.len()
    }

    /// Replays tasks `from..to` once, checking that each ends exactly as it did in the scene and
    /// counting its vector instructions, then times them replayed again: the fastest of three, in
    /// host seconds. `Err` is the index of the first task that did not end as it did. Each task
    /// is to be passed once.
    pub fn time_tasks(
        &mut self,
        from: usize,
        to: usize,
        now: &mut dyn FnMut() -> f64,
    ) -> Result<f64, usize> {
        for index in from..to {
            if !self.replay(index, true) {
                return Err(index);
            }
        }
        let mut fastest = f64::INFINITY;
        for _ in 0..TIMINGS {
            let began = now();
            for index in from..to {
                self.replay(index, false);
            }
            fastest = fastest.min(now() - began);
        }
        Ok(fastest)
    }

    /// Every vector instruction the checked tasks ran, in function order, with the host time one
    /// run of it takes: its samples run on copies of their vector units, enough times to take at
    /// least [`MIN_TIMED`], the fastest of three. The three rounds go through every instruction in
    /// turn, so a slow start (a clock ramping up, cold caches) cannot fall on one instruction only.
    pub fn time_vector_instructions(&mut self, now: &mut dyn FnMut() -> f64) -> Vec<VectorTime> {
        let ops: Vec<usize> = (0..64)
            .filter(|&op| !self.counter.samples[op].is_empty())
            .collect();
        let mut work: Vec<Vec<(u32, Vu)>> = ops
            .iter()
            .map(|&op| self.counter.samples[op].clone())
            .collect();
        let samples = &self.counter.samples;
        let mut timed = |op: usize, work: &mut Vec<(u32, Vu)>, reps: u64| {
            work.clone_from(&samples[op]);
            let began = now();
            for (word, vu) in work.iter_mut() {
                for _ in 0..reps {
                    vu.execute(std::hint::black_box(*word));
                }
            }
            now() - began
        };
        let reps: Vec<u64> = ops
            .iter()
            .zip(work.iter_mut())
            .map(|(&op, work)| {
                let mut reps = 1;
                while timed(op, work, reps) < MIN_TIMED {
                    reps *= 2;
                }
                reps
            })
            .collect();
        let mut fastest = vec![f64::INFINITY; ops.len()];
        for _ in 0..TIMINGS {
            for (i, &op) in ops.iter().enumerate() {
                fastest[i] = fastest[i].min(timed(op, &mut work[i], reps[i]));
            }
        }
        ops.iter()
            .enumerate()
            .map(|(i, &op)| VectorTime {
                name: VECTOR_NAMES[op],
                count: self.counter.counts[op],
                each: fastest[i] / (reps[i] * self.counter.samples[op].len() as u64) as f64,
            })
            .collect()
    }

    /// Replays one task; when checking, counts its vector instructions and says whether it ended
    /// exactly as it did.
    fn replay(&mut self, index: usize, check: bool) -> bool {
        let Replay {
            recording,
            rsp,
            sp,
            dp,
            counter,
        } = self;
        // The cursor holds the task's reads while it runs, and gives them back after.
        let reads = std::mem::take(&mut recording.tasks[index].reads);
        let task = &recording.tasks[index];
        let blob = |index: u32| recording.blobs[index as usize].as_slice();
        // The decoded IMEM stays from task to task, as it does in the console: what differs
        // from what the last task left is announced, as a write in the console is.
        let code = std::mem::take(&mut rsp.code);
        rsp.clone_from(&task.start);
        rsp.code = code;
        rsp.probe = Some(Box::new(Probe::Replaying(Cursor::new(reads))));
        for (at, (page, &index)) in sp.chunks_mut(PAGE).zip(&task.sp).enumerate() {
            let held = blob(index);
            if *page != *held {
                page.copy_from_slice(held);
                rsp.imem_written((at * PAGE) as u32, PAGE);
            }
        }
        let mut env = Env {
            sp,
            rdram: &mut Rdram::default(),
            dp,
            dp_synced: false,
        };
        let mut counter = check.then_some(counter);
        let mut ran = 0;
        let mut ok = true;
        for copy in &task.copies {
            ok &= run(
                rsp,
                &mut env,
                copy.before_step - ran,
                counter.as_deref_mut(),
            );
            ran = copy.before_step;
            match copy.data {
                Data::In(index) => {
                    let bytes = blob(index);
                    lay_down(copy.spaddr, bytes, env.sp);
                    rsp.imem_written(copy.spaddr, bytes.len());
                }
                Data::Out { len, hash } if check => {
                    ok &= still_holds(copy.spaddr, len, hash, env.sp);
                }
                Data::Out { .. } => {}
            }
        }
        ok &= run(rsp, &mut env, task.steps - ran, counter);
        let matched = !check
            || (ok
                && rsp
                    .replay_matched()
                    .is_some_and(|writes| rsp.end(env.sp, writes) == task.end));
        recording.tasks[index].reads = rsp.end_replay();
        matched
    }
}

/// Runs `steps` instructions; false if the RSP halted first.
fn run(rsp: &mut Rsp, env: &mut Env, steps: u64, mut counter: Option<&mut Counter>) -> bool {
    for _ in 0..steps {
        if rsp.halted {
            return false;
        }
        if let Some(counter) = counter.as_deref_mut() {
            counter.see(rsp, env.sp);
        }
        rsp.step(env);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::tape::tests::{BREAK, Rig, addiu, dma_program, mfc0, mtc0};
    use super::*;

    fn vop(op: u32, vt: u32, vs: u32, vd: u32) -> u32 {
        0x4A00_0000 | vt << 16 | vs << 11 | vd << 6 | op
    }

    fn recorded(program: &[u32]) -> Recording {
        let mut rig = Rig::new(program);
        rig.rsp.record_tasks();
        rig.run_task();
        rig.rsp.take_recording()
    }

    /// A clock that moves 1/64 s on every reading (exact in binary).
    const TICK: f64 = 0.015_625;
    fn ticking() -> impl FnMut() -> f64 {
        let mut t = 0.0;
        move || {
            t += TICK;
            t
        }
    }

    #[test]
    fn a_recorded_task_replays_and_ends_as_it_did() {
        // The DMA's data comes from the recording: the replay has no RDRAM at all.
        let mut replay = Replay::new(recorded(&dma_program()));
        assert_eq!(replay.tasks(), 1);
        assert_eq!(replay.time_tasks(0, 1, &mut ticking()), Ok(TICK));
    }

    #[test]
    fn a_task_still_matches_after_its_timed_replays() {
        // The timed replays lend the recorded reads to the RSP and must give them back.
        let mut replay = Replay::new(recorded(&dma_program()));
        assert_eq!(replay.time_tasks(0, 1, &mut ticking()), Ok(TICK));
        assert_eq!(replay.time_tasks(0, 1, &mut ticking()), Ok(TICK));
    }

    #[test]
    fn tasks_survive_the_trip_through_bytes() {
        let bytes = Replay::to_bytes(&recorded(&dma_program()));
        let mut replay = Replay::from_bytes(&bytes).unwrap();
        assert_eq!(replay.time_tasks(0, 1, &mut ticking()), Ok(TICK));
        assert!(Replay::from_bytes(b"\xFF\xFF\xFF").is_err());
    }

    const JR_RA: u32 = 0x03E0_0008;

    #[test]
    fn a_task_that_loads_new_code_over_code_it_has_run_replays_as_it_ran() {
        // Calls the routine at 0x40, DMAs another over it from RDRAM 0x100, calls it again.
        let jal_0x40 = 0x0C00_0010;
        let mut program = vec![
            jal_0x40,
            0,
            addiu(3, 0, 0x1040),
            mtc0(3, 0),
            addiu(4, 0, 0x100),
            mtc0(4, 1),
            addiu(5, 0, 7),
            mtc0(5, 2),
            jal_0x40,
            0,
            BREAK,
        ];
        program.resize(16, 0);
        program.extend([addiu(1, 0, 1), JR_RA]);
        let mut rig = Rig::new(&program);
        rig.rdram.write32(0x100, addiu(1, 0, 2));
        rig.rdram.write32(0x104, JR_RA);
        rig.rsp.record_tasks();
        rig.run_task();
        let recording = rig.rsp.take_recording();
        assert_eq!(recording.tasks[0].end.gpr[1], 2);
        assert_eq!(
            Replay::new(recording).time_tasks(0, 1, &mut ticking()),
            Ok(TICK)
        );
    }

    #[test]
    fn a_task_whose_imem_differs_from_the_one_before_replays_as_it_ran() {
        let mut rig = Rig::new(&[addiu(1, 0, 1), BREAK]);
        rig.rsp.record_tasks();
        rig.run_task();
        rig.sp[0x1000..0x1004].copy_from_slice(&addiu(1, 0, 2).to_be_bytes());
        rig.rsp.imem_written(0x1000, 4);
        rig.cpu_write(4, 1 << 2); // CLR_BROKE
        rig.run_task();
        let mut replay = Replay::new(rig.rsp.take_recording());
        assert_eq!(replay.time_tasks(0, 2, &mut ticking()), Ok(TICK));
        // And again from the start: the first task's code over the second's.
        assert_eq!(replay.time_tasks(0, 2, &mut ticking()), Ok(TICK));
    }

    #[test]
    fn a_task_that_runs_differently_does_not_match() {
        let mut recording = recorded(&dma_program());
        // lw r5, 0x104(r0): another word.
        let imem = recording.tasks[0].sp[0x1000 / PAGE] as usize;
        recording.blobs[imem][4 * 7 + 3] = 0x04;
        assert_eq!(
            Replay::new(recording).time_tasks(0, 1, &mut ticking()),
            Err(0)
        );
    }

    #[test]
    fn a_task_reading_another_value_does_not_match() {
        let mut recording = recorded(&dma_program());
        recording.tasks[0].reads[0] = (1, 1);
        assert_eq!(
            Replay::new(recording).time_tasks(0, 1, &mut ticking()),
            Err(0)
        );
    }

    #[test]
    fn a_task_reading_more_than_was_recorded_does_not_match() {
        let mut recording = recorded(&[mfc0(1, 4), BREAK]);
        recording.tasks[0].reads.clear();
        recording.tasks[0].end.gpr[1] = 0;
        assert_eq!(
            Replay::new(recording).time_tasks(0, 1, &mut ticking()),
            Err(0)
        );
    }

    #[test]
    fn a_task_halting_early_does_not_match() {
        let mut recording = recorded(&[addiu(1, 0, 1), BREAK]);
        recording.tasks[0].steps += 1;
        assert_eq!(
            Replay::new(recording).time_tasks(0, 1, &mut ticking()),
            Err(0)
        );
    }

    #[test]
    fn a_task_writing_another_value_does_not_match() {
        let mut recording = recorded(&dma_program());
        recording.tasks[0].end.writes_hash ^= 1;
        assert_eq!(
            Replay::new(recording).time_tasks(0, 1, &mut ticking()),
            Err(0)
        );
    }

    #[test]
    fn vector_instructions_are_counted_and_timed_per_run() {
        // VMULF twice, VADD once.
        let program = [
            vop(0x00, 1, 2, 3),
            vop(0x10, 1, 2, 3),
            vop(0x00, 2, 1, 4),
            BREAK,
        ];
        let mut replay = Replay::new(recorded(&program));
        replay.time_tasks(0, 1, &mut ticking()).unwrap();
        // Each instruction's samples are run once per timing, which the clock makes one tick.
        assert_eq!(
            replay.time_vector_instructions(&mut ticking()),
            [
                VectorTime {
                    name: "VMULF",
                    count: 2,
                    each: TICK / 2.0,
                },
                VectorTime {
                    name: "VADD",
                    count: 1,
                    each: TICK,
                },
            ]
        );
    }

    #[test]
    fn the_timing_rounds_go_through_every_instruction_in_turn() {
        let mut replay = Replay::new(recorded(&[vop(0x00, 1, 2, 3), vop(0x10, 1, 2, 3), BREAK]));
        replay.time_tasks(0, 1, &mut ticking()).unwrap();
        // Calibrating VMULF, then VADD (8 ms each: one run is enough); then three rounds of
        // VMULF, VADD: 10 and 20, 6 and 30, 9 and 25 ms.
        let mut readings = [
            0.0, 0.008, 0.0, 0.008, //
            0.0, 0.010, 0.0, 0.020, //
            0.0, 0.006, 0.0, 0.030, //
            0.0, 0.009, 0.0, 0.025,
        ]
        .into_iter();
        let times = replay.time_vector_instructions(&mut || readings.next().unwrap());
        let each: Vec<(&str, f64)> = times.iter().map(|t| (t.name, t.each)).collect();
        assert_eq!(each, [("VMULF", 0.006), ("VADD", 0.020)]);
    }

    #[test]
    fn the_timing_doubles_the_runs_until_they_take_5_ms_and_keeps_the_fastest_of_three() {
        let mut replay = Replay::new(recorded(&[vop(0x10, 1, 2, 3), BREAK]));
        replay.time_tasks(0, 1, &mut ticking()).unwrap();
        // 1, 2, 4 and 8 runs read 1, 2, 4 and 8 ms; at 8 runs the three timings read 9, 8, 10.
        let mut readings = [
            0.0, 0.001, 0.0, 0.002, 0.0, 0.004, 0.0, 0.008, 0.0, 0.009, 0.0, 0.008, 0.0, 0.010,
        ]
        .into_iter();
        let times = replay.time_vector_instructions(&mut || readings.next().unwrap());
        assert_eq!(times.len(), 1);
        assert!((times[0].each - 0.008 / 8.0).abs() < 1e-15);
    }
}
