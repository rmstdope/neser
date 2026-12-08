export function makeMinimalSnesRomBytes() {
    const rom = Buffer.alloc(0x10000);
    const header = 0x7FC0;
    rom.write("SNES TEST ROM        ", header, "ascii");
    rom[header + 0x3C] = 0x00;
    rom[header + 0x3D] = 0x80;
    rom[header + 0x15] = 0x20;
    rom[header + 0x16] = 0x00;
    rom[header + 0x17] = 0x07;
    rom[header + 0x18] = 0x00;
    rom[header + 0x19] = 0x00;
    rom[header + 0x1C] = 0x34;
    rom[header + 0x1D] = 0x12;
    rom[header + 0x1E] = 0xCB;
    rom[header + 0x1F] = 0xED;
    // NOP at $8000, then BRA -2 at $8001 to create a stable infinite loop.
    // Without this, the CPU falls through to BRK at $8002 which recursively
    // reads the zero-filled BRK vector ($FFFE/$FFFF = $0000) and loops through
    // RAM, potentially interfering with save-state timing during tests.
    rom[0x0000] = 0xEA; // NOP
    rom[0x0001] = 0x80; // BRA (relative branch, always taken on 65816)
    rom[0x0002] = 0xFE; // offset -2: PC after fetch = $8003; $8003 + (-2) = $8001 → infinite loop
    return rom;
}

/**
 * The minimal ROM with a program that counts down `delay` rounds (about a seventh of a second
 * each), sets VTIME to `vtime`, turns the V timer interrupt on and spins. It leaves I set and
 * never reads $4211, so TIMEUP stays raised after the first match.
 */
export function makeSnesTimerRomBytes({ delay, vtime }: { delay: number; vtime: number }) {
    const rom = makeMinimalSnesRomBytes();
    Buffer.from([
        0xA9, delay, 0xA2, 0x00, 0xA0, 0x00, // lda #delay ; ldx #0 ; ldy #0
        0x88, 0xD0, 0xFD, 0xCA, 0xD0, 0xFA, 0x3A, 0xD0, 0xF7, // dey/bne ; dex/bne ; dec a/bne
        0xA9, vtime & 0xFF, 0x8D, 0x09, 0x42, 0xA9, vtime >> 8, 0x8D, 0x0A, 0x42, // VTIME
        0xA9, 0x20, 0x8D, 0x00, 0x42, // NMITIMEN: V IRQ
        0x80, 0xFE, // bra *
    ]).copy(rom, 0);
    return rom;
}

/** The smallest LoROM with a DSP-1 cartridge header, as the core's own tests build it. */
export function makeDspSnesRomBytes() {
    const rom = makeMinimalSnesRomBytes();
    rom[0x7fc0 + 0x16] = 0x03;
    return rom;
}
