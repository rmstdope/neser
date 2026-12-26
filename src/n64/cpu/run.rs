//! Running straight through a decoded instruction line (nr-99pa.14).
//!
//! A [`Vr4300::step`] looks for an interrupt, translates `pc`, finds the line and reads the word
//! from it, each waiting on the one before. While instructions follow each other within one line
//! none of that can change, so [`Vr4300::run_steps`] does it once for the line and then takes the
//! entries one after the other. Each is still one step: the same interlock, execution, exception,
//! CP0 tick and caller's check.
//!
//! A loop that only waits is not run at all (`idle`): where a run of a line would start on one,
//! the caller is asked to let the time pass instead.

use super::Vr4300;
use super::decode::Decoded;
use crate::n64::bus::Bus;

impl Vr4300 {
    /// Steps until `most` have run, one would start at or past cycle `until`, or `after`, given
    /// the cycles of the step just run, says to stop. Returns how many ran. What the CPU and the
    /// bus do is what [`Vr4300::step`] in a loop would do.
    ///
    /// Where the CPU only waits, `wait` is given the most steps that may pass unrun, one cycle
    /// each, and answers how many it let pass on the bus and whether to stop; `after` is not
    /// called for those.
    ///
    /// Never inlined, so that a profile of the browser build counts it as the CPU's and not as the
    /// console loop's: it is one of the benchmark's [`crate::n64::bench::FRAMED`] functions.
    #[inline(never)]
    pub(crate) fn run_steps<B: Bus>(
        &mut self,
        bus: &mut B,
        most: u64,
        until: u64,
        mut after: impl FnMut(&mut B, u64) -> bool,
        mut wait: impl FnMut(&mut B, u64) -> (u64, bool),
    ) -> u64 {
        let mut ran = 0;
        while ran < most && self.cycles < until {
            let Some((line, mut word)) = self.line_at_pc() else {
                let before = self.cycles;
                self.step(bus);
                ran += 1;
                if after(bus, self.cycles - before) {
                    break;
                }
                continue;
            };
            let idle = self.waiting_steps(line, word);
            if idle != 0 {
                let (passed, stop) = wait(bus, idle.min(most - ran).min(until - self.cycles));
                if passed != 0 {
                    self.pass(passed);
                    ran += passed;
                    if stop {
                        break;
                    }
                    continue;
                }
            }
            // The line's run: `line_at_pc` has checked the first entry.
            let mut decoded = self.icache.entry(line, word);
            loop {
                let pc = self.pc;
                let (before, ticked) = (self.cycles, self.cp0.cycles());
                self.fetched = decoded.word();
                let faulted = match self.retire(bus, decoded) {
                    Ok(()) => false,
                    Err(e) => {
                        self.fault(bus, e);
                        true
                    }
                };
                self.tick_step(before, ticked);
                ran += 1;
                if after(bus, self.cycles - before) {
                    return ran;
                }
                word += 1;
                if faulted
                    || word == 8
                    || self.pc != pc.wrapping_add(4)
                    || ran >= most
                    || self.cycles >= until
                    || self.cp0.interrupt_pending()
                {
                    break;
                }
                decoded = self.icache.entry(line, word);
                if decoded.ends_line_run() {
                    break;
                }
            }
        }
        ran
    }

    /// The line and word of the instruction at `pc`, if the next step can only run it: no
    /// interrupt is due, it is in the instruction cache, and it is not one that ends a run.
    #[inline]
    fn line_at_pc(&self) -> Option<(usize, usize)> {
        if self.cp0.interrupt_pending() || self.pc & 3 != 0 || self.cp0.reverse_endian() {
            return None;
        }
        let Ok((paddr, true)) = self.translate(self.pc, false) else {
            return None;
        };
        let line = self.icache.hit(self.pc, paddr)?;
        let word = ((paddr >> 2) & 7) as usize;
        let entry: Decoded = self.icache.entry(line, word);
        (!entry.ends_line_run()).then_some((line, word))
    }
}
