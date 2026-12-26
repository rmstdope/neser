# Nintendo 64 Hardware Research Source Priority

The three tiers below are shared by every hardware research skill in this repository: one
specification authority, implementation references, one screenshot reference.

## Tier 1: specification authority (leading)

1. **n64brew wiki** (`https://n64brew.dev/wiki/`). Memory map, VR4300, RSP, RDP, MI, VI, AI, PI, SI,
   PIF, cartridge header, boot (IPL1-3). Whole-page text: `curl -Lsf
   'https://n64brew.dev/index.php?title=<Page>&action=raw'` (confirm it answers), or `Special:Export`.
2. **Supplements** (explain the wiki, never override it): libdragon headers and `boot/` source
   (`https://github.com/n64brew/libdragon`, `preview` branch; the former
   `DragonMinded/libdragon` is archived), the NEC VR4300 User's Manual, the MIPS III manual.
3. **Hardware-verified test ROMs**: a test's assertion is a hardware observation. When it
   contradicts a wiki sentence, report the test ROM as authoritative and say the wiki disagrees.

## Tier 2: implementation references

4. **ares** (first): `https://github.com/ares-emulator/ares`, `ares/n64/`: `cpu/` (VR4300, TLB,
   FPU), `rsp/`, `rdp/`, `vi/`, `ai/`, `pi/`, `si/`, `mi/`, `pif/`, `memory/`, `cartridge/`.
5. **angrylion-rdp-plus** (RDP pixels): `https://github.com/ata4/angrylion-rdp-plus`. The bit-exact
   software rasterizer; settles rounding, blending, dithering and combiner questions. To run it on a
   ROM: `python -m scripts.reference_capture.compare_angrylion_n64 <ROM>`.
6. **Gopher64** (second, independent): `https://github.com/gopher64/gopher64` (GPL-3.0), with
   Granite's parallel-rdp (`https://github.com/Themaister/parallel-rdp-standalone`). Read for
   behaviour only. Consult when ares has no model, or to settle a question by two agreeing
   implementations.

Distinguish counter-evidence (another emulator computes the same quantity differently) from
absence of evidence (it is structured differently and has no model).

## Tier 3: screenshot reference

7. **ares**, diffed with `python -m scripts.diff_screenshots`. No scripted capture recipe exists in
   `scripts/reference_capture/` yet; the first bead that needs a golden writes and verifies it
   there. For RDP pixel disputes cross-check angrylion-rdp-plus.

## Which suites prove which block

Parts are those of the epic nr-qwhh. "Self-check" means the ROM reports pass or fail itself.
Names below were read from the repositories on 2026-12-06; open the suite and list its actual
tests before writing a bead's acceptance against them.

| Part | Hardware block | Suites and tests that prove it |
|---|---|---|
| nr-qwhh.2 | VR4300 integer core, MIPS III | nemu64-test: arithmetic, jumps, traps, `endian_re`, LL/SC, address-error and overflow exceptions (self-check). Krom `CPUTest`. Dillon's suite (integer ALU instructions only). |
| nr-qwhh.3 | CP0: exceptions, interrupts, TLB, Count/Compare | nemu64-test: `cop0`, `tlb`, `tlb64`, `exception_instructions`, `cop_unusable`, `privilege`, the `cop0hazard` and `timing` feature sets., `cache`. Krom `Interrupt`. |
| nr-qwhh.4 | CP1 FPU | nemu64-test `cop1` (self-check). Krom `CP1` (per-opcode results and exceptions). |
| nr-qwhh.5 | Cartridge, memory map, PI DMA, MI, simulated boot | nemu64-test `cart_memory`, `sp_memory`, `pif_memory`, `mi`, `rdram`, `startup`. Krom `RDRAMTest`, `BOOTCODE`, `Initialize`. The homebrew game booting is the end-to-end proof. |
| nr-qwhh.6 | RSP: scalar core, vector unit, DMA to and from memory | nemu64-test `rsp` plus the `vmulf`/`vmulu` stress tests (self-check), and `rsp_timing`. Krom `RSPTest`, `RSP`. |
| nr-qwhh.7 | RDP fill and copy rectangles | nemu64-test `rdp`. Krom `RDPTest` and `RDP` fill/copy cases, `FrameBuffer`. Golden pictures from ares. |
| nr-qwhh.8 | RDP shaded, textured, Z-buffered triangles, combiner | nemu64-test `experimental_rdp` feature (`rdp/filled_triangle.rs`, self-check; its Cargo.toml says it is not yet stable on hardware). Krom `RDP` triangle, texture, combiner and Z cases. Golden pictures from ares, disputes to angrylion-rdp-plus. The homebrew game's first 3D frame. |
| nr-qwhh.9 | VI: frame buffer, timing, interrupt | Krom `SetScreen` and `FrameBuffer`; Krom `Video` holds FMV and codec demos, not VI timing tests. nemu64-test `mi` for the VI interrupt line. Golden pictures from ares. |
| nr-qwhh.10 | AI: DMA'd samples | Krom `Sound`. No self-check suite exists; compare the sample stream with ares and say so in the test. |
| nr-qwhh.11 | SI and PIF: controller poll | Krom `Input`. nemu64-test `pif_memory`. The homebrew game's menu answering the controller. |
| nr-qwhh.12 | Desktop frontend | The homebrew game, played. |

Gaps stated plainly: no public self-checking suite is known for the AI or for controller
timing; the VI is covered by pictures only. Say "unproven by a public suite" in the bead rather
than inventing one.

## Reporting rules

- Prefer written specification over emulator implementation.
- If only an emulator provides an answer, say it is implementation-backed, not specification-backed.
- If you still cannot confirm the behavior, state that the detail is unknown instead of inferring it.
