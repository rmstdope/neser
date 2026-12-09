/** A Nintendo 64 cartridge whose boot code only loops: enough for the browser to start it. */
export function makeMinimalN64RomBytes(): Buffer {
    const rom = Buffer.alloc(0x2000);
    rom.set([0x80, 0x37, 0x12, 0x40], 0);
    rom.writeUInt32BE(0x8000_0400, 8);
    rom.write("LOOPER", 0x20, "ascii");
    rom.writeUInt32BE(0x0800_0100, 0x1000); // j 0x80000400
    return rom;
}
