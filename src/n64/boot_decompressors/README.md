# libdragon's ELF decompression functions

`n64elfcompress` (libdragon, Unlicense) stores the function that decompresses a program's segments
in the ELF itself, as a `PT_N64_DECOMP` segment, and libdragon's IPL3 calls it. The boot tests in
`../boot_compressed_tests.rs` embed the three levels so they run the same machine code:

| File | Level | Format | Source in libdragon |
|---|---|---|---|
| `lz4.bin` | 1 | lz4 block | `src/compress/lz4_dec_fast.S`; the bytes are the segment of the N64brew Game Jam 2024 ROM (1.2.1), which the tool built with gcc |
| `aplib.bin` | 2 | aPLib | `src/compress/aplib_dec_fast.S` |
| `shrinkler.bin` | 3 | Shrinkler | `src/compress/shrinkler_dec_fast.S` |

`aplib.bin` and `shrinkler.bin` were assembled with LLVM (`clang -target mips64-unknown-elf
-march=mips3 -mabi=32 -c`, then `llvm-objcopy -O binary -j .text.<function>`), no MIPS gcc being at
hand, after the sources' `.func`/`.endfunc` lines were dropped and each pseudo-instruction LLVM
expands differently from gcc was written out: `li` as `addiu`, `lui` or `lui` + `ori`, and `lw`
from an absolute address as `lui $at` + `lw`, so that addresses stay sign-extended (KSEG1). They
are checked by what they do: the tests compress a payload and expect the exact bytes back. The
aPLib stream the test builds uses only literals, the short (`110`) copy and the end marker, so the
other copy forms of `aplib.bin` are not exercised.
