//! The vector unit's behaviour pinned from the scalar code of nr-99pa.3, before its registers
//! and accumulator were laid out for SIMD (nr-99pa.12): a long random run of every COP2 opcode
//! and every LWC2/SWC2 op, observed only through what the RSP can read, and the bytes a save
//! state holds. A change to either number is a change of behaviour or of the save-state format.

use sha2::{Digest, Sha256};

use super::fuzz::Random;
use super::vector::Vu;
use super::vmem;

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Every register, flag and accumulator slice (read through VSAR into a copy).
fn observe(vu: &Vu, hash: &mut Sha256) {
    for r in 0..32 {
        for i in 0..8 {
            hash.update(vu.lane(r, i).to_le_bytes());
        }
    }
    for c in 0..3 {
        hash.update(vu.control(c).to_le_bytes());
    }
    let mut copy = vu.clone();
    for slice in 8..11 {
        copy.execute(0x4A00_001D | slice << 21);
        for i in 0..8 {
            hash.update(copy.lane(0, i).to_le_bytes());
        }
    }
}

/// Runs `steps` random instructions, loads and stores, reloading registers now and then.
fn random_run(seed: u64, steps: usize, hash: &mut Sha256) -> Vu {
    let mut random = Random::new(seed);
    let mut vu = Vu::new();
    let mut dmem = vec![0u8; 0x1000];
    for byte in &mut dmem {
        *byte = random.next() as u8;
    }
    for step in 0..steps {
        match random.next() % 16 {
            0 => {
                let r = random.next() as usize & 31;
                for i in 0..8 {
                    vu.set_lane(r, i, random.lane());
                }
            }
            1 => vu.set_control(random.next() as usize % 3, random.next() as u16),
            2 | 3 => {
                let x = random.next();
                let (op, vt, e) = (
                    x as u32 % 12,
                    (x >> 8) as usize & 31,
                    (x >> 16) as usize & 15,
                );
                let off = ((x >> 24) as i32 % 64) - 32;
                let base = (x >> 40) as u32;
                if x >> 63 == 0 {
                    vmem::load(&mut vu, &dmem, op, vt, e, off, base);
                } else {
                    vmem::store(&vu, &mut dmem, op, vt, e, off, base);
                }
            }
            _ => vu.execute(random.instruction()),
        }
        if step % 64 == 0 {
            observe(&vu, hash);
        }
    }
    observe(&vu, hash);
    hash.update(&dmem);
    vu
}

#[test]
fn a_random_run_leaves_what_the_scalar_unit_left() {
    let mut hash = Sha256::new();
    for seed in 1..=64 {
        random_run(seed, 4096, &mut hash);
    }
    assert_eq!(
        hex(hash),
        "7c430038f5012588581671b1c3a2dcdb9fdb8b07530133b78c80c4e061afd55d"
    );
}

#[test]
fn a_save_state_holds_the_same_bytes_and_loads_back() {
    let mut json = Sha256::new();
    for seed in 1..=8 {
        let vu = random_run(seed, 512, &mut Sha256::new());
        let written = serde_json::to_string(&vu).unwrap();
        json.update(written.as_bytes());
        let read: Vu = serde_json::from_str(&written).unwrap();
        assert_eq!(read, vu);
    }
    assert_eq!(
        hex(json),
        "bfd1d4e1bcc2d2a5c8f7bb8ec3e7a544ddfc4bc0194fa556a7b2e258135bcf7e"
    );
}
