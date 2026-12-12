//! The vector unit's SIMD route (nr-99pa.12): [`execute`] runs an instruction it has a SIMD form
//! of and says so; [`Vu::execute_scalar`](super::vector::Vu::execute_scalar), the reference, runs
//! the rest.

use super::vector::Vu;

/// An instruction's fields: function, element (broadcast), VT, VS and VD.
#[allow(dead_code)]
fn fields(instr: u32) -> (u32, usize, usize, usize, usize) {
    (
        instr & 0x3F,
        (instr >> 21 & 0xF) as usize,
        (instr >> 16 & 31) as usize,
        (instr >> 11 & 31) as usize,
        (instr >> 6 & 31) as usize,
    )
}

/// For each element field, which lane of VT each lane reads.
#[allow(dead_code)]
const BROADCAST: [[u8; 8]; 16] = {
    let mut table = [[0; 8]; 16];
    let mut e = 0;
    while e < 16 {
        let mut i = 0;
        while i < 8 {
            table[e][i] = match e {
                0 | 1 => i,
                2 | 3 => (i & !1) | (e & 1),
                4..=7 => (i & !3) | (e & 3),
                _ => e & 7,
            } as u8;
            i += 1;
        }
        e += 1;
    }
    table
};

#[cfg(all(feature = "rsp-simd-wasm", target_arch = "wasm32"))]
mod wasm;
#[cfg(all(feature = "rsp-simd-wasm", target_arch = "wasm32"))]
pub(super) use wasm::execute;

#[cfg(all(
    feature = "rsp-simd-wide",
    not(all(feature = "rsp-simd-wasm", target_arch = "wasm32"))
))]
mod wide_route;
#[cfg(all(
    feature = "rsp-simd-wide",
    not(all(feature = "rsp-simd-wasm", target_arch = "wasm32"))
))]
pub(super) use wide_route::execute;

#[cfg(all(
    feature = "rsp-simd-fearless",
    not(feature = "rsp-simd-wide"),
    not(all(feature = "rsp-simd-wasm", target_arch = "wasm32"))
))]
mod fearless;
#[cfg(all(
    feature = "rsp-simd-fearless",
    not(feature = "rsp-simd-wide"),
    not(all(feature = "rsp-simd-wasm", target_arch = "wasm32"))
))]
pub(super) use fearless::execute;

#[cfg(all(
    feature = "rsp-simd-auto",
    not(feature = "rsp-simd-fearless"),
    not(feature = "rsp-simd-wide"),
    not(all(feature = "rsp-simd-wasm", target_arch = "wasm32"))
))]
mod auto;
#[cfg(all(
    feature = "rsp-simd-auto",
    not(feature = "rsp-simd-fearless"),
    not(feature = "rsp-simd-wide"),
    not(all(feature = "rsp-simd-wasm", target_arch = "wasm32"))
))]
pub(super) use auto::execute;

/// No route chosen: everything runs on the reference.
#[cfg(all(
    not(feature = "rsp-simd-auto"),
    not(feature = "rsp-simd-fearless"),
    not(feature = "rsp-simd-wide"),
    not(all(feature = "rsp-simd-wasm", target_arch = "wasm32"))
))]
pub(super) fn execute(_vu: &mut Vu, _instr: u32) -> bool {
    false
}
