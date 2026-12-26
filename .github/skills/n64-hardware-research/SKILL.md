---
name: n64-hardware-research
description: Research Nintendo 64 hardware details. Specification authority is the n64brew wiki (with MediaWiki raw-export and curl fallbacks, libdragon headers and the VR4300/RSP manuals as supplements); ares is the implementation reference when the specification is incomplete, Gopher64 (parallel-rdp) and angrylion-rdp-plus the others for the RDP, and ares the screenshot reference for visual test ROMs. Names the public test ROM suites per hardware block and the homebrew game the MVP plays.
---

# Nintendo 64 Hardware Research

## Introduction

Use this skill whenever you need details about any part of Nintendo 64 hardware: the VR4300 CPU (MIPS III, 64-bit registers, CP0 with TLB and Count/Compare, CP1 FPU), the RCP (Reality Co-Processor) with its RSP (vector unit and its microcode) and RDP (rasterizer), the memory interface (MI), RDRAM and its interface, the video interface (VI), audio interface (AI), parallel interface (PI, the cartridge bus and its DMA), serial interface (SI) and the PIF (boot, controllers), the cartridge header and the boot sequence (IPL1-3), timing, NTSC/PAL differences. Prefer source-backed answers, be thorough, and never guess when documentation is missing or incomplete.

The N64 is emulated low-level in NESER: the RSP runs each game's own microcode, high-level (shortcut) microcode emulation is out of scope, and so is a player-supplied PIF boot file (the boot is simulated). Say so when a source describes the shortcut route.

## Authorities

Every hardware research skill in this repository uses the same three tiers. The tiers are ranked: a lower tier is consulted only when the tier above it does not answer the question, and an answer is always labelled with the tier it came from.

1. **Specification authority: the n64brew wiki** (`https://n64brew.dev/wiki/`, start at `Main_Page`; pages such as `VR4300`, `Reality_Signal_Processor`, `Reality_Display_Processor`, `MIPS_Interface`, `Video_Interface`, `Audio_Interface`, `Parallel_Interface`, `Serial_Interface`, `PIF-NUS`, `Memory_map`).
   The single leading source. It decides what the hardware does. Retrieval fallbacks are transports for the same source, not different authorities. libdragon's headers (`include/` in `https://github.com/n64brew/libdragon`, branch `preview`; the old DragonMinded repository is archived) and its register definitions, the NEC VR4300 User's Manual and the MIPS III instruction set manual are supplements that explain or confirm the wiki; they never override it. Hardware-verified test ROMs (the suites below) are hardware observations: when one contradicts a wiki sentence, report the test ROM as authoritative for that observable and say the wiki disagrees.

2. **Implementation references: ares, then Gopher64 and angrylion-rdp-plus.**
   Used only when the specification is missing, incomplete, or ambiguous. ares (`https://github.com/ares-emulator/ares`, `ares/n64/`: `cpu/`, `rsp/`, `rdp/`, `vi/`, `ai/`, `pi/`, `si/`, `mi/`, `pif/`) is consulted first: it is the N64 core that tracks hardware tests most closely and is low-level throughout. For the RDP, consult `angrylion-rdp-plus` (`https://github.com/ata4/angrylion-rdp-plus`, the bit-exact software rasterizer) and the parallel-rdp it is checked against, as vendored in Gopher64 (`https://github.com/gopher64/gopher64`, GPL-3.0, and Granite's `parallel-rdp`, `https://github.com/Themaister/parallel-rdp-standalone`). Gopher64 is a second, independent lineage for the CPU/RSP/VI too. Mind the licences: read these for behaviour only; NESER copies none of their code. Implementation evidence is never equal authority with the specification. Where an emulator makes a choice the specification does not settle, say so instead of presenting it as hardware fact.

3. **Screenshot reference: ares.**
   When a visual test ROM needs a reference image, capture it with ares at the same frame as NESER and pixel-diff the two with `python -m scripts.diff_screenshots`. An exact match approves the golden. If the captures differ and ares itself is suspect (for the RDP: check angrylion-rdp-plus), ask the navigator instead of approving either side. No scripted headless capture recipe exists for ares in `scripts/reference_capture/` yet (verified 2026-12-06): the first bead that needs a golden writes and verifies one there, with the README the other consoles have, before approving anything.

Verified at filing (2026-12-06): the repositories named here exist (angrylion-rdp-plus and Dillon's tests have not been pushed to since 2025 and 2024), and `n64-systemtest` has moved (see below). Do not rely on an ares or Gopher64 path from memory: open it.

## Instructions

1. Define the target precisely before researching: the hardware block (see `references/source-priority.md`, "Which suites prove which block"), the exact behavior, the revision or mode (NTSC/PAL, RDRAM size, CPU/RCP clock) and whether the question is about specification, observed behavior or emulator behavior.

2. Start with the n64brew wiki. Retrieval order: fetch the page; if that fails, `curl -Lsf 'https://n64brew.dev/index.php?title=<Page>&action=raw'` returns its wikitext (MediaWiki raw action; confirm it answers before depending on it); then the wiki's `Special:Export`. Follow links between components: the RSP, RDP, MI and VI interact through DMA and interrupts.

3. For CPU questions, remember the VR4300 is not a plain MIPS III: 64-bit registers with 32-bit address mode sign extension, a 5-stage pipeline with observable hazards (load delay, COP0 hazards, branch likely), Count increments every second cycle, TLB with 32 dual entries, and the FPU's unimplemented-operation exception. Cross-check with the test suites before assuming textbook MIPS.

4. For RSP and RDP questions, never assume a shortcut. The RSP is a scalar MIPS-subset core plus an 8-lane 16-bit vector unit with 128-bit registers and accumulators; behaviour of each vector opcode (clamping, accumulator bits, VCO/VCC/VCE) is exact. The RDP is a command-list rasterizer with fill, 1-cycle, 2-cycle and copy modes; its rounding and dithering are tested against angrylion-rdp-plus, so quote the mode and the rounding step when you describe a result.

5. If specification coverage is missing or incomplete, inspect ares, then the RDP references and Gopher64.
   - Check for clones beside this repo first (`../ares`, `../angrylion-rdp-plus`, `../gopher64`); otherwise fetch from GitHub.
   - For an RDP pixel, run angrylion rather than only reading it: `python -m scripts.reference_capture.compare_angrylion_n64 <ROM>` (`scripts/reference_capture/README.md`, "The tie-break").
   - When two implementations agree on unspecified behavior, note that; when they disagree, state both and go back to the wiki and the test ROMs.

6. For visual verification, capture the same frame in ares and NESER (same cartridge, same frame counted from power-on), diff with `python -m scripts.diff_screenshots <neser.png> <ares.png>`, and record the approval (frame, diff result) in the test comment. Pin everything that can vary (RDRAM power-on contents, VI filter and anti-aliasing options, dithering) on both sides and capture the reference twice before trusting any non-zero diff. Krom's screenshots in `PeterLemon/N64` are the video interface's output (stretched and offset by the NTSC active area), not the frame buffer: they cannot be compared pixel for pixel before the VI is emulated; until then pin the raw frame and approve it by comparing rows against the screenshot (`roms/n64/automated_tests/krom_rdp/README.md`). A Krom screenshot can be older than the ROM beside it: before explaining a difference from one, compare the upstream commit history of the `.png` and the `.N64`, and run the ROM revision the picture was taken with (`roms/n64/automated_tests/krom_rdp/README.md`, nr-xirz). A ROM that decides pass or fail by itself (see the suites) needs no reference image; read its on-screen verdict or, headless, its `Done! Tests: N. Failed: M` line.

7. When sources disagree or remain ambiguous, name the conflicting sources, state which is more authoritative for the question and why, and never merge them into a guessed answer.

8. Produce a detailed, source-backed answer: a high-level explanation, then registers, bit meanings, address ranges, timing, ordering, side effects and edge cases. Label what the specification confirms, what only an emulator implementation supports, and what is unknown. Cite the exact wiki pages, test names or ares files.

9. Never guess. If no authoritative information is available, say so plainly; if it is partial, answer only the supported part and name the gaps.

## Test ROM suites

Full per-block table: `references/source-priority.md`. In short:

- **nemu64-test** (`https://github.com/thelemmy/nemu64-test`, MIT, Rust). The maintained successor of `lemmy-64/n64-systemtest`, which is deprecated and points here. Self-checking ("Done! Tests: N. Failed: M"), no image comparison. Covers CP0 register widths, exceptions, TLB, LL/SC, memory-mapped access widths, COP1, the MI, the RDP and the RSP; optional `timing`, `cycle` and `cop0hazard` feature sets and stress tests. Built with `cargo +stable install nust64 --version 0.4.1 --locked --force` then `cargo run --release`. It boots through libdragon's open IPL3. It is the primary suite for every block except the VI, AI and SI. For COP1 read the comment block at the top of its `src/tests/cop1/mod.rs` first (COP1 rules): FCR0 reads 0xA00, every FPU operation except MOV clears the Cause bits, in half register mode an odd `fs` reads the even register but an odd `ft` names its own, and tininess is detected before rounding.
- **Krom's tests** (`https://github.com/PeterLemon/N64`, Unlicense, "N64 Bare Metal Mips Assembly Programming"): `CPUTest`, `CP1`, `RSPTest`, `RSP`, `RDPTest`, `RDP`, `Video`, `Sound`, `Input`, `Interrupt`, `RDRAMTest`. Hardware-verified by the author on a 64drive. Many draw an image: they are the source of golden pictures for the RDP and VI, and of the audio and input checks.
- **Dillon's n64-tests** (`https://github.com/Dillonb/n64-tests`): a small suite for young emulators that tests the integer ALU instructions only (addiu, addu, and, dsll, slt, sra, srl, subu, xor and the like): it covers nothing of CP0, CP1, exceptions or DMA. It carries no licence file: run it as a local check, never vendor it.

## Homebrew game for the MVP

Chosen 2026-12-06: **N64brew Game Jam 2024** (`https://github.com/n64brew/N64brew-GameJam2024`, MIT, release 1.2.1, ROM asset `gamejam2024.z64`, about 12 MB). One ROM, a collective minigame collection built with libdragon (`preview`) and Tiny3D; its menu is played with the controller and the minigames use the analog stick, buttons and C-buttons. It is chosen because it is the freely distributable game that exercises what the epic builds: its own RSP microcode (Tiny3D's), shaded, textured, Z-buffered triangles, the VI, the AI and the controller.

Considered and rejected: Pong64 (non-commercial licence, "all rights reserved"), No Deal (no release ROM, a trademark-shaped title, no analog use), Pyrite64 and Tiny3D (an engine and a library, not games).

What the building beads (nr-qwhh.12 first) must still settle, since this research cannot: that the release ROM boots and plays in NESER, that the licence of each bundled minigame's assets is compatible with committing the ROM (the repository's MIT licence covers the template; read `README.md` and the per-minigame credits before committing), and where it sits in the repository: beside the test programs, never in the release package. If a minigame or its assets turn out not to be redistributable, the fallback is to build the ROM from source with only the minigames whose licence is clear. Do not substitute another game without asking the navigator.

## References

- `references/source-priority.md`: source order, retrieval tips, ares and angrylion lookup starting points, and which test suites prove which hardware block of the N64 epic (nr-qwhh).

## Examples

- Researching what a VR4300 TLB miss writes to EntryHi and Context: the wiki `VR4300` page, then nemu64-test's `tlb` and `cop0` tests, then ares `ares/n64/cpu/tlb.cpp`.
- Researching an RSP vector multiply-accumulate: the wiki RSP page for the opcode, nemu64-test's `rsp` tests and its `vmulf` stress test, then ares `ares/n64/rsp/`.
- Approving a golden frame for a drawing test: capture the same frame in ares and NESER, diff them with `scripts.diff_screenshots`, and record the frame and the 0-px result in the test comment.
