//! The VR4300's TLB: 32 dual (even/odd page) entries and virtual-to-physical translation for the
//! 32-bit and 64-bit address spaces (n64brew `VR4300`, NEC VR4300 user's manual, TLB chapter).

use super::Exception;
use super::cp0::Cp0;

#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct TlbEntry {
    /// PageMask bits 24:13.
    mask: u32,
    /// EntryHi as written (VPN2, region, ASID).
    hi: u64,
    lo0: u32,
    lo1: u32,
    global: bool,
}

const REGION_VPN_MASK: u64 = 0xC000_00FF_FFFF_E000;

impl TlbEntry {
    /// What the boot code leaves: entries whose page (in kseg0, which is never translated) no
    /// access can match, so every mapped access misses.
    pub fn unmapped() -> Self {
        Self {
            hi: 0xFFFF_FFFF_8000_0000,
            ..Self::default()
        }
    }

    fn vpn2(&self) -> u64 {
        self.hi & REGION_VPN_MASK & !((self.mask as u64) | 0x1FFF)
    }

    fn asid(&self) -> u64 {
        self.hi & 0xFF
    }

    fn matches(&self, vaddr: u64, asid: u64) -> bool {
        (vaddr & REGION_VPN_MASK & !((self.mask as u64) | 0x1FFF)) == self.vpn2()
            && (self.global || self.asid() == asid)
    }
}

impl Cp0 {
    /// TLBWI/TLBWR: writes EntryHi, EntryLo0/1 and PageMask into entry `index`.
    pub fn tlb_write(&mut self, index: usize) {
        let g = (self.entry_lo0 & self.entry_lo1 & 1) != 0;
        // Only the upper bit of each pair of mask bits counts, and stands for both.
        let high = self.page_mask & 0x0155_4000;
        self.tlb[index & 31] = TlbEntry {
            mask: high | (high >> 1),
            hi: self.entry_hi,
            lo0: self.entry_lo0 as u32,
            lo1: self.entry_lo1 as u32,
            global: g,
        };
    }

    /// TLBR: loads entry `Index` into the EntryHi, EntryLo and PageMask registers.
    pub fn tlb_read(&mut self) {
        let e = self.tlb[(self.index & 31) as usize];
        self.page_mask = e.mask;
        self.entry_hi = e.hi & REGION_VPN_MASK & !((e.mask as u64) | 0x1FFF) | e.asid();
        self.entry_lo0 = (e.lo0 as u64 & 0x03FF_FFFE) | e.global as u64;
        self.entry_lo1 = (e.lo1 as u64 & 0x03FF_FFFE) | e.global as u64;
    }

    /// TLBP: looks EntryHi up and sets Index (P set on a miss).
    pub fn tlb_probe(&mut self) {
        let asid = self.entry_hi & 0xFF;
        match (0..32).find(|&n| self.tlb[n].matches(self.entry_hi, asid)) {
            Some(n) => self.index = n as u32,
            None => self.index = 0x8000_0000,
        }
    }

    /// Virtual to physical, and whether the access goes through the caches. Faults are returned
    /// with their TLB side effects not yet applied: the
    /// CPU does that when it delivers the exception (it needs `&mut`).
    #[inline]
    pub fn translate(&self, vaddr: u64, store: bool) -> Result<(u32, bool), Exception> {
        // The segment every program but a TLB test spends its time in: kseg0 and kseg1 (also
        // ckseg0/1 in 64-bit mode), unmapped, the physical address its low 29 bits.
        let low = vaddr as u32;
        if (0x8000_0000..0xC000_0000).contains(&low)
            && vaddr as i32 as i64 as u64 == vaddr
            && self.kernel_mode()
        {
            return Ok((low & 0x1FFF_FFFF, low < 0xA000_0000));
        }
        self.translate_segment(vaddr, store)
    }

    /// Every other segment and mode.
    #[inline(never)]
    fn translate_segment(&self, vaddr: u64, store: bool) -> Result<(u32, bool), Exception> {
        let address_error = Exception::AddressError { vaddr, store };
        let kernel = self.kernel_mode();
        let supervisor = self.supervisor_mode();
        let wide = self.addressing_64();
        // Which privilege levels may use a segment: (kernel, supervisor, user).
        let mapped;
        if !wide {
            if vaddr as i32 as i64 as u64 != vaddr {
                return Err(address_error);
            }
            let low = vaddr as u32;
            match low {
                0..=0x7FFF_FFFF => mapped = true,
                0x8000_0000..=0xBFFF_FFFF => {
                    return if kernel {
                        Ok((low & 0x1FFF_FFFF, low < 0xA000_0000))
                    } else {
                        Err(address_error)
                    };
                }
                0xC000_0000..=0xDFFF_FFFF => {
                    if !(kernel || supervisor) {
                        return Err(address_error);
                    }
                    mapped = true;
                }
                _ => {
                    if !kernel {
                        return Err(address_error);
                    }
                    mapped = true;
                }
            }
        } else if vaddr < 0x100_0000_0000 {
            mapped = true;
        } else if (0x4000_0000_0000_0000..0x4000_0100_0000_0000).contains(&vaddr) {
            if !(kernel || supervisor) {
                return Err(address_error);
            }
            mapped = true;
        } else if (0x8000_0000_0000_0000..0xC000_0000_0000_0000).contains(&vaddr) {
            // xkphys: unmapped, the physical address is the low 32 bits.
            if !kernel || (vaddr >> 32) & 0x07FF_FFFF != 0 {
                return Err(address_error);
            }
            // Bits 61:59 are the cache attribute: 2 is uncached.
            return Ok((vaddr as u32, (vaddr >> 59) & 7 != 2));
        } else if (0xC000_0000_0000_0000..0xC000_00FF_8000_0000).contains(&vaddr) {
            if !kernel {
                return Err(address_error);
            }
            mapped = true;
        } else if vaddr >= 0xFFFF_FFFF_8000_0000 {
            let low = vaddr as u32;
            match low {
                0x8000_0000..=0xBFFF_FFFF => {
                    return if kernel {
                        Ok((low & 0x1FFF_FFFF, low < 0xA000_0000))
                    } else {
                        Err(address_error)
                    };
                }
                0xC000_0000..=0xDFFF_FFFF => {
                    if !(kernel || supervisor) {
                        return Err(address_error);
                    }
                    mapped = true;
                }
                _ => {
                    if !kernel {
                        return Err(address_error);
                    }
                    mapped = true;
                }
            }
        } else {
            return Err(address_error);
        }
        debug_assert!(mapped);
        self.lookup(vaddr, store, wide)
    }

    fn lookup(&self, vaddr: u64, store: bool, xtlb: bool) -> Result<(u32, bool), Exception> {
        let asid = self.entry_hi & 0xFF;
        let Some(e) = self.tlb.iter().find(|e| e.matches(vaddr, asid)) else {
            return Err(Exception::TlbMiss { vaddr, store, xtlb });
        };
        let page = ((e.mask as u64 >> 1) | 0xFFF) + 1;
        let lo = if vaddr & page != 0 { e.lo1 } else { e.lo0 };
        if lo & 2 == 0 {
            return Err(Exception::TlbInvalid { vaddr, store });
        }
        if store && lo & 4 == 0 {
            return Err(Exception::TlbModified { vaddr });
        }
        let frame = ((lo >> 6) as u64) << 12;
        let paddr = ((frame & !(page - 1)) | (vaddr & (page - 1))) as u32;
        // The C field: 2 is uncached.
        Ok((paddr, (lo >> 3) & 7 != 2))
    }
}
