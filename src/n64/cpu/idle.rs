//! Passing a loop that only waits without running it (nr-99pa.16).
//!
//! `b .` or `j .` with a `nop` in its delay slot (libultra's idle thread) changes nothing but the
//! time: no register, no memory, no bus access, and every step takes one cycle. So its steps can
//! be counted instead of run, as far as nothing outside the loop can happen: the CPU knows when
//! its timer interrupt next rises, and whoever owns the bus knows the rest (`run`).
//!
//! No other loop is passed: one that loads, or counts, has to be shown harmless on its own.

use super::Vr4300;

impl Vr4300 {
    /// How many steps may pass unrun from here: none unless `pc`, at word `word` of the
    /// instruction cache line `line`, is the branch of such a loop with nothing left over from
    /// the step before. The bound is the step the timer interrupt rises in, which is run.
    ///
    /// The caller has `line` and `word` from `line_at_pc`: cached, and no interrupt pending.
    #[inline]
    pub(super) fn waiting_steps(&self, line: usize, word: usize) -> u64 {
        let branch = self.icache.entry(line, word);
        if !branch.may_wait()
            || word == 7
            || self.pending_load != 0
            || self.in_delay_slot
            || self.next_pc != self.pc.wrapping_add(4)
            || self.icache.entry(line, word + 1).word() != 0
        {
            return 0;
        }
        // A J may lead anywhere in its 256 MiB; a branch that may wait leads to itself.
        let jump = branch.word();
        let target = (self.next_pc & !0x0FFF_FFFF) | u64::from((jump & 0x03FF_FFFF) << 2);
        if jump >> 26 == 0x02 && target != self.pc {
            return 0;
        }
        self.cp0.cycles_before_timer()
    }

    /// Accounts for `steps` steps of the loop at `pc`, at most [`Self::waiting_steps`] of them:
    /// an odd number ends between the branch and its delay slot.
    pub(super) fn pass(&mut self, steps: u64) {
        self.cycles += steps;
        self.instr_count += steps;
        self.cp0.pass(steps);
        if steps & 1 != 0 {
            // On to the delay slot, the branch back to be taken after it.
            std::mem::swap(&mut self.pc, &mut self.next_pc);
            self.in_delay_slot = true;
        }
    }
}
