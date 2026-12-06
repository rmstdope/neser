# nr-qwhh.5: the nemu64 ROM's boot stub looked like the standard boot and was not

## What happened
Booting `n64-systemtest.z64` the Nintendo way (copy 1 MiB from ROM 0x1000 to the entry point, jump) ran a stub that copies the ROM's own boot code into DMEM and jumps to it: libdragon's IPL3, which then needs RDRAM initialisation we do not emulate, and the program started with garbage. The earlier scaffold had hidden this by hand-loading the ELF image.

## Why
The ROM carries libdragon's open IPL3, not Nintendo's, and the 0x1000 stub is its fallback for other IPL3s. The n64brew pages say nothing of this; the answer was in libdragon's `boot/loader.c`.

## Cost
About an hour: tracing the PC through DMEM, then reading the libdragon loader.

## Prevent by
`n64-hardware-research` skill, nemu64-test paragraph: say that its ROM (and every libdragon ROM) is booted by the ELF route in `src/n64/boot.rs`, not the standard 1 MiB copy.

## Seen before
Nothing like it yet.
