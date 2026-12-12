//! The vector loads and stores (LWC2 / SWC2): DMEM <-> vector registers.
//!
//! Specification: n64brew `Reality Signal Processor/CPU Core`, "Instruction details"; the odd
//! corners (packed, transposed, wrapping) are what nemu64-test observes on the console.

use super::vector::Vu;

fn rd(dmem: &[u8], a: u32) -> u8 {
    dmem[(a & 0xFFF) as usize]
}
fn wr(dmem: &mut [u8], a: u32, v: u8) {
    dmem[(a & 0xFFF) as usize] = v;
}

/// LWC2: `op` is bits 15..11, `e` bits 10..7, `off` the signed 7-bit offset, `base` the register value.
pub fn load(vu: &mut Vu, dmem: &[u8], op: u32, vt: usize, e: usize, off: i32, base: u32) {
    let scale = match op {
        0 => 1,
        1 => 2,
        2 => 4,
        3 => 8,
        6 | 7 => 8,
        _ => 16,
    };
    let addr = base.wrapping_add((off * scale) as u32);
    match op {
        0..=3 => {
            for i in 0..1usize << op {
                if e + i < 16 {
                    vu.set_byte(vt, e + i, rd(dmem, addr + i as u32));
                }
            }
        }
        4 if e == 0 && addr & 15 == 0 => {
            // LQV of a whole block: eight byte-swapped lanes
            let at = (addr & 0xFFF) as usize;
            for (l, pair) in dmem[at..at + 16].as_chunks::<2>().0.iter().enumerate() {
                vu.set_lane(vt, l, u16::from_be_bytes(*pair));
            }
        }
        4 => {
            // LQV: up to the end of the 16-byte block
            let n = 16 - (addr & 15) as usize;
            for i in 0..n {
                if e + i < 16 {
                    vu.set_byte(vt, e + i, rd(dmem, addr + i as u32));
                }
            }
        }
        5 => {
            // LRV: the start of the block up to the address, right-aligned
            let start = e + 16 - (addr & 15) as usize;
            let block = addr & !15;
            for (d, a) in (start..16).zip(block..) {
                vu.set_byte(vt, d, rd(dmem, a));
            }
        }
        6 | 7 => {
            // LPV / LUV
            let index = (addr & 7).wrapping_sub(e as u32);
            let block = addr & !7;
            let shift = if op == 6 { 8 } else { 7 };
            for l in 0..8u32 {
                let b = rd(dmem, block + (index.wrapping_add(l) & 15)) as u16;
                vu.set_lane(vt, l as usize, b << shift);
            }
        }
        8 => {
            // LHV
            let index = (addr & 7).wrapping_sub(e as u32);
            let block = addr & !7;
            for l in 0..8u32 {
                let b = rd(dmem, block + (index.wrapping_add(l * 2) & 15)) as u16;
                vu.set_lane(vt, l as usize, b << 7);
            }
        }
        9 => {
            // LFV
            let block = addr & !7;
            let m = addr & 7;
            let e32 = e as u32;
            // Source offset of each lane (nemu64-test, LFV): lane 0 counts up with the element, the
            // others down.
            let offsets = [
                m.wrapping_add(e32),
                m.wrapping_add(4).wrapping_sub(e32),
                m.wrapping_add(8).wrapping_sub(e32),
                m.wrapping_add(12).wrapping_sub(e32),
                m.wrapping_add(8).wrapping_sub(e32),
                m.wrapping_add(12).wrapping_sub(e32),
                m.wrapping_sub(e32),
                m.wrapping_add(4).wrapping_sub(e32),
            ];
            let mut tmp = [0u8; 16];
            for (l, off) in offsets.iter().enumerate() {
                let w = (rd(dmem, block + (off & 15)) as u16) << 7;
                tmp[2 * l..2 * l + 2].copy_from_slice(&w.to_be_bytes());
            }
            for (b, &byte) in tmp.iter().enumerate().take((e + 8).min(16)).skip(e) {
                vu.set_byte(vt, b, byte);
            }
        }
        0xB => {
            // LTV
            let begin = addr & !7;
            let vtbase = vt & !7;
            let start = begin + ((e as u32 + (addr & 8)) & 15);
            let vtoff = e >> 1;
            for i in 0..8usize {
                let a = begin + ((start - begin + 2 * i as u32) & 15);
                let word = [rd(dmem, a), rd(dmem, begin + ((a - begin + 1) & 15))];
                let r = vtbase + ((vtoff + i) & 7);
                vu.set_lane(r, i, u16::from_be_bytes(word));
            }
        }
        _ => {} // LWV and the undefined loads do nothing.
    }
}

/// SWC2, as [`load`].
pub fn store(vu: &Vu, dmem: &mut [u8], op: u32, vt: usize, e: usize, off: i32, base: u32) {
    let scale = match op {
        0 => 1,
        1 => 2,
        2 => 4,
        3 => 8,
        6 | 7 => 8,
        _ => 16,
    };
    let addr = base.wrapping_add((off * scale) as u32);
    // Byte `b` of VT, wrapping in the register.
    let v = |b: usize| vu.byte(vt, b & 15);
    match op {
        0..=3 => {
            for i in 0..1usize << op {
                wr(dmem, addr + i as u32, v(e + i));
            }
        }
        4 if e == 0 && addr & 15 == 0 => {
            // SQV of a whole block: eight byte-swapped lanes
            let at = (addr & 0xFFF) as usize;
            for (l, pair) in dmem[at..at + 16]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .enumerate()
            {
                *pair = vu.lane(vt, l).to_be_bytes();
            }
        }
        4 => {
            for i in 0..16 - (addr & 15) {
                wr(dmem, addr + i, v(e + i as usize));
            }
        }
        5 => {
            let n = addr & 15;
            let block = addr & !15;
            for i in 0..n {
                wr(dmem, block + i, v(i as usize + 16 - n as usize + e));
            }
        }
        6 | 7 => {
            // SPV / SUV
            for (i, k) in (e..e + 8).enumerate() {
                let idx = k & 15;
                let lane = idx & 7;
                let hi = v(2 * lane);
                let packed = (vu.lane(vt, lane) >> 7) as u8;
                let byte = if (idx < 8) == (op == 6) { hi } else { packed };
                wr(dmem, addr + i as u32, byte);
            }
        }
        8 => {
            // SHV
            let index = addr & 7;
            let block = addr & !7;
            for l in 0..8usize {
                let b = e + l * 2;
                let data = (v(b) << 1) | (v(b + 1) >> 7);
                wr(dmem, block + ((index + l as u32 * 2) & 15), data);
            }
        }
        9 => {
            // SFV
            let base_i = addr & 7;
            let block = addr & !7;
            let start = match e {
                0 | 15 => Some(0),
                1 => Some(6),
                4 => Some(1),
                5 => Some(7),
                8 => Some(4),
                11 => Some(3),
                12 => Some(5),
                _ => None,
            };
            for k in 0..4usize {
                let byte = match start {
                    Some(s) => (vu.lane(vt, (s & 4) | ((s + k) & 3)) >> 7) as u8,
                    None => 0,
                };
                wr(dmem, block + ((base_i + k as u32 * 4) & 15), byte);
            }
        }
        0xA => {
            // SWV
            let block = addr & !7;
            for (k, b) in (e..e + 16).zip(addr & 7..) {
                wr(dmem, block + (b & 15), v(k));
            }
        }
        0xB => {
            // STV
            let vtbase = vt & !7;
            let element = (16 - (e & !1)) as i32;
            let mut b = (addr & 7) as i32 - (e & !1) as i32;
            let block = addr & !7;
            for k in 0..8usize {
                let el = (element + 2 * k as i32) as usize;
                wr(dmem, block + (b & 15) as u32, vu.byte(vtbase + k, el & 15));
                wr(
                    dmem,
                    block + ((b + 1) & 15) as u32,
                    vu.byte(vtbase + k, (el + 1) & 15),
                );
                b += 2;
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dmem() -> Vec<u8> {
        (0..=255u8).cycle().take(0x1000).collect()
    }

    #[test]
    fn lqv_stops_at_the_end_of_its_16_byte_block_and_lrv_fills_the_rest() {
        let mem = dmem();
        let mut vu = Vu::new();
        load(&mut vu, &mem, 4, 1, 0, 0, 0x28); // LQV at 0x28: bytes 0x28..0x30
        assert_eq!(vu.bytes(1)[..8], mem[0x28..0x30]);
        assert_eq!(vu.bytes(1)[8], 0);
        load(&mut vu, &mem, 5, 1, 0, 0, 0x30); // LRV at 0x30: bytes 0x30..0x30 are none
        load(&mut vu, &mem, 5, 1, 0, 0, 0x38); // LRV at 0x38: block 0x30..0x38 right-aligned
        assert_eq!(vu.bytes(1)[8..], mem[0x30..0x38]);
    }

    #[test]
    fn sqv_and_srv_store_the_halves_around_an_unaligned_address() {
        let mut vu = Vu::new();
        for i in 0..16 {
            let mut v = vu.bytes(2);
            v[i] = i as u8 + 1;
            vu.set_bytes(2, v);
        }
        let mut mem = vec![0u8; 0x1000];
        store(&vu, &mut mem, 4, 2, 0, 0, 0x14); // SQV at 0x14: v[0..12] to 0x14..0x20
        assert_eq!(mem[0x14..0x20], vu.bytes(2)[..12]);
        store(&vu, &mut mem, 5, 2, 0, 0, 0x24); // SRV at 0x24: v[12..16] to 0x20..0x24
        assert_eq!(mem[0x20..0x24], vu.bytes(2)[12..]);
    }

    #[test]
    fn stv_then_ltv_with_element_zero_transposes_eight_registers() {
        let mut vu = Vu::new();
        for r in 0..8 {
            for l in 0..8 {
                vu.set_lane(r, l, (r * 16 + l) as u16);
            }
        }
        let mut mem = vec![0u8; 0x1000];
        store(&vu, &mut mem, 0xB, 0, 0, 0, 0x100);
        // Memory word k holds lane k of register k (the diagonal).
        for k in 0..8usize {
            assert_eq!(
                u16::from_be_bytes([mem[0x100 + 2 * k], mem[0x101 + 2 * k]]),
                (k * 16 + k) as u16
            );
        }
    }
}
