# Test architecture

Agreed with the navigator 2026-11-29.

## Unit             src/**/*.rs #[cfg(test)] outside integration_tests; web/src/**/*.test.ts (Vitest)
  Belongs here:    one component's decisions — an opcode, a register write, a mapper bank switch, a UI state change, a timer's limit under fake timers
  Not here:        a whole test ROM run, a console booted for many frames, a browser, the real clock
  Enough is:       every branch of a decision once, against its specification

## Wasm binding     src/frontends/web/wasm_tests.rs (wasm-pack test)
  Belongs here:    what the wasm binding itself adds — argument and player mapping, what crosses into JavaScript, wasm32-only code
  Not here:        core or console behaviour a host unit test already proves through the same call
  Enough is:       each exported binding once

## Scripts          scripts/**/test_*.py (unittest)
  Belongs here:    a script's behaviour, with fakes on PATH; invariants CI cannot see failing on its own — a paths filter that would skip silently, the gate's flags matching CI's
  Not here:        a workflow's literal command text or a tuning value (shard weights, runner labels) pinned for its own sake
  Enough is:       every path through a script once

## ROM integration  src/<console>/integration_tests/*.rs
  Belongs here:    a hardware test ROM, verification ROM or golden frame, run on the whole console against what the real console does
  Not here:        a second run of one ROM to sample frames one run could sample; a byte-identical copy of a ROM already run; a component decision a unit test pins
  Enough is:       every test ROM once, stopping when it has reported

## System           web/integration/specs/*.integration.spec.ts (Playwright); the ROM integration suites, autorun replay and headless capture tests for the console and tool requirements
  Belongs here:    one requirement each, named by its ID, as a person uses it
  Not here:        a panel's wording or a branch a unit test pins; waiting out a real timer where the page can be given a shorter one
  Enough is:       every requirement once
