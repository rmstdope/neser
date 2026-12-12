//! The VR4300's write buffer (nr-99pa.10.4): four entries that uncached stores are posted through,
//! so the CPU goes on while they leave. A store that finds it full waits for the oldest, and
//! whatever reads memory waits for all of them (NEC VR4300 User's Manual, section 4.9).
//!
//! Only the time is kept: a store reaches its device at once, which nothing can tell apart, as
//! every read after it waits until it would have arrived.

const ENTRIES: usize = 4;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct WriteBuffer {
    /// The CPU cycle each entry is gone by, oldest first.
    done_at: [u64; ENTRIES],
}

impl WriteBuffer {
    /// Posts a write at CPU cycle `now` that takes `drain` cycles to leave once those before it
    /// have; returns how long the CPU waits for a free entry.
    pub fn push(&mut self, now: u64, drain: u64) -> u64 {
        let wait = self.done_at[0].saturating_sub(now);
        let start = (now + wait).max(self.done_at[ENTRIES - 1]);
        self.done_at.rotate_left(1);
        self.done_at[ENTRIES - 1] = start + drain;
        wait
    }

    /// How long a read at CPU cycle `now` waits for the writes before it to leave.
    #[inline]
    pub fn drain_wait(&self, now: u64) -> u64 {
        self.done_at[ENTRIES - 1].saturating_sub(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_writes_are_taken_at_once_and_leave_one_after_another() {
        let mut buffer = WriteBuffer::default();
        for now in 0..4 {
            assert_eq!(buffer.push(now, 10), 0);
        }
        assert_eq!(buffer.drain_wait(4), 36);
        // The fifth waits for the first, gone at 10.
        assert_eq!(buffer.push(4, 10), 6);
        assert_eq!(buffer.drain_wait(10), 40);
    }

    #[test]
    fn an_empty_buffer_holds_nothing_up() {
        let mut buffer = WriteBuffer::default();
        buffer.push(0, 10);
        assert_eq!(buffer.drain_wait(100), 0);
        assert_eq!(buffer.push(100, 10), 0);
        assert_eq!(buffer.drain_wait(100), 10);
    }
}
