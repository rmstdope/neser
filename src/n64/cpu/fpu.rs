//! CP1, the VR4300's floating-point unit (nr-qwhh.4).
//!
//! Thirty-two 64-bit registers (Status.FR = 1), or sixteen with the odd register naming the high
//! half of the even one (FR = 0), FCR0 (revision) and FCR31 (rounding mode, flags, enables,
//! causes, the compare bit and flush-to-zero). Arithmetic is computed in the host's `f64` and
//! rounded by hand to the mode in FCR31: Rust has no way to switch the host's rounding mode, so
//! each operation also computes how far its nearest result is from the exact one (an error-free
//! transformation) and steps one place the other way when the mode asks for it.
//!
//! The VR4300 implements only the common cases in hardware: a denormal or quiet-NaN operand, a
//! denormal result (unless flush-to-zero is on and nothing about underflow or inexact is enabled)
//! and an out-of-range conversion raise the *unimplemented operation* exception, which the console
//! expects software to emulate. The exception model follows ares' `interpreter-fpu.cpp`, the
//! reference named by the n64-hardware-research skill.

use crate::n64::cpu::Exception;

pub const FCR0: u32 = 0x0A00;
const FCR31_WRITE_MASK: u32 = 0x0183_FFFF;

const FLAG_SHIFT: u32 = 2;
const ENABLE_SHIFT: u32 = 7;
const CAUSE_SHIFT: u32 = 12;
const INEXACT: u32 = 1;
const UNDERFLOW: u32 = 2;
const OVERFLOW: u32 = 4;
const DIV_ZERO: u32 = 8;
const INVALID: u32 = 16;
const UNIMPLEMENTED: u32 = 32;
pub const COMPARE: u32 = 1 << 23;
const FLUSH: u32 = 1 << 24;

const QNAN_S: u32 = 0x7FBF_FFFF;
const QNAN_D: u64 = 0x7FF7_FFFF_FFFF_FFFF;

/// The format field of a COP1 instruction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fmt {
    S,
    D,
    W,
    L,
}

/// What an FPU operand is, as far as the time an operation takes depends on it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Zero,
    Subnormal,
    Normal { power_of_two: bool },
    Infinite,
    NaN,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Nearest,
    Zero,
    Up,
    Down,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Fpu {
    regs: [u64; 32],
    fcr31: u32,
}

impl Default for Fpu {
    fn default() -> Self {
        Self::new()
    }
}

/// A result before the exception rules: its bits, and what the rounding found.
struct Raw {
    bits: u64,
    inexact: bool,
    overflow: bool,
    /// The exact result is non-zero and smaller than the smallest normal number.
    tiny: bool,
    div_zero: bool,
    invalid: bool,
}

impl Raw {
    fn invalid(double: bool) -> Self {
        Self {
            invalid: true,
            ..Self::exact(if double { QNAN_D } else { QNAN_S as u64 })
        }
    }

    fn exact(bits: u64) -> Self {
        Self {
            bits,
            inexact: false,
            overflow: false,
            tiny: false,
            div_zero: false,
            invalid: false,
        }
    }
}

/// A binary operation on operands that are both finite or infinite numbers.
#[derive(Clone, Copy)]
enum Arith {
    Add,
    Sub,
    Mul,
    Div,
}

/// `x` as `m * 2^e` with an integer `m` (finite `x`, sign ignored).
fn decompose(x: f64) -> (u64, i32) {
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & ((1 << 52) - 1);
    if exp == 0 {
        (frac, -1074)
    } else {
        (frac | (1 << 52), exp - 1075)
    }
}

/// The remainder `a * b - p` of a finite product `p = fl(a * b)` when the fused multiply-add
/// could not give it because it underflowed (it came out 0): the smallest subnormal carrying
/// the remainder's sign, or 0 when the product is exact. Only the sign and whether it is zero
/// matter to the rounding. The comparison is done on the integer significands, so it is exact.
pub(super) fn mul_error_sign(a: f64, b: f64, p: f64) -> f64 {
    let (ma, ea) = decompose(a);
    let (mb, eb) = decompose(b);
    let (mp, ep) = decompose(p);
    let prod = ma as u128 * mb as u128; // |exact| = prod * 2^(ea + eb)
    let shift = ea + eb - ep; // |exact| = prod * 2^shift, in units of 2^ep; |p| = mp of them
    let exact_larger = if shift >= 0 {
        // prod << shift cannot overflow: the two are within one lsb of each other.
        let lhs = prod << shift.min(127);
        match lhs.cmp(&(mp as u128)) {
            std::cmp::Ordering::Equal => return 0.0,
            o => o == std::cmp::Ordering::Greater,
        }
    } else {
        let k = (-shift) as u32;
        let (q, rem) = if k >= 128 {
            (0, prod)
        } else {
            (prod >> k, prod & ((1u128 << k) - 1))
        };
        match q.cmp(&(mp as u128)) {
            std::cmp::Ordering::Equal if rem == 0 => return 0.0,
            std::cmp::Ordering::Equal => true,
            o => o == std::cmp::Ordering::Greater,
        }
    };
    let negative = a.is_sign_negative() != b.is_sign_negative();
    // e = exact - p: it has the product's sign when |exact| > |p|, else the opposite.
    let positive = exact_larger != negative;
    f64::from_bits(1).copysign(if positive { 1.0 } else { -1.0 })
}

fn next_up_d(x: f64) -> f64 {
    let b = x.to_bits();
    if x == 0.0 {
        f64::from_bits(1)
    } else if x > 0.0 {
        f64::from_bits(b + 1)
    } else {
        f64::from_bits(b - 1)
    }
}
fn next_down_d(x: f64) -> f64 {
    -next_up_d(-x)
}
fn next_up_s(x: f32) -> f32 {
    let b = x.to_bits();
    if x == 0.0 {
        f32::from_bits(1)
    } else if x > 0.0 {
        f32::from_bits(b + 1)
    } else {
        f32::from_bits(b - 1)
    }
}
fn next_down_s(x: f32) -> f32 {
    -next_up_s(-x)
}

/// Whether the exact result `r + e` is non-zero and smaller than the smallest normal number: the
/// VR4300 detects tininess before rounding.
fn tiny_before_rounding(r: f64, e: f64, min: f64) -> bool {
    let a = r.abs();
    (a < min && (r != 0.0 || e != 0.0)) || (a == min && e != 0.0 && ((e < 0.0) == (r > 0.0)))
}

/// Which way `x - n` points, given the nearest-rounded `n`: -1, 0 or +1.
fn sign_of(x: f64) -> i32 {
    if x > 0.0 {
        1
    } else if x < 0.0 {
        -1
    } else {
        0
    }
}

/// What `n`, the nearest representable result, becomes in `mode` when the exact result lies on
/// the side `s` of it (`s` = sign of exact - n).
fn directed(mode: Mode, negative: bool, s: i32) -> Option<bool> {
    // Some(true): step up; Some(false): step down; None: keep n.
    match mode {
        Mode::Nearest => None,
        Mode::Up => (s > 0).then_some(true),
        Mode::Down => (s < 0).then_some(false),
        Mode::Zero => {
            if negative {
                (s > 0).then_some(true)
            } else {
                (s < 0).then_some(false)
            }
        }
    }
}

/// Rounds the exact value `r + e` (r the nearest double, e the signed remainder) to a double.
fn round_d(r: f64, e: f64, mode: Mode, finite_inputs: bool) -> Raw {
    let min_normal = f64::MIN_POSITIVE;
    if r.is_infinite() {
        if !finite_inputs {
            return Raw::exact(r.to_bits());
        }
        let negative = r < 0.0;
        let bits = match (mode, negative) {
            (Mode::Zero, _) | (Mode::Up, true) | (Mode::Down, false) => {
                if negative { -f64::MAX } else { f64::MAX }.to_bits()
            }
            _ => r.to_bits(),
        };
        return Raw {
            overflow: true,
            inexact: true,
            ..Raw::exact(bits)
        };
    }
    let s = sign_of(e);
    let mut n = r;
    if let Some(up) = directed(mode, r < 0.0 || (r == 0.0 && r.is_sign_negative()), s) {
        n = if up { next_up_d(n) } else { next_down_d(n) };
    }
    let mut raw = Raw::exact(n.to_bits());
    raw.inexact = s != 0;
    raw.overflow = n.is_infinite();
    raw.tiny = tiny_before_rounding(r, e, min_normal);
    raw
}

/// Rounds the exact value `r + e` (computed in double) to a single.
fn round_s(r: f64, e: f64, mode: Mode, finite_inputs: bool) -> Raw {
    if r.is_infinite() || (r as f32).is_infinite() {
        let negative = r < 0.0;
        let inf = if negative {
            f32::NEG_INFINITY
        } else {
            f32::INFINITY
        };
        if r.is_infinite() && !finite_inputs {
            return Raw::exact(inf.to_bits() as u64);
        }
        let max = if negative { -f32::MAX } else { f32::MAX };
        let v = match (mode, negative) {
            (Mode::Zero, _) | (Mode::Up, true) | (Mode::Down, false) => max,
            _ => inf,
        };
        return Raw {
            overflow: true,
            inexact: true,
            ..Raw::exact(v.to_bits() as u64)
        };
    }
    let mut n = r as f32;
    let mut d = r - n as f64; // exact
    // A tie in the double result that the remainder `e` would have broken goes the way of `e`.
    if d != 0.0 && e != 0.0 && sign_of(e) == sign_of(d) {
        let neighbour = if d > 0.0 {
            next_up_s(n)
        } else {
            next_down_s(n)
        };
        if neighbour.is_finite() && (d.abs() * 2.0 == (neighbour as f64 - n as f64).abs()) {
            n = neighbour;
            d = r - n as f64;
        }
    }
    let s = if d != 0.0 { sign_of(d) } else { sign_of(e) };
    if let Some(up) = directed(mode, n < 0.0 || (n == 0.0 && n.is_sign_negative()), s) {
        n = if up { next_up_s(n) } else { next_down_s(n) };
    }
    let mut raw = Raw::exact(n.to_bits() as u64);
    raw.inexact = s != 0;
    raw.overflow = n.is_infinite();
    raw.tiny = tiny_before_rounding(r, e, f32::MIN_POSITIVE as f64);
    raw
}

fn round_to(is_double: bool, r: f64, e: f64, mode: Mode, finite: bool) -> Raw {
    if is_double {
        round_d(r, e, mode, finite)
    } else {
        round_s(r, e, mode, finite)
    }
}

impl Fpu {
    pub fn new() -> Self {
        Self {
            regs: [0; 32],
            fcr31: 0,
        }
    }

    pub fn fcr31(&self) -> u32 {
        self.fcr31
    }

    pub fn set_fcr31(&mut self, value: u32) {
        self.fcr31 = value & FCR31_WRITE_MASK;
    }

    /// CFC1: FCR0 and FCR31 read; every other control register reads as zero.
    pub fn control(&self, index: usize) -> u32 {
        match index {
            0 => FCR0,
            31 => self.fcr31,
            _ => 0,
        }
    }

    /// CTC1: only FCR31 is writable. `Err` when the new FCR31 holds a cause the enables or the
    /// unimplemented bit turn into an exception right away.
    pub fn write_control(&mut self, index: usize, value: u32) -> Result<(), Exception> {
        if index == 31 {
            self.set_fcr31(value);
            let cause = (self.fcr31 >> CAUSE_SHIFT) & 0x3F;
            let enable = (self.fcr31 >> ENABLE_SHIFT) & 0x1F;
            if cause & UNIMPLEMENTED != 0 || cause & enable != 0 {
                return Err(Exception::FloatingPoint);
            }
        }
        Ok(())
    }

    /// The register file as the instruction sees register `n` in the mode `fr`.
    fn slot(n: usize, fr: bool) -> usize {
        if fr { n } else { n & !1 }
    }

    pub fn raw(&self, n: usize) -> u64 {
        self.regs[n]
    }

    pub fn set_raw(&mut self, n: usize, value: u64) {
        self.regs[n] = value;
    }

    /// MFC1, LWC1's and SWC1's view: register `n` as a 32-bit word.
    pub fn word(&self, n: usize, fr: bool) -> u32 {
        if !fr && n & 1 == 1 {
            (self.regs[n & !1] >> 32) as u32
        } else {
            self.regs[n] as u32
        }
    }

    pub fn set_word(&mut self, n: usize, fr: bool, value: u32) {
        if !fr && n & 1 == 1 {
            let r = &mut self.regs[n & !1];
            *r = (*r & 0xFFFF_FFFF) | ((value as u64) << 32);
        } else {
            let r = &mut self.regs[n];
            *r = (*r & !0xFFFF_FFFF) | value as u64;
        }
    }

    /// DMFC1, LDC1 and SDC1's view: the whole 64-bit register (the even one of the pair in FR = 0).
    pub fn dword(&self, n: usize, fr: bool) -> u64 {
        self.regs[Self::slot(n, fr)]
    }

    pub fn set_dword(&mut self, n: usize, fr: bool, value: u64) {
        self.regs[Self::slot(n, fr)] = value;
    }

    fn mode(&self) -> Mode {
        match self.fcr31 & 3 {
            0 => Mode::Nearest,
            1 => Mode::Zero,
            2 => Mode::Up,
            _ => Mode::Down,
        }
    }

    fn enabled(&self, bit: u32) -> bool {
        (self.fcr31 >> ENABLE_SHIFT) & bit != 0
    }

    /// Records the exception `bit` in the cause field, and in the flags unless it is enabled.
    /// Returns whether it must be raised.
    fn note(&mut self, bit: u32) -> bool {
        self.fcr31 |= bit << CAUSE_SHIFT;
        if self.enabled(bit) {
            true
        } else {
            self.fcr31 |= bit << FLAG_SHIFT;
            false
        }
    }

    fn unimplemented(&mut self) -> Result<(), Exception> {
        self.fcr31 |= UNIMPLEMENTED << CAUSE_SHIFT;
        Err(Exception::FloatingPoint)
    }

    fn begin(&mut self) {
        self.fcr31 &= !(0x3F << CAUSE_SHIFT);
    }

    /// A 32-bit operand of an arithmetic instruction: in FR = 0 an odd register reads as the even
    /// one (unlike MFC1 and the loads, which see the upper half of the pair).
    fn operand_word(&self, n: usize, fr: bool) -> u32 {
        self.regs[Self::slot(n, fr)] as u32
    }

    fn src_s(&self, n: usize, fr: bool) -> f32 {
        f32::from_bits(self.operand_word(n, fr))
    }

    fn src_d(&self, n: usize, fr: bool) -> f64 {
        f64::from_bits(self.dword(n, fr))
    }

    fn read(&self, double: bool, n: usize, fr: bool) -> f64 {
        if double {
            self.src_d(n, fr)
        } else {
            self.src_s(n, fr) as f64
        }
    }

    /// The raw single-precision NaN `read` widened loses its payload; keep the check on the bits.
    fn nan_kind(&self, double: bool, n: usize, fr: bool) -> Option<bool> {
        let (is_nan, signalling) = if double {
            let b = self.dword(n, fr);
            (f64::from_bits(b).is_nan(), b & (1 << 51) != 0)
        } else {
            let b = self.operand_word(n, fr);
            (f32::from_bits(b).is_nan(), b & (1 << 22) != 0)
        };
        is_nan.then_some(signalling)
    }

    fn is_subnormal(&self, double: bool, n: usize, fr: bool) -> bool {
        if double {
            self.src_d(n, fr).is_subnormal()
        } else {
            self.src_s(n, fr).is_subnormal()
        }
    }

    /// The operand checks every arithmetic operation starts with.
    fn check_inputs(&mut self, double: bool, regs: &[(usize, bool)]) -> Result<(), Exception> {
        let mut quiet_or_sub = false;
        let mut signalling = false;
        for &(n, fr) in regs {
            match self.nan_kind(double, n, fr) {
                Some(true) => signalling = true,
                Some(false) => quiet_or_sub = true,
                None => {}
            }
            if self.is_subnormal(double, n, fr) {
                quiet_or_sub = true;
            }
        }
        if quiet_or_sub {
            return self.unimplemented();
        }
        if signalling && self.note(INVALID) {
            return Err(Exception::FloatingPoint);
        }
        Ok(())
    }

    /// Applies the exception rules to a rounded result and returns the bits to store.
    fn commit(&mut self, double: bool, raw: Raw) -> Result<u64, Exception> {
        let subnormal = if double {
            f64::from_bits(raw.bits).is_subnormal()
        } else {
            f32::from_bits(raw.bits as u32).is_subnormal()
        };
        let flush_ok =
            self.fcr31 & FLUSH != 0 && !self.enabled(UNDERFLOW) && !self.enabled(INEXACT);
        if (raw.tiny || subnormal) && !flush_ok {
            return self.unimplemented().map(|_| 0);
        }
        let mut raise = false;
        if raw.div_zero {
            raise |= self.note(DIV_ZERO);
        }
        if raw.inexact {
            raise |= self.note(INEXACT);
        }
        if raw.tiny || subnormal {
            raise |= self.note(UNDERFLOW);
            raise |= self.note(INEXACT);
        }
        if raw.overflow {
            raise |= self.note(OVERFLOW);
            raise |= self.note(INEXACT);
        }
        if raw.invalid {
            raise |= self.note(INVALID);
        }
        if raise {
            return Err(Exception::FloatingPoint);
        }
        let mut bits = raw.bits;
        if subnormal {
            bits = self.flush(double, bits);
        }
        let is_nan = if double {
            f64::from_bits(bits).is_nan()
        } else {
            f32::from_bits(bits as u32).is_nan()
        };
        if is_nan {
            bits = if double { QNAN_D } else { QNAN_S as u64 };
        }
        Ok(bits)
    }

    /// A subnormal result flushed by the rounding mode.
    fn flush(&self, double: bool, bits: u64) -> u64 {
        let negative = if double {
            bits >> 63 != 0
        } else {
            (bits >> 31) & 1 != 0
        };
        let min = if double { 1u64 << 52 } else { 1u64 << 23 };
        let sign = if double { 1u64 << 63 } else { 1u64 << 31 };
        let signed = |magnitude: u64| {
            if negative {
                magnitude | sign
            } else {
                magnitude
            }
        };
        match self.mode() {
            Mode::Nearest | Mode::Zero => signed(0),
            Mode::Up => {
                if negative {
                    signed(0)
                } else {
                    min
                }
            }
            Mode::Down => {
                if negative {
                    signed(min)
                } else {
                    0
                }
            }
        }
    }

    fn store(&mut self, double: bool, fd: usize, bits: u64) {
        // Results go to the named register, odd or not, and a single clears its upper half.
        self.regs[fd] = if double { bits } else { bits & 0xFFFF_FFFF };
    }

    /// ADD, SUB, MUL and DIV.
    fn binary(
        &mut self,
        op: Arith,
        double: bool,
        ft: usize,
        fs: usize,
        fd: usize,
        fr: bool,
    ) -> Result<(), Exception> {
        self.begin();
        // In FR = 0 only fs is paired: an odd ft names its own register.
        self.check_inputs(double, &[(fs, fr), (ft, true)])?;
        let (a, b) = (self.read(double, fs, fr), self.read(double, ft, true));
        let mode = self.mode();
        let finite = a.is_finite() && b.is_finite();
        let raw = match op {
            Arith::Add | Arith::Sub => {
                let b = if matches!(op, Arith::Sub) { -b } else { b };
                if a.is_infinite() && b.is_infinite() && a != b {
                    Raw::invalid(double)
                } else {
                    let s = a + b;
                    let bb = s - a;
                    let e = if s.is_finite() {
                        (a - (s - bb)) + (b - bb)
                    } else {
                        0.0
                    };
                    if s == 0.0
                        && e == 0.0
                        && !(a == 0.0 && b == 0.0 && a.is_sign_positive() == b.is_sign_positive())
                    {
                        // An exact zero sum of opposite signs is +0, or -0 rounding down.
                        let neg = mode == Mode::Down;
                        let z = if neg { -0.0f64 } else { 0.0 };
                        Raw::exact(if double {
                            z.to_bits()
                        } else {
                            (z as f32).to_bits() as u64
                        })
                    } else {
                        round_to(double, s, e, mode, finite)
                    }
                }
            }
            Arith::Mul => {
                if (a == 0.0 && b.is_infinite()) || (a.is_infinite() && b == 0.0) {
                    Raw::invalid(double)
                } else {
                    let p = a * b;
                    let mut e = if p.is_finite() { a.mul_add(b, -p) } else { 0.0 };
                    if e == 0.0 && p.is_finite() && a != 0.0 && b != 0.0 {
                        // The error may have underflowed: decide its sign exactly.
                        e = mul_error_sign(a, b, p);
                    }
                    round_to(double, p, e, mode, finite)
                }
            }
            Arith::Div => {
                if (a == 0.0 && b == 0.0) || (a.is_infinite() && b.is_infinite()) {
                    Raw::invalid(double)
                } else if b == 0.0 {
                    let negative = a.is_sign_negative() != b.is_sign_negative();
                    let inf = if negative {
                        f64::NEG_INFINITY
                    } else {
                        f64::INFINITY
                    };
                    Raw {
                        div_zero: true,
                        ..Raw::exact(if double {
                            inf.to_bits()
                        } else {
                            (inf as f32).to_bits() as u64
                        })
                    }
                } else {
                    let q = a / b;
                    let e = if q.is_finite() && b.is_finite() {
                        let rem = (-q).mul_add(b, a);
                        let e = rem / b;
                        if e == 0.0 && rem != 0.0 {
                            f64::from_bits(1).copysign(rem * b)
                        } else {
                            e
                        }
                    } else {
                        0.0
                    };
                    round_to(double, q, e, mode, finite)
                }
            }
        };
        let bits = self.commit(double, raw)?;
        self.store(double, fd, bits);
        Ok(())
    }

    fn sqrt(&mut self, double: bool, fs: usize, fd: usize, fr: bool) -> Result<(), Exception> {
        self.begin();
        self.check_inputs(double, &[(fs, fr)])?;
        let a = self.read(double, fs, fr);
        let raw = if a < 0.0 {
            Raw::invalid(double)
        } else if a == 0.0 || a.is_infinite() {
            let v = a.sqrt();
            Raw::exact(if double {
                v.to_bits()
            } else {
                (v as f32).to_bits() as u64
            })
        } else {
            let r = a.sqrt();
            let rem = (-r).mul_add(r, a);
            let e = if rem == 0.0 {
                0.0
            } else {
                sign_of(rem) as f64 * f64::from_bits(1).max(rem.abs() / (2.0 * r))
            };
            round_to(double, r, e, self.mode(), true)
        };
        let bits = self.commit(double, raw)?;
        self.store(double, fd, bits);
        Ok(())
    }

    /// ABS and NEG: they flip a bit but still trap on denormals and NaNs.
    fn sign_op(
        &mut self,
        double: bool,
        neg: bool,
        fs: usize,
        fd: usize,
        fr: bool,
    ) -> Result<(), Exception> {
        self.begin();
        self.check_inputs(double, &[(fs, fr)])?;
        let bits = if double {
            self.dword(fs, fr)
        } else {
            self.operand_word(fs, fr) as u64
        };
        let sign = if double { 1u64 << 63 } else { 1u64 << 31 };
        let mut bits = if neg { bits ^ sign } else { bits & !sign };
        let is_nan = if double {
            f64::from_bits(bits).is_nan()
        } else {
            f32::from_bits(bits as u32).is_nan()
        };
        if is_nan {
            bits = if double { QNAN_D } else { QNAN_S as u64 };
        }
        self.store(double, fd, bits);
        Ok(())
    }

    /// Rounds `x` to an integer in `mode`; (value, inexact).
    fn to_integer(x: f64, mode: Mode) -> (f64, bool) {
        let r = match mode {
            Mode::Nearest => {
                let r = x.round();
                if (x - x.trunc()).abs() == 0.5 && r % 2.0 != 0.0 {
                    r - x.signum()
                } else {
                    r
                }
            }
            Mode::Zero => x.trunc(),
            Mode::Up => x.ceil(),
            Mode::Down => x.floor(),
        };
        (r, r != x)
    }

    /// ROUND/TRUNC/CEIL/FLOOR/CVT to W or L from a single or double.
    fn convert_to_int(
        &mut self,
        double: bool,
        long: bool,
        mode: Mode,
        fs: usize,
        fd: usize,
        fr: bool,
    ) -> Result<(), Exception> {
        self.begin();
        let a = self.read(double, fs, fr);
        if self.nan_kind(double, fs, fr).is_some()
            || a.is_infinite()
            || self.is_subnormal(double, fs, fr)
        {
            return self.unimplemented();
        }
        let limit = if long {
            9007199254740992.0
        } else {
            2147483648.0
        };
        if a >= limit || if long { a <= -limit } else { a < -limit } {
            return self.unimplemented();
        }
        let (r, inexact) = Self::to_integer(a, mode);
        if !long && !(-2147483648.0..2147483648.0).contains(&r) {
            return self.unimplemented();
        }
        if inexact && self.note(INEXACT) {
            return Err(Exception::FloatingPoint);
        }
        if long {
            self.regs[fd] = r as i64 as u64;
        } else {
            self.store(false, fd, r as i32 as u32 as u64);
        }
        Ok(())
    }

    /// CVT.S.D, CVT.D.S, CVT.S.W, CVT.S.L, CVT.D.W and CVT.D.L.
    fn convert_to_float(
        &mut self,
        to_double: bool,
        from: Fmt,
        fs: usize,
        fd: usize,
        fr: bool,
    ) -> Result<(), Exception> {
        self.begin();
        let mode = self.mode();
        let raw = match from {
            Fmt::S | Fmt::D => {
                self.check_inputs(from == Fmt::D, &[(fs, fr)])?;
                let a = self.read(from == Fmt::D, fs, fr);
                if to_double {
                    Raw::exact(a.to_bits())
                } else {
                    round_s(a, 0.0, mode, a.is_finite())
                }
            }
            Fmt::W => {
                let v = self.operand_word(fs, fr) as i32 as i64;
                Self::int_to_float(v, to_double, mode)
            }
            Fmt::L => {
                let v = self.dword(fs, fr) as i64;
                if !(-(1i64 << 55)..(1i64 << 55)).contains(&v) {
                    return self.unimplemented();
                }
                Self::int_to_float(v, to_double, mode)
            }
        };
        let bits = self.commit(to_double, raw)?;
        self.store(to_double, fd, bits);
        Ok(())
    }

    fn int_to_float(v: i64, to_double: bool, mode: Mode) -> Raw {
        let r = v as f64;
        let e = (v as i128 - r as i128) as f64;
        round_to(to_double, r, e, mode, true)
    }

    /// C.cond.fmt. `cond` is the low four bits of the function field.
    fn compare(
        &mut self,
        double: bool,
        cond: u32,
        ft: usize,
        fs: usize,
        fr: bool,
    ) -> Result<(), Exception> {
        self.begin();
        let (a, b) = (self.read(double, fs, fr), self.read(double, ft, true));
        let unordered = a.is_nan() || b.is_nan();
        let signal_on_quiet = cond & 8 != 0;
        if unordered {
            let snan = |n: usize, fr: bool| self.nan_kind(double, n, fr) == Some(true);
            let invalid = if signal_on_quiet {
                true
            } else {
                snan(fs, fr) || snan(ft, true)
            };
            if invalid && self.note(INVALID) {
                return Err(Exception::FloatingPoint);
            }
            self.set_condition(cond & 1 != 0);
        } else {
            let hit = (cond & 4 != 0 && a < b) || (cond & 2 != 0 && a == b);
            self.set_condition(hit);
        }
        Ok(())
    }

    fn set_condition(&mut self, value: bool) {
        self.fcr31 = (self.fcr31 & !COMPARE) | if value { COMPARE } else { 0 };
    }

    pub fn condition(&self) -> bool {
        self.fcr31 & COMPARE != 0
    }

    /// Starts a BC1 instruction (clears the causes, like every other FPU instruction).
    pub fn begin_branch(&mut self) {
        self.begin();
    }

    /// What an operand is, for [`Self::cycles`].
    fn class(&self, double: bool, n: usize, fr: bool) -> Class {
        let (exp, fraction, max) = if double {
            let b = self.dword(n, fr);
            ((b >> 52) & 0x7FF, b & ((1 << 52) - 1), 0x7FF)
        } else {
            let b = u64::from(self.operand_word(n, fr));
            ((b >> 23) & 0xFF, b & 0x7F_FFFF, 0xFF)
        };
        match (exp, fraction) {
            (0, 0) => Class::Zero,
            (0, _) => Class::Subnormal,
            (e, 0) if e == max => Class::Infinite,
            (e, _) if e == max => Class::NaN,
            (_, f) => Class::Normal {
                power_of_two: f == 0,
            },
        }
    }

    /// The cycles COP1 operation `i` takes, read from its operands before it runs. nemu64-test's
    /// COP1 timing tests (measured on the console, nr-99pa.10.2): each operation has its latency,
    /// and one whose operands make the result trivial (a zero, infinity, NaN or subnormal, for MUL
    /// also a power of two or an underflow that is not trapped) takes 2. A conversion to an
    /// integer is trivial only for an input it cannot convert at all. The cost is spent whether
    /// or not the operation then raises an exception.
    pub fn cycles(&self, i: u32, fr: bool) -> u64 {
        let (ft, fs) = (((i >> 16) & 31) as usize, ((i >> 11) & 31) as usize);
        let funct = i & 63;
        let double = match (i >> 21) & 31 {
            16 => false,
            17 => true,
            // CVT.S and CVT.D from a word or a long: trivial for zero and for a long too large.
            20 if matches!(funct, 0x20 | 0x21) => {
                return if self.operand_word(fs, fr) == 0 { 2 } else { 5 };
            }
            21 if matches!(funct, 0x20 | 0x21) => {
                let v = self.dword(fs, fr) as i64;
                return if v == 0 || !(-(1i64 << 55)..(1i64 << 55)).contains(&v) {
                    2
                } else {
                    5
                };
            }
            _ => return 1,
        };
        let (a, b) = (self.class(double, fs, fr), self.class(double, ft, fr));
        let normal = |c: Class| matches!(c, Class::Normal { .. });
        let power_of_two = |c: Class| matches!(c, Class::Normal { power_of_two: true });
        match funct {
            0x00 | 0x01 if normal(a) && normal(b) => 3,
            0x02 if normal(a) && normal(b) && !power_of_two(a) && !power_of_two(b) => {
                let p = (self.read(double, fs, fr) * self.read(double, ft, fr)).abs();
                let min = if double {
                    f64::MIN_POSITIVE
                } else {
                    f32::MIN_POSITIVE as f64
                };
                match (p < min && !self.enabled(UNDERFLOW), double) {
                    (true, _) => 2,
                    (false, false) => 5,
                    (false, true) => 8,
                }
            }
            0x03 if normal(a) && normal(b) => {
                if double {
                    58
                } else {
                    29
                }
            }
            0x04 if normal(a) && self.read(double, fs, fr) > 0.0 => {
                if double {
                    58
                } else {
                    29
                }
            }
            0x00..=0x04 => 2,
            // ROUND, TRUNC, CEIL and FLOOR to .L (0x08..=0x0B) and .W, and CVT.W and CVT.L.
            0x08..=0x0F | 0x24 | 0x25 => {
                let long = matches!(funct, 0x08..=0x0B | 0x25);
                let limit = if long {
                    9007199254740992.0
                } else {
                    4294967296.0
                };
                match a {
                    Class::Subnormal | Class::Infinite | Class::NaN => 2,
                    _ if self.read(double, fs, fr).abs() >= limit => 2,
                    _ => 5,
                }
            }
            0x20 if double => 2, // CVT.S.D
            _ => 1,
        }
    }

    /// One COP1 arithmetic, convert or compare instruction (`i` is the whole word).
    pub fn execute(&mut self, i: u32, fr: bool) -> Result<(), Exception> {
        let fmt = match (i >> 21) & 31 {
            16 => Fmt::S,
            17 => Fmt::D,
            20 => Fmt::W,
            21 => Fmt::L,
            _ => {
                self.begin();
                return self.unimplemented();
            }
        };
        let (ft, fs, fd) = (
            ((i >> 16) & 31) as usize,
            ((i >> 11) & 31) as usize,
            ((i >> 6) & 31) as usize,
        );
        let funct = i & 63;
        let double = fmt == Fmt::D;
        let float = matches!(fmt, Fmt::S | Fmt::D);
        let unimpl = |this: &mut Self| {
            this.begin();
            this.unimplemented()
        };
        match funct {
            0x00..=0x03 if float => {
                let op = [Arith::Add, Arith::Sub, Arith::Mul, Arith::Div][funct as usize];
                self.binary(op, double, ft, fs, fd, fr)
            }
            0x04 if float => self.sqrt(double, fs, fd, fr),
            0x05 if float => self.sign_op(double, false, fs, fd, fr),
            // MOV is the one FPU operation that leaves the cause bits alone.
            0x06 if float => {
                let v = self.dword(fs, fr);
                self.regs[fd] = v;
                Ok(())
            }
            0x07 if float => self.sign_op(double, true, fs, fd, fr),
            0x08..=0x0F if float => {
                let mode = [Mode::Nearest, Mode::Zero, Mode::Up, Mode::Down][(funct & 3) as usize];
                self.convert_to_int(double, funct < 0x0C, mode, fs, fd, fr)
            }
            0x20 if fmt != Fmt::S => self.convert_to_float(false, fmt, fs, fd, fr),
            0x21 if fmt != Fmt::D => self.convert_to_float(true, fmt, fs, fd, fr),
            0x24 if float => self.convert_to_int(double, false, self.mode(), fs, fd, fr),
            0x25 if float => self.convert_to_int(double, true, self.mode(), fs, fd, fr),
            0x30..=0x3F if float => self.compare(double, funct & 15, ft, fs, fr),
            _ => unimpl(self),
        }
    }
}
