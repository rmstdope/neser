# Krom's Input CPU demo

Prebuilt `InputCPU.N64` from <https://github.com/PeterLemon/N64> (`Input/CPU`, fetched 2026-12-06), Unlicense
(see `LICENSE`). It sends one joybus frame polling controller 1 through an SI DMA, then once per
frame reads the answer back and moves a white pixel from (160, 120) one step per D-pad direction
held. `src/n64/integration_tests/krom_input.rs` runs it headless with scripted input and reads the
pixels from the RDRAM frame buffer.
