//! RDRAM's bytes, held host-endian a 32-bit word at a time (nr-99pa.18,
//! performance-architecture.md 4.12).
//!
//! The console is big-endian. Each aligned 32-bit word is stored as the host's own `u32`, so a word
//! access, the common one, swaps nothing; a byte or halfword is found by XORing its address (with 3
//! or 2 on a little-endian host). The storage is private: every access says what width it is, and
//! gets the value the console sees.

use std::ops::Range;

/// What to XOR a byte's address with to find it in its word.
const BYTE: usize = if cfg!(target_endian = "little") { 3 } else { 0 };
/// What to XOR a halfword's number (its address halved) with.
const HALF: usize = BYTE >> 1;

/// RDRAM, a multiple of 4 bytes long. A save state holds it as the console's big-endian bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rdram {
    bytes: Vec<u8>,
}

impl Rdram {
    /// `len` bytes of zeros.
    pub fn new(len: usize) -> Self {
        assert!(len.is_multiple_of(4), "RDRAM is whole words");
        Self {
            bytes: vec![0; len],
        }
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The word at `at`, a multiple of 4 inside RDRAM.
    #[inline]
    pub fn read32(&self, at: usize) -> u32 {
        u32::from_ne_bytes(self.bytes.as_chunks::<4>().0[at >> 2])
    }

    /// Writes the word at `at`, a multiple of 4 inside RDRAM.
    #[inline]
    pub fn write32(&mut self, at: usize, value: u32) {
        self.bytes.as_chunks_mut::<4>().0[at >> 2] = value.to_ne_bytes();
    }

    #[inline]
    pub fn get8(&self, at: usize) -> Option<u8> {
        self.bytes.get(at ^ BYTE).copied()
    }

    /// The halfword whose first byte is at `at`, at any alignment; `None` past the end.
    #[inline]
    pub fn get16(&self, at: usize) -> Option<u16> {
        if at & 1 == 0 {
            let halves = self.bytes.as_chunks::<2>().0;
            let half = halves.get((at >> 1) ^ HALF);
            half.map(|&half| u16::from_ne_bytes(half))
        } else {
            let mut bytes = [0; 2];
            self.copy_to_be(at, &mut bytes)
                .then(|| u16::from_be_bytes(bytes))
        }
    }

    /// The word whose first byte is at `at`, at any alignment; `None` past the end.
    #[inline]
    pub fn get32(&self, at: usize) -> Option<u32> {
        if at & 3 == 0 {
            let words = self.bytes.as_chunks::<4>().0;
            let word = words.get(at >> 2);
            word.map(|&word| u32::from_ne_bytes(word))
        } else {
            let mut bytes = [0; 4];
            self.copy_to_be(at, &mut bytes)
                .then(|| u32::from_be_bytes(bytes))
        }
    }

    /// Writes a byte; false, and nothing written, past the end. So for the wider ones below.
    #[inline]
    pub fn set8(&mut self, at: usize, value: u8) -> bool {
        let byte = self.bytes.get_mut(at ^ BYTE);
        byte.map(|byte| *byte = value).is_some()
    }

    #[inline]
    pub fn set16(&mut self, at: usize, value: u16) -> bool {
        if at & 1 == 0 {
            let halves = self.bytes.as_chunks_mut::<2>().0;
            let half = halves.get_mut((at >> 1) ^ HALF);
            half.map(|half| *half = value.to_ne_bytes()).is_some()
        } else {
            self.set_bytes(at, &value.to_be_bytes())
        }
    }

    #[inline]
    pub fn set32(&mut self, at: usize, value: u32) -> bool {
        if at & 3 == 0 {
            let words = self.bytes.as_chunks_mut::<4>().0;
            let word = words.get_mut(at >> 2);
            word.map(|word| *word = value.to_ne_bytes()).is_some()
        } else {
            self.set_bytes(at, &value.to_be_bytes())
        }
    }

    /// A write off its alignment: the console's bytes `source` to `at`, all or nothing.
    fn set_bytes(&mut self, at: usize, source: &[u8]) -> bool {
        let inside = self.holds(at, source.len());
        if inside {
            self.copy_from_be(at, source);
        }
        inside
    }

    /// Whether `len` bytes from `at` are all inside.
    #[inline]
    fn holds(&self, at: usize, len: usize) -> bool {
        at.checked_add(len).is_some_and(|end| end <= self.len())
    }

    /// Copies the console's bytes `source` to `at`, all of which must be inside.
    pub fn copy_from_be(&mut self, at: usize, source: &[u8]) {
        assert!(self.holds(at, source.len()), "past the end of RDRAM");
        let head = (at.wrapping_neg() & 3).min(source.len());
        let (head, rest) = source.split_at(head);
        for (i, &byte) in head.iter().enumerate() {
            self.set8(at + i, byte);
        }
        let mut at = at + head.len();
        let (words, tail) = rest.as_chunks::<4>();
        for &word in words {
            self.write32(at, u32::from_be_bytes(word));
            at += 4;
        }
        for (i, &byte) in tail.iter().enumerate() {
            self.set8(at + i, byte);
        }
    }

    /// Fills `out` with the console's bytes from `at`; false, and `out` untouched, when they are
    /// not all inside.
    pub fn copy_to_be(&self, at: usize, out: &mut [u8]) -> bool {
        if !self.holds(at, out.len()) {
            return false;
        }
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = self.bytes[(at + i) ^ BYTE];
        }
        true
    }

    /// Sets every byte in `range`, which must be inside, to `value`.
    pub fn fill(&mut self, range: Range<usize>, value: u8) {
        for at in range {
            self.set8(at, value);
        }
    }

    /// The whole of RDRAM as the console's big-endian bytes.
    pub fn to_be_vec(&self) -> Vec<u8> {
        let mut bytes = self.bytes.clone();
        swap_words(&mut bytes);
        bytes
    }
}

#[cfg(test)]
impl Rdram {
    /// The console's bytes in `range`, for a test to compare.
    pub(crate) fn be(&self, range: Range<usize>) -> Vec<u8> {
        let mut bytes = vec![0; range.len()];
        assert!(
            self.copy_to_be(range.start, &mut bytes),
            "past the end of RDRAM"
        );
        bytes
    }
}

/// Runs `f` on an RDRAM holding the console's bytes `ram`, and leaves in `ram` what it left.
#[cfg(test)]
pub(crate) fn with_be<T>(ram: &mut [u8], f: impl FnOnce(&mut Rdram) -> T) -> T {
    let mut held = Rdram::from(ram.to_vec());
    let result = f(&mut held);
    ram.copy_from_slice(&held.to_be_vec());
    result
}

/// Turns big-endian words into the host's, and back. A trailing part of a word, which only a
/// damaged save state has, is left as it is.
fn swap_words(bytes: &mut [u8]) {
    for word in bytes.as_chunks_mut::<4>().0 {
        *word = u32::from_be_bytes(*word).to_ne_bytes();
    }
}

/// From the console's big-endian bytes.
/// The console's big-endian bytes. Panics unless they are whole words.
impl From<Vec<u8>> for Rdram {
    fn from(mut bytes: Vec<u8>) -> Self {
        assert!(bytes.len().is_multiple_of(4), "RDRAM is whole words");
        swap_words(&mut bytes);
        Self { bytes }
    }
}

impl serde::Serialize for Rdram {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_be_vec().serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Rdram {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bytes = Vec::<u8>::deserialize(deserializer)?;
        if !bytes.len().is_multiple_of(4) {
            return Err(serde::de::Error::custom("RDRAM is whole words"));
        }
        Ok(Self::from(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counting(len: usize) -> Rdram {
        Rdram::from((0..len).map(|i| i as u8).collect::<Vec<u8>>())
    }

    #[test]
    fn a_word_reads_back_by_byte_and_halfword_in_big_endian_order() {
        let mut ram = Rdram::new(8);
        assert!(ram.set32(4, 0x1122_3344));
        assert_eq!(ram.read32(4), 0x1122_3344);
        assert_eq!(ram.get32(4), Some(0x1122_3344));
        assert_eq!(ram.get16(4), Some(0x1122));
        assert_eq!(ram.get16(6), Some(0x3344));
        let bytes: Vec<u8> = (4..8).map(|at| ram.get8(at).unwrap()).collect();
        assert_eq!(bytes, [0x11, 0x22, 0x33, 0x44]);
    }

    #[test]
    fn a_word_is_held_in_the_hosts_byte_order() {
        let mut ram = Rdram::new(4);
        ram.write32(0, 0x1122_3344);
        assert_eq!(ram.bytes, 0x1122_3344u32.to_ne_bytes());
    }

    #[test]
    fn narrow_writes_change_only_their_part_of_the_word() {
        let mut ram = counting(8);
        assert!(ram.set8(1, 0xAA));
        assert!(ram.set16(6, 0xBBCC));
        assert_eq!(ram.to_be_vec(), [0, 0xAA, 2, 3, 4, 5, 0xBB, 0xCC]);
    }

    #[test]
    fn accesses_off_their_alignment_take_the_bytes_in_order() {
        let mut ram = counting(8);
        assert_eq!(ram.get16(3), Some(0x0304));
        assert_eq!(ram.get32(2), Some(0x0203_0405));
        assert!(ram.set16(3, 0xAABB));
        assert!(ram.set32(5, 0x1122_3344).eq(&false), "one byte too long");
        assert!(ram.set32(1, 0x5566_7788));
        assert_eq!(ram.to_be_vec(), [0, 0x55, 0x66, 0x77, 0x88, 5, 6, 7]);
    }

    #[test]
    fn past_the_end_nothing_is_read_or_written() {
        let mut ram = counting(8);
        for at in [8, 9, usize::MAX] {
            assert_eq!(ram.get8(at), None);
            assert_eq!(ram.get16(at), None);
            assert_eq!(ram.get32(at), None);
            assert!(!ram.set8(at, 1));
        }
        assert_eq!((ram.get16(7), ram.get32(6)), (None, None));
        assert!(!ram.set16(7, 0xFFFF));
        assert!(!ram.set32(6, u32::MAX));
        assert_eq!(ram, counting(8));
    }

    #[test]
    fn big_endian_bytes_copy_in_and_out_at_any_address() {
        let mut ram = Rdram::new(16);
        let source: Vec<u8> = (1..=11).collect();
        ram.copy_from_be(3, &source);
        let mut back = [0; 11];
        assert!(ram.copy_to_be(3, &mut back));
        assert_eq!(back.to_vec(), source);
        assert_eq!(ram.get32(4), Some(0x0203_0405));
        assert_eq!((ram.get8(2), ram.get8(14)), (Some(0), Some(0)));
        let mut past = [9; 4];
        assert!(!ram.copy_to_be(13, &mut past));
        assert_eq!(past, [9; 4]);
    }

    #[test]
    fn fill_covers_the_range_and_no_more() {
        let mut ram = counting(12);
        ram.fill(3..9, 0xFF);
        assert_eq!(
            ram.to_be_vec(),
            [0, 1, 2, 255, 255, 255, 255, 255, 255, 9, 10, 11]
        );
    }

    #[test]
    fn a_save_state_that_is_not_whole_words_is_refused() {
        let error = serde_json::from_str::<Rdram>("[0,1,2,3,4,5]").unwrap_err();
        assert!(error.to_string().contains("whole words"), "{error}");
    }

    #[test]
    fn a_save_state_holds_the_big_endian_bytes() {
        // As the plain byte vector was written, whatever the host: old states still load.
        let ram = counting(8);
        let plain: Vec<u8> = (0..8).collect();
        assert_eq!(
            serde_json::to_string(&ram).unwrap(),
            serde_json::to_string(&plain).unwrap()
        );
        assert_eq!(
            postcard::to_allocvec(&ram).unwrap(),
            postcard::to_allocvec(&plain).unwrap()
        );
        let back: Rdram = serde_json::from_str("[0,1,2,3,4,5,6,7]").unwrap();
        assert_eq!(back, ram);
    }
}
