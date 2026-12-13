//! The simulated boot: what the PIF boot ROM and the cartridge's IPL3 leave behind, without
//! running either, so a game starts with no boot file.
//!
//! Specification: n64brew `PIF-NUS` ("Console startup"), `Initial Program Load` and `RDRAM` (the
//! memory size word). IPL3 initialises RDRAM, DMAs the first mebibyte of the cartridge after the
//! header (from ROM offset 0x1000) to the entry point of the header, clears itself and jumps there.
//! The wiki leaves the registers each IPL3 variant ends with as "details to be added": the values
//! below are implementation-backed (what Project64 and mupen64plus leave for the CIC-6102, which
//! 88% of cartridges carry), and are given for the CIC-6102 only; the other CICs keep the
//! 6102's registers with their own seed, stack and return address, which is what games observe.

use crate::n64::cartridge::Cic;
use crate::n64::system::{N64, RDRAM_SIZE};

/// How much of the cartridge IPL3 copies: one mebibyte after the first 0x1000 bytes.
pub const BOOT_COPY_LEN: usize = 0x10_0000;
const BOOT_COPY_FROM: usize = 0x1000;

/// Status after the Nintendo IPL3: CU1 and the FR bit, the 64-bit addressing bits (KX, SX, UX),
/// ERL and BEV cleared; bit 20 (SR) as the boot leaves it (measured by Krom's CPUTest ROMs).
pub const STATUS_AFTER_BOOT: u32 = 0x2410_00E0;
/// The boot's own coprocessor-unusable exceptions leave CE = 3 behind in Cause.
pub const CAUSE_AFTER_BOOT: u32 = 0x3000_0000;

/// Boots `n64`: sets RDRAM, DMEM, the registers and CP0, and starts the CPU at the entry point.
///
/// A cartridge whose boot code is not one of Nintendo's and which has an ELF file appended after
/// it (every libdragon ROM) carries libdragon's open IPL3, so it is booted the way that one does:
/// [`boot_elf`].
pub fn simulate_boot(n64: &mut N64) {
    if !n64.bus.cartridge.has_nintendo_ipl3()
        && let Some(elf) = find_elf(n64.bus.cartridge.rom())
    {
        boot_elf(n64, elf);
        return;
    }
    let cart = n64.bus.cartridge.clone();
    let header = cart.header();
    let rom = cart.rom();

    // IPL3 copies the first mebibyte after the header to the entry point (physical address), which
    // the 6103's and 6106's IPL3 first move down by a fixed amount.
    let entry = header.entry.wrapping_sub(cart.cic().entry_offset());
    let phys = (entry & 0x1FFF_FFFF) as usize;
    let len = rom
        .len()
        .saturating_sub(BOOT_COPY_FROM)
        .min(BOOT_COPY_LEN)
        .min(RDRAM_SIZE.saturating_sub(phys));
    if len > 0 {
        n64.bus
            .rdram
            .copy_from_be(phys, &rom[BOOT_COPY_FROM..BOOT_COPY_FROM + len]);
    }

    // The boot information the console leaves at the bottom of RDRAM.
    let pal = cart.is_pal();
    let mut info = |at: u32, value: u32| {
        n64.bus.rdram.write32(at as usize, value);
    };
    info(0x300, if pal { 0 } else { 1 }); // osTvType: 0 PAL, 1 NTSC
    info(0x304, 0); // osRomType: cartridge
    info(0x308, 0xB000_0000); // osRomBase
    info(0x30C, 0); // osResetType: cold boot
    info(0x310, 0); // osCicId (libultra fills it in)
    info(0x314, 0); // osVersion
    // The amount of RDRAM, where IPL3 writes it (n64brew `RDRAM`): 0x800003F0 for the 6105.
    info(mem_size_address(cart.cic()), RDRAM_SIZE as u32);

    // PI domain 1 timing, from the header's first word as IPL2 programs it.
    let timing = header.pi_timing;
    n64.bus.pi.dom1.lat = timing & 0xFF;
    n64.bus.pi.dom1.pwd = (timing >> 8) & 0xFF;
    n64.bus.pi.dom1.pgs = (timing >> 16) & 0xF;
    n64.bus.pi.dom1.rls = (timing >> 20) & 3;

    let cpu = &mut n64.cpu;
    let sign = |v: u32| v as i32 as i64 as u64;
    let seed = cart.cic().seed() as u64;
    // The CIC-6102 register file (implementation-backed, see the module comment).
    let regs: [(usize, u64); 20] = [
        (1, 1),
        (2, 0x0EBD_A536),
        (3, 0x0EBD_A536),
        (4, 0xA536),
        (5, sign(0xC0F1_D859)),
        (6, sign(0xA400_1F0C)),
        (7, sign(0xA400_1F08)),
        (8, 0xC0),
        (10, 0x40),
        (11, sign(0xA400_0040)),
        (12, sign(0xED10_D0B3)),
        (13, 0x1402_A4CC),
        (14, 0x2DE1_08EA),
        (15, 0x3103_E121),
        (20, if pal { 0 } else { 1 }), // s4: TV type
        (21, 0),                       // s5: reset type
        (22, seed),                    // s6: the CIC seed
        (23, 6),                       // s7
        (25, sign(0xD73F_2993)),
        (29, sign(0xA400_1FF0)),
    ];
    for (n, v) in regs {
        cpu.set_gpr(n, v);
    }
    cpu.set_gpr(31, sign(0xA400_1554));
    cpu.cp0_mut()
        .write(crate::n64::cpu::cp0::STATUS, STATUS_AFTER_BOOT as u64);
    cpu.cp0_mut().set_cause_raw(CAUSE_AFTER_BOOT);
    cpu.reset_to(sign(entry));
}

/// Where IPL3 stores the RDRAM size: 0x80000318, or 0x800003F0 for the 6105 (n64brew `RDRAM`).
fn mem_size_address(cic: Cic) -> u32 {
    if cic == Cic::Nus6105 { 0x3F0 } else { 0x318 }
}

const ELF_MAGIC: &[u8] = &[0x7F, b'E', b'L', b'F'];
const PT_LOAD: u32 = 1;
/// The program header libdragon's `n64elfcompress` adds for the decompression function.
const PT_N64_DECOMP: u32 = 0x64E3_6341;
/// Set in the flags of a segment `n64elfcompress` compressed.
const PF_N64_COMPRESSED: u32 = 0x1000;
/// Where the decompressor's `jr ra` lands: never fetched, the run stops on arriving.
const DECOMP_RETURN: u64 = 0xFFFF_FFFF_A400_0FF0;
/// Where the CPU lands on a general exception while BEV is clear.
const EXCEPTION_VECTOR: u64 = 0xFFFF_FFFF_8000_0180;
/// The most instructions a decompressor may take before the boot gives up on it: a base, and so
/// many for each compressed byte (Shrinkler, the slowest, takes a few hundred).
const DECOMP_STEPS_BASE: u64 = 10_000_000;
const DECOMP_STEPS_PER_BYTE: u64 = 2_000;

/// Where libdragon's IPL3 finds the ELF: the first 256-byte-aligned offset from 0x1000 holding its
/// magic (libdragon `boot/loader.c`, stage 2).
fn find_elf(rom: &[u8]) -> Option<usize> {
    (0x1000..rom.len().saturating_sub(3))
        .step_by(0x100)
        .find(|&at| &rom[at..at + 4] == ELF_MAGIC)
}

/// libdragon's IPL3, simulated: loads each PT_LOAD segment of the big-endian ELF at `elf` to its
/// virtual address, clears the rest of RDRAM, leaves its boot flags at the start of DMEM (RDRAM size,
/// TV type, where the ELF is in the ROM), points the stack at the end of RDRAM and jumps to the
/// ELF's entry. A compressed segment (libdragon's `n64elfcompress`: lz4, aplib or shrinkler) is
/// decompressed by the function the ELF itself carries, run on the emulated CPU.
fn boot_elf(n64: &mut N64, elf: usize) {
    let rom = n64.bus.cartridge.rom().to_vec();
    // A damaged ELF reads as zeros past the end of the ROM rather than stopping the run.
    let be32 = |at: usize| {
        rom.get(at..at + 4)
            .map_or(0, |b| u32::from_be_bytes(b.try_into().unwrap()))
    };
    let be16 = |at: usize| {
        rom.get(at..at + 2)
            .map_or(0, |b| u16::from_be_bytes(b.try_into().unwrap()))
    };
    let elf64 = rom.get(elf + 4) == Some(&2);
    let (phentsize, phoff, phnum, entry) = if elf64 {
        (
            0x38,
            be32(elf + 0x24) as usize,
            be16(elf + 0x38) as usize,
            be32(elf + 0x1C),
        )
    } else {
        (
            0x20,
            be32(elf + 0x1C) as usize,
            be16(elf + 0x2C) as usize,
            be32(elf + 0x18),
        )
    };
    // The decompression function a PT_N64_DECOMP segment carries, once loaded.
    let mut decomp: Option<u32> = None;
    for i in 0..phnum {
        let ph = elf + phoff + i * phentsize;
        if ph + phentsize > rom.len() {
            break;
        }
        // (type, offset, vaddr, paddr, filesz, flags): the 32-bit and the 64-bit layouts differ.
        let (kind, offset, mut vaddr, paddr, size, flags) = if elf64 {
            (
                be32(ph),
                be32(ph + 0x0C),
                be32(ph + 0x14),
                be32(ph + 0x1C),
                be32(ph + 0x24),
                be32(ph + 4),
            )
        } else {
            (
                be32(ph),
                be32(ph + 4),
                be32(ph + 8),
                be32(ph + 0x0C),
                be32(ph + 0x10),
                be32(ph + 0x18),
            )
        };
        let is_decomp = kind == PT_N64_DECOMP;
        if (kind != PT_LOAD && !is_decomp) || size == 0 {
            continue;
        }
        // A segment larger than RDRAM is damage: nothing could load or run it.
        if size as usize > RDRAM_SIZE - 0x2000 {
            continue;
        }
        if is_decomp && vaddr == 0 {
            // The decompressor goes where IPL3 puts it: on its own stack, below the program's.
            vaddr = 0x8000_0000 | (RDRAM_SIZE as u32 - 0x1000 - ((size + 7) & !7));
        }
        let (from, to) = (elf + offset as usize, (vaddr & 0x1FFF_FFFF) as usize);
        // An odd size is loaded one byte longer: IPL3 asks the PI for an even length for every
        // segment (a compressed one may not be padded).
        let len = (size as usize + (size as usize & 1))
            .min(rom.len().saturating_sub(from))
            .min(RDRAM_SIZE.saturating_sub(to));
        if len > 0 {
            n64.bus.rdram.copy_from_be(to, &rom[from..from + len]);
        }
        if is_decomp {
            decomp = Some(vaddr);
        } else if flags & PF_N64_COMPRESSED != 0
            && let Some(function) = decomp
        {
            decompress_segment(n64, function, vaddr, size, paddr);
        }
    }
    // IPL3 ends by clearing the caches, so the program starts from a pristine state.
    n64.cpu.flush_caches(&mut n64.bus);
    for n in 1..32 {
        n64.cpu.set_gpr(n, 0);
    }

    let tv = if n64.bus.cartridge.is_pal() { 0 } else { 1 };
    let mut flags =
        |at: usize, v: u32| n64.bus.sp_mem[at..at + 4].copy_from_slice(&v.to_be_bytes());
    flags(0, RDRAM_SIZE as u32);
    flags(8, tv << 16);
    flags(12, (0x1000_0000 + elf as u32) << 8);

    let cpu = &mut n64.cpu;
    cpu.set_gpr(29, 0xFFFF_FFFF_8000_0000 | (RDRAM_SIZE as u64 - 0x10));
    cpu.cp0_mut()
        .write(crate::n64::cpu::cp0::STATUS, ELF_STATUS_AFTER_BOOT as u64);
    cpu.cp0_mut().set_cause_raw(CAUSE_AFTER_BOOT);
    cpu.reset_to(entry as i32 as i64 as u64);
}

/// Runs libdragon's decompression function over the segment the boot has just loaded at `vaddr`
/// (`size` bytes), writing the result to `paddr`, then clears what is left of the compressed data
/// outside the result, as IPL3 does. The function is called as `int f(void *in, int size, void
/// *out)`; it races the PI DMA IPL3 starts by reading the DMA's progress, which here has finished.
fn decompress_segment(n64: &mut N64, function: u32, vaddr: u32, size: u32, paddr: u32) {
    let sign = |v: u32| v as i32 as i64 as u64;
    let dma_end = vaddr.wrapping_add(size + (size & 1) + 7) & !7;
    n64.bus.pi.write(0x0460_0000, dma_end);
    n64.cpu.reset_to(sign(function));
    n64.cpu.set_gpr(4, sign(vaddr));
    n64.cpu.set_gpr(5, size as u64);
    n64.cpu.set_gpr(6, sign(paddr));
    n64.cpu.set_gpr(29, sign(function & !0xF));
    n64.cpu.set_gpr(31, DECOMP_RETURN);
    n64.cpu
        .cp0_mut()
        .write(crate::n64::cpu::cp0::STATUS, ELF_STATUS_AFTER_BOOT as u64);
    let budget = DECOMP_STEPS_BASE + u64::from(size) * DECOMP_STEPS_PER_BYTE;
    let mut steps = 0;
    // A decompressor that faults has no result to wait for.
    while n64.cpu.pc() != DECOMP_RETURN && n64.cpu.pc() != EXCEPTION_VECTOR && steps < budget {
        n64.cpu.step(&mut n64.bus);
        steps += 1;
    }
    // None of this takes the machine any time.
    n64.bus.discard_elapsed();
    let dec_size = n64.cpu.gpr(2) as u32;
    // The decompressed bytes must be in RDRAM, not in the data cache, before the leftover
    // compressed bytes are cleared.
    n64.cpu.flush_caches(&mut n64.bus);

    let (paddr_end, vaddr_end) = (paddr.wrapping_add(dec_size), vaddr.wrapping_add(size));
    let clear = if vaddr < paddr {
        Some((vaddr, vaddr_end.min(paddr)))
    } else if vaddr_end > paddr_end {
        Some((vaddr.max(paddr_end), vaddr_end))
    } else {
        None
    };
    if let Some((a, b)) = clear {
        let (a, b) = ((a & 0x1FFF_FFFF) as usize, (b & 0x1FFF_FFFF) as usize);
        if a < b && b <= RDRAM_SIZE {
            n64.bus.rdram.fill(a..b, 0);
        }
    }
}

/// Status after libdragon's IPL3: CU0, CU1 and FR, no 64-bit addressing.
pub const ELF_STATUS_AFTER_BOOT: u32 = 0x3400_0000;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::n64::bus::Bus;
    use crate::n64::cartridge::Cartridge;

    fn image(entry: u32, size: usize, region: u8) -> Vec<u8> {
        let mut rom = vec![0u8; size];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        rom[0x08..0x0C].copy_from_slice(&entry.to_be_bytes());
        rom[0x3E] = region;
        for (i, b) in rom[0x1000..].iter_mut().enumerate() {
            *b = (i % 251) as u8 + 1;
        }
        rom
    }

    fn booted(rom: &[u8]) -> N64 {
        let mut n64 = N64::new(Cartridge::from_bytes(rom).unwrap());
        simulate_boot(&mut n64);
        n64
    }

    #[test]
    fn boot_copies_first_mebibyte_after_the_header_to_the_entry_point_and_jumps() {
        let rom = image(0x8000_0400, 0x20_0000, b'E');
        let n64 = booted(&rom);
        assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_8000_0400);
        assert_eq!(n64.bus.rdram.be(0x400..0x500), &rom[0x1000..0x1100]);
        // The copy is one mebibyte: the byte after it is untouched.
        assert_eq!(
            n64.bus.rdram.be(0x400 + 0xF_FFFC..0x400 + 0x10_0000),
            &rom[0x1000 + 0xF_FFFC..0x1000 + 0x10_0000]
        );
        assert_eq!(n64.bus.rdram.get8(0x400 + 0x10_0000).unwrap(), 0);
    }

    #[test]
    fn boot_copies_a_short_rom_whole_and_stops() {
        let rom = image(0x8000_0400, 0x2000, b'E');
        let n64 = booted(&rom);
        assert_eq!(n64.bus.rdram.be(0x400..0x1400), &rom[0x1000..0x2000]);
        assert_eq!(n64.bus.rdram.get8(0x1400).unwrap(), 0);
    }

    #[test]
    fn boot_jumps_to_the_headers_entry_wherever_it_is() {
        let n64 = booted(&image(0x8010_2718, 0x4000, b'E'));
        assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_8010_2718);
        assert_eq!(n64.bus.rdram.get8(0x10_2718).unwrap(), 1);
    }

    #[test]
    fn boot_leaves_the_registers_ipl3_leaves_for_cic_6102() {
        let n64 = booted(&image(0x8000_0400, 0x2000, b'E'));
        assert_eq!(n64.cpu.gpr(29), 0xFFFF_FFFF_A400_1FF0, "sp");
        assert_eq!(n64.cpu.gpr(31), 0xFFFF_FFFF_A400_1554, "ra");
        assert_eq!(n64.cpu.gpr(22), 0x3F, "s6 is the CIC seed");
        assert_eq!(n64.cpu.gpr(20), 1, "s4 is the TV type");
        assert_eq!(n64.cpu.gpr(21), 0, "s5 is the reset type");
        assert_eq!(n64.cpu.gpr(11), 0xFFFF_FFFF_A400_0040, "t3");
        assert_eq!(n64.cpu.gpr(0), 0);
    }

    #[test]
    fn boot_leaves_cp0_ready_for_the_fpu_and_64_bit_addressing() {
        let n64 = booted(&image(0x8000_0400, 0x2000, b'E'));
        let status = n64.cpu.cp0().status();
        assert_eq!(status, STATUS_AFTER_BOOT);
        assert_ne!(status & (1 << 29), 0, "CU1");
        assert_ne!(status & (1 << 26), 0, "FR");
        assert_eq!(status & (1 << 2), 0, "ERL is cleared");
    }

    #[test]
    fn boot_stores_rdram_size_and_tv_type() {
        let mut ntsc = booted(&image(0x8000_0400, 0x2000, b'E'));
        assert_eq!(ntsc.bus.read32(0x318), 0x80_0000, "osMemSize");
        assert_eq!(ntsc.bus.read32(0x300), 1, "NTSC");
        let mut pal = booted(&image(0x8000_0400, 0x2000, b'P'));
        assert_eq!(pal.bus.read32(0x300), 0, "PAL");
        assert_eq!(pal.cpu.gpr(20), 0);
    }

    #[test]
    fn boot_programs_the_pi_domain_from_the_header() {
        let n64 = booted(&image(0x8000_0400, 0x2000, b'E'));
        let d = n64.bus.pi.dom1;
        assert_eq!((d.lat, d.pwd, d.pgs, d.rls), (0x40, 0x12, 7, 3));
    }

    #[test]
    fn boot_needs_no_pif_file() {
        // A console is made from the cartridge alone and boots; nothing is read from disk.
        let mut n64 = booted(&image(0x8000_0400, 0x2000, b'E'));
        n64.step();
        assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_8000_0404);
    }

    /// A 32-bit big-endian ELF with one PT_LOAD segment, at ROM offset 0x2000.
    fn elf_image(vaddr: u32, payload: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x4000];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        rom[0x3E] = b'E';
        let e = 0x2000;
        rom[e..e + 4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
        rom[e + 4] = 1; // 32-bit
        rom[e + 5] = 2; // big endian
        rom[e + 0x18..e + 0x1C].copy_from_slice(&(vaddr + 8).to_be_bytes()); // entry
        rom[e + 0x1C..e + 0x20].copy_from_slice(&0x34u32.to_be_bytes()); // phoff
        rom[e + 0x2C..e + 0x2E].copy_from_slice(&1u16.to_be_bytes()); // phnum
        let ph = e + 0x34;
        rom[ph..ph + 4].copy_from_slice(&1u32.to_be_bytes());
        rom[ph + 4..ph + 8].copy_from_slice(&0x100u32.to_be_bytes()); // offset
        rom[ph + 8..ph + 12].copy_from_slice(&vaddr.to_be_bytes());
        rom[ph + 0x10..ph + 0x14].copy_from_slice(&(payload.len() as u32).to_be_bytes());
        rom[e + 0x100..e + 0x100 + payload.len()].copy_from_slice(payload);
        rom
    }

    #[test]
    fn an_appended_elf_is_loaded_by_its_segments_and_entered_at_its_entry_point() {
        let mut n64 = booted(&elf_image(0x8000_0400, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]));
        assert_eq!(
            n64.bus.rdram.be(0x400..0x40A),
            &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
        );
        assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_8000_0408);
        assert_eq!(n64.cpu.gpr(29), 0xFFFF_FFFF_807F_FFF0);
        // The boot flags libdragon's IPL3 leaves for the program.
        assert_eq!(n64.bus.read32(0x0400_0000), 0x80_0000);
        assert_eq!(n64.bus.read32(0x0400_0008), 1 << 16);
        assert_eq!(n64.bus.read32(0x0400_000C), 0x1000_2000 << 8);
        assert_eq!(n64.cpu.cp0().status(), ELF_STATUS_AFTER_BOOT);
    }

    #[test]
    fn a_rom_without_an_elf_is_booted_the_nintendo_way() {
        let n64 = booted(&image(0x8000_0400, 0x4000, b'E'));
        assert_eq!(n64.cpu.gpr(22), 0x3F);
    }

    fn booted_as(rom: &[u8], cic: Cic) -> N64 {
        let cart = Cartridge::from_bytes(rom).unwrap().with_cic(cic);
        let mut n64 = N64::new(cart);
        simulate_boot(&mut n64);
        n64
    }

    #[test]
    fn the_6103_and_6106_start_the_game_below_the_headers_entry_point() {
        // n64brew `ROM Header`: Paper Mario (6103) has 0x80125C00 in the header and starts at
        // 0x80025C00; the 6106 subtracts 0x200000.
        let rom = image(0x8012_5C00, 0x2000, b'E');
        let n64 = booted_as(&rom, Cic::Nus6103);
        assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_8002_5C00);
        assert_eq!(n64.bus.rdram.be(0x2_5C00..0x2_5C10), &rom[0x1000..0x1010]);
        assert_eq!(n64.cpu.gpr(22), 0x78, "the 6103's seed");
        let n64 = booted_as(&image(0x8022_5C00, 0x2000, b'E'), Cic::Nus6106);
        assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_8002_5C00);
    }

    #[test]
    fn the_6105_keeps_the_memory_size_at_0x800003f0() {
        let mut n64 = booted_as(&image(0x8000_0400, 0x2000, b'E'), Cic::Nus6105);
        assert_eq!(n64.bus.read32(0x3F0), 0x80_0000);
        assert_eq!(n64.bus.read32(0x318), 0);
    }

    #[test]
    fn an_entry_point_outside_rdram_boots_without_copying_or_panicking() {
        let n64 = booted(&image(0xA400_0040, 0x2000, b'E'));
        assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_A400_0040);
        let n64 = booted(&image(0x8090_0000, 0x2000, b'E'));
        assert_eq!(n64.cpu.pc(), 0xFFFF_FFFF_8090_0000);
    }

    #[test]
    fn a_damaged_elf_boots_without_panicking() {
        // Segment offset past the end of the ROM, vaddr outside RDRAM, magic at the very end.
        let mut rom = elf_image(0x8000_0400, &[1, 2, 3, 4]);
        let ph = 0x2000 + 0x34;
        rom[ph + 4..ph + 8].copy_from_slice(&0x00FF_FFFFu32.to_be_bytes());
        booted(&rom);
        let mut rom = elf_image(0xA400_0000, &[1, 2, 3, 4]);
        rom[0x2000 + 0x34 + 8..0x2000 + 0x34 + 12].copy_from_slice(&0xA400_0000u32.to_be_bytes());
        booted(&rom);
        let mut rom = vec![0u8; 0x2000];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        rom[0x1F00..0x1F04].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
        booted(&rom);
    }

    #[test]
    fn a_rom_with_a_nintendo_boot_code_is_never_booted_as_an_elf() {
        let rom = elf_image(0x8000_0400, &[1, 2, 3, 4]);
        let n64 = booted_as(&rom, Cic::Nus6102);
        assert_eq!(n64.cpu.gpr(22), 0x3F, "booted the Nintendo way");
    }
}
