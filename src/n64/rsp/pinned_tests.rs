//! The vector unit's behaviour pinned from the scalar code of nr-99pa.3, before its registers
//! and accumulator were laid out for SIMD (nr-99pa.12): a long random run of every COP2 opcode
//! and every LWC2/SWC2 op, observed only through what the RSP can read, and the bytes a save
//! state holds. A change to either number is a change of behaviour or of the save-state format.
//!
//! The whole RSP's is pinned too, from the core that decoded every instruction as it ran it,
//! before IMEM was pre-decoded (nr-99pa.15): a long random run of the scalar and vector
//! instructions, with branches, single stepping, halts and DMAs into both memories.

use crate::n64::rdram::Rdram;
use sha2::{Digest, Sha256};

use super::fuzz::Random;
use super::vector::Vu;
use super::{Env, Rsp, vmem};
use crate::n64::rdp::Rdp;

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

/// Any instruction the RSP knows, and some it does not, with random fields.
fn any_instruction(random: &mut Random) -> u32 {
    const OPCODES: [u32; 36] = [
        0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 18, 18, 32, 33, 35, 36,
        37, 39, 40, 41, 43, 50, 58, 20, 47, 48,
    ];
    const FUNCTIONS: [u32; 20] = [
        0, 2, 3, 4, 6, 7, 8, 9, 13, 32, 33, 34, 35, 36, 37, 38, 39, 42, 43, 24,
    ];
    let x = random.next();
    let op = OPCODES[(x >> 32) as usize % OPCODES.len()];
    let mut word = op << 26 | x as u32 & 0x03FF_FFFF;
    match op {
        0 => word = word & !0x3F | FUNCTIONS[(x >> 40) as usize % FUNCTIONS.len()],
        // MFC0 of any register, MTC0 of the RSP's own; a length register takes r0, so its
        // DMA moves 8 bytes.
        16 => {
            let reg = (x >> 40) as u32 & 7;
            let rs = [0, 4, 1][(x >> 48) as usize % 3];
            let rt = if rs == 4 && matches!(reg, 2 | 3) {
                0
            } else {
                word >> 16 & 31
            };
            word = op << 26 | rs << 21 | rt << 16 | reg << 11;
        }
        _ => {}
    }
    word
}

fn observe_rsp(rsp: &Rsp, sp: &[u8], hash: &mut Sha256) {
    for r in rsp.gpr {
        hash.update(r.to_le_bytes());
    }
    hash.update(rsp.pc.to_le_bytes());
    hash.update(rsp.next_pc.to_le_bytes());
    hash.update([
        rsp.halted as u8,
        rsp.broke as u8,
        rsp.intbreak as u8,
        rsp.sstep as u8,
        rsp.interrupt as u8,
        rsp.semaphore as u8,
        rsp.sig,
    ]);
    observe(&rsp.vu, hash);
    hash.update(sp);
}

#[test]
fn a_random_run_of_the_whole_rsp_leaves_what_the_decoding_core_left() {
    let mut hash = Sha256::new();
    for seed in 1..=32 {
        let mut random = Random::new(seed);
        let mut sp: Vec<u8> = (0..0x2000).map(|_| random.next() as u8).collect();
        for word in sp[0x1000..].as_chunks_mut::<4>().0 {
            *word = any_instruction(&mut random).to_be_bytes();
        }
        let mut rdram = Rdram::from(
            (0..0x1000)
                .map(|_| random.next() as u8)
                .collect::<Vec<u8>>(),
        );
        let mut dp = Rdp::new();
        let mut rsp = Rsp::new();
        for step in 0..4096 {
            let mut env = Env {
                sp: &mut sp,
                rdram: &mut rdram,
                dp: &mut dp,
                dp_synced: false,
            };
            if rsp.halted {
                rsp.write_reg(4, 1, &mut env); // CLR_HALT
                rsp.set_pc(random.next() as u32);
            }
            rsp.tick(3, &mut env);
            if step % 256 == 0 {
                observe_rsp(&rsp, &sp, &mut hash);
            }
        }
        observe_rsp(&rsp, &sp, &mut hash);
    }
    assert_eq!(
        hex(hash),
        "fafeeef8fe14336b4c8c1c076dc79370ee2a602b5bd587060d3d97ca71d96568"
    );
}
