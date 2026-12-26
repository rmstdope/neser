# nr-wwqf: a differential scene with a 30-bit negative edge slope disagrees with angrylion

**What happened:** a throwaway differential replayed random triangle scenes through angrylion and
found constant depth offsets on whole rows, unrelated to the fix.

**Why:** the generator wrote negative edge slopes (`dxl`, `dxh`, `dxm`) as 30-bit values, as the
`triangle` helper in `src/n64/rdp/tests.rs` does (`& 0x3FFF_FFFF`). angrylion picks a scanline's
attribute sub-scanline from bit 31 of the `dxhdy` word, NESER from the sign of the 30-bit field.
Which the console does is not established; libdragon-style lists sign-extend, so they agree there.

**Cost:** one extra build and replay.

**Prevent by:** in a differential against angrylion, sign-extend edge slopes to the full 32 bits
(`& 0xFFFF_FFFF`), and do not take a command built by the `triangle` test helper with a negative
slope as a real list.

**Seen before:** no.
