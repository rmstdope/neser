//! The lockstep check (nr-99pa.2, performance-architecture.md section 5.1): a faster way of running
//! the N64 is shown to behave exactly like the reference interpreter.
//!
//! [`Lockstep`] runs two copies of one booted console on the same input: the *reference*, stepped
//! by [`N64::step`], and the *candidate*, run by a [`Runner`], the fast path under test. Every
//! `interval` steps it compares the two whole machines ([`compare`]: everything a save state
//! holds). When they differ it replays that interval from copies taken at its start, halving it
//! until it has the first step after which they differ, and reports that step, the instruction
//! that ran in it, and what differs ([`Divergence`]).
//!
//! Input is applied at absolute steps, identically on both sides, so a replay is exact: each run
//! is split where a press starts or ends, and the controller in port 1 is set at every piece's
//! first step. Nothing here reads a clock; `n64_lockstep` times the runs.

pub mod record;
pub mod report;

use crate::n64::bench::held_at;
use crate::n64::headless::Press;
use crate::n64::system::N64;
use sha2::{Digest, Sha256};

/// How a candidate runs `steps` more steps, the first of which is step `first` (counted from 0
/// since the check started). It must run exactly that many, and what it does may depend only on
/// the machine it is given and on `first`: a search for the first difference replays a stretch
/// from copies of the machines with the same runner, so state the runner kept for itself (a cache
/// of decoded instructions, say) would make the replay differ from the run. Such state belongs in
/// [`N64`], where it is copied with the machine and compared with it.
pub type Runner = Box<dyn FnMut(&mut N64, u64, u64)>;

/// The fast paths the check compares with the interpreter. Each optimisation adds its own; the
/// interpreter compared with itself shows the check's own replay exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Candidate {
    /// [`N64::step`], one step at a time: the reference itself.
    Interpreter,
    /// [`N64::run`]: batches of steps up to the next frame, sound or step budget, as the
    /// frontends run the console (nr-99pa.6).
    Batched,
}

impl Candidate {
    pub const ALL: [Candidate; 2] = [Candidate::Interpreter, Candidate::Batched];

    pub fn name(self) -> &'static str {
        match self {
            Candidate::Interpreter => "interpreter",
            Candidate::Batched => "batched",
        }
    }

    pub fn from_name(name: &str) -> Option<Candidate> {
        Candidate::ALL.into_iter().find(|c| c.name() == name)
    }

    pub fn runner(self) -> Runner {
        match self {
            Candidate::Interpreter => Box::new(|n64: &mut N64, _first: u64, steps: u64| {
                for _ in 0..steps {
                    n64.step();
                }
            }),
            Candidate::Batched => Box::new(|n64: &mut N64, _first: u64, steps: u64| {
                let mut left = steps;
                while left > 0 {
                    left -= n64.run(left, u64::MAX);
                }
            }),
        }
    }
}

/// How many differences [`compare`] lists at most.
pub const MAX_DIFFERENCES: usize = 20;

/// One place where the two machines differ: a path into the machine as it serialises
/// (`cpu.gpr[8]`, `bus.mi.mask`, `bus.rdram[0x123456]`) and the value on each side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub path: String,
    pub reference: String,
    pub candidate: String,
}

/// The first step after which the two machines differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Divergence {
    /// Steps run, counting the one that made the difference.
    pub step: u64,
    /// Where the reference's CPU was before that step: the instruction that ran in it (or was
    /// interrupted by an exception).
    pub pc: u64,
    /// CPU cycles the reference had run since the check started, that step included.
    pub cycles: u64,
    pub differences: Vec<Difference>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Identical { steps: u64 },
    Diverged(Divergence),
}

/// The reference and the candidate, run side by side.
pub struct Lockstep {
    reference: N64,
    candidate: N64,
    runner: Runner,
    presses: Vec<Press>,
    interval: u64,
    step: u64,
    start_cycles: u64,
}

impl Lockstep {
    /// Two copies of `booted`, compared every `interval` steps (at least 1).
    pub fn new(booted: N64, runner: Runner, presses: Vec<Press>, interval: u64) -> Lockstep {
        Lockstep {
            start_cycles: booted.cpu.cycles(),
            candidate: booted.clone(),
            reference: booted,
            runner,
            presses,
            interval: interval.max(1),
            step: 0,
        }
    }

    /// Runs up to `steps` more steps, comparing the machines at every checkpoint. `checkpoint` is
    /// shown the steps run and the reference at each one where they agree, before its sound is
    /// taken, and the run stops early where it answers `true` (so a stop may come up to one
    /// interval after the condition first held).
    pub fn run(&mut self, steps: u64, mut checkpoint: impl FnMut(u64, &N64) -> bool) -> Outcome {
        let end = self.step.saturating_add(steps);
        while self.step < end {
            let start = self.step;
            let len = self.interval.min(end - start);
            let before = (self.reference.clone(), self.candidate.clone());
            self.advance_both(start, len);
            self.step += len;
            if !same(&mut self.reference, &mut self.candidate) {
                return Outcome::Diverged(self.first_divergence(before, start, len));
            }
            let stop = checkpoint(self.step, &self.reference);
            // The same sound on both sides: hand it over, as a frontend would, so neither buffer
            // grows for the whole run.
            self.reference.take_audio();
            self.candidate.take_audio();
            if stop {
                break;
            }
        }
        Outcome::Identical { steps: self.step }
    }

    /// Steps run so far.
    pub fn steps(&self) -> u64 {
        self.step
    }

    /// CPU cycles the reference has run since the check started.
    pub fn cycles(&self) -> u64 {
        self.reference.cpu.cycles() - self.start_cycles
    }

    pub fn reference(&self) -> &N64 {
        &self.reference
    }

    pub fn candidate(&self) -> &N64 {
        &self.candidate
    }

    fn advance_both(&mut self, first: u64, steps: u64) {
        let (reference, candidate) = (&mut self.reference, &mut self.candidate);
        advance(
            reference,
            candidate,
            &mut self.runner,
            &self.presses,
            first,
            steps,
        );
    }

    /// The interval `start..start + len` ended with the machines different, and `before` holds
    /// them as it began: halve it until the step that made the difference is found.
    fn first_divergence(&mut self, before: (N64, N64), start: u64, len: u64) -> Divergence {
        // `low` steps in, the machines (held in `same_at`) are known to be the same; `high` steps
        // in, they are known to differ (held in `self`).
        let (mut low, mut high) = (0, len);
        let mut same_at = before;
        while high - low > 1 {
            let mid = low + (high - low) / 2;
            let (mut reference, mut candidate) = same_at.clone();
            advance(
                &mut reference,
                &mut candidate,
                &mut self.runner,
                &self.presses,
                start + low,
                mid - low,
            );
            if same(&mut reference, &mut candidate) {
                low = mid;
                same_at = (reference, candidate);
            } else {
                high = mid;
                self.reference = reference;
                self.candidate = candidate;
            }
        }
        self.step = start + high;
        Divergence {
            step: self.step,
            pc: same_at.0.cpu.pc(),
            cycles: self.cycles(),
            differences: compare(&mut self.reference, &mut self.candidate),
        }
    }
}

/// Runs both machines `steps` steps from step `first`, in pieces split where a press starts or
/// ends, setting the controller each piece holds on both before it runs.
fn advance(
    reference: &mut N64,
    candidate: &mut N64,
    runner: &mut Runner,
    presses: &[Press],
    first: u64,
    steps: u64,
) {
    let end = first + steps;
    let mut at = first;
    while at < end {
        let next = presses
            .iter()
            .flat_map(|p| [p.from, p.to])
            .filter(|&edge| edge > at && edge < end)
            .min()
            .unwrap_or(end);
        if !presses.is_empty() {
            let held = Some(held_at(presses, at));
            reference.set_controller(0, held);
            candidate.set_controller(0, held);
        }
        for _ in at..next {
            reference.step();
        }
        runner(candidate, at, next - at);
        at = next;
    }
}

/// Runs `f` on the machine with its RDRAM taken out, so the 8 MiB are compared as a slice and
/// not encoded.
fn without_rdram<T>(n64: &mut N64, f: impl FnOnce(&N64) -> T) -> T {
    let rdram = std::mem::take(&mut n64.bus.rdram);
    let result = f(n64);
    n64.bus.rdram = rdram;
    result
}

fn encoded(n64: &mut N64) -> Vec<u8> {
    without_rdram(n64, |n64| {
        postcard::to_allocvec(n64).expect("the console serialises, as its save state does")
    })
}

/// SHA-256 of everything a save state holds, to compare a machine with one another build ran: the
/// same while the two serialise it the same way. The timed devices are brought up to date first,
/// so when a build advances them does not show. That is done to a copy: the machine is the one a
/// check is running, and the two sides must stay alike.
pub fn machine_hash(n64: &N64) -> [u8; 32] {
    let mut n64 = n64.clone();
    n64.bus.settle();
    let rest = encoded(&mut n64);
    let mut hash = Sha256::new();
    hash.update((n64.bus.rdram.len() as u64).to_le_bytes());
    // The console's bytes: another build, or another host, may hold them in another order.
    hash.update(n64.bus.rdram.to_be_vec());
    hash.update(&rest);
    hash.finalize().into()
}

/// Whether the two machines are the same: everything a save state holds.
fn same(reference: &mut N64, candidate: &mut N64) -> bool {
    reference.bus.rdram == candidate.bus.rdram && encoded(reference) == encoded(candidate)
}

/// Every place where the two machines differ, at most [`MAX_DIFFERENCES`]; empty when they are
/// the same. Both are left as they were.
pub fn compare(reference: &mut N64, candidate: &mut N64) -> Vec<Difference> {
    if same(reference, candidate) {
        return Vec::new();
    }
    let as_json = |n64: &mut N64| {
        without_rdram(n64, |n64| {
            serde_json::to_value(n64).expect("the console serialises, as its save state does")
        })
    };
    let mut differences = Vec::new();
    walk(
        "",
        &as_json(reference),
        &as_json(candidate),
        &mut differences,
    );
    // By the console's addresses, not by where the host holds the bytes.
    let (a, b) = (
        reference.bus.rdram.to_be_vec(),
        candidate.bus.rdram.to_be_vec(),
    );
    for (address, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        if differences.len() >= MAX_DIFFERENCES {
            break;
        }
        if x != y {
            differences.push(Difference {
                path: format!("bus.rdram[{address:#x}]"),
                reference: format!("{x:#x}"),
                candidate: format!("{y:#x}"),
            });
        }
    }
    differences.truncate(MAX_DIFFERENCES);
    differences
}

fn walk(path: &str, a: &serde_json::Value, b: &serde_json::Value, out: &mut Vec<Difference>) {
    use serde_json::Value;
    if out.len() >= MAX_DIFFERENCES || a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) if x.len() == y.len() => {
            for (key, value) in x {
                let inner = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                match y.get(key) {
                    Some(other) => walk(&inner, value, other, out),
                    None => push(out, &inner, value, &Value::Null),
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                walk(&format!("{path}[{i}]"), p, q, out);
            }
        }
        _ => push(out, path, a, b),
    }
}

fn push(out: &mut Vec<Difference>, path: &str, a: &serde_json::Value, b: &serde_json::Value) {
    out.push(Difference {
        path: path.to_string(),
        reference: shown(a),
        candidate: shown(b),
    });
}

/// A value as a difference shows it: whole numbers in hex, as registers are read.
fn shown(value: &serde_json::Value) -> String {
    match value.as_u64() {
        Some(n) => format!("{n:#x}"),
        None => {
            let text = value.to_string();
            const MAX: usize = 80;
            if text.chars().count() > MAX {
                format!("{}…", text.chars().take(MAX).collect::<String>())
            } else {
                text
            }
        }
    }
}

#[cfg(test)]
mod tests;
