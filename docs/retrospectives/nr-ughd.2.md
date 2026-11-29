# nr-ughd.2: Web SNES players record and replay runs

## A sibling bead's scope said the SNES stays plain; the SNES checkpoint was 8.5 MB

**What happened.** My plan kept SNES checkpoint states plain. nr-qyim's scope says "the NES/GB/SNES, whose states stay plain". Following nr-gghl.2's retrospective, increment 1 measured one checkpoint. A 610-frame SNES run (3 checkpoints) on `spc_smp.sfc` was 25,463,277 bytes. Each 705 KB state is stored as a pretty-printed JSON number array in the run file, about 12 bytes per state byte. Deflated, the state is 13 KB. I asked the navigator mid-build, and they chose to pack the SNES too. Packing meant that "packed" no longer meant GBA, so the page now inflates the state to find its console. That made `parseAutorunFile` async.

**Why.** nr-qyim's scope line was written without measuring the SNES. The SNES state is smaller than the GBA's but not small, and the run file's pretty-printed number arrays multiply any state by about 12.

**Cost.** One navigator question and a plan amendment mid-build. It cost no rebuild, because the measurement came before the review this time.

**Prevent by.** `produce-bead`, *The plan*: a scope or out-of-scope line on another bead that asserts a size or cost ("stays plain") is checked by the same measured unit size that nr-gghl.2's retrospective asks for, before the plan relies on it. This bead's measurement is pinned by `a_snes_run_keeps_its_checkpoint_states_small` in `src/frontends/web/web_console.rs`.

**Seen before.** nr-gghl.2 §1 (the GBA's 17.7 MB checkpoint, found only at review).

## jsdom has no `Blob.stream`, and a catch-all fallback hid it

**What happened.** The page inflated packed states through `new Blob(...).stream()`. Under jsdom, which `record_run.test.ts` runs in, `Blob.prototype.stream` is undefined. The `catch` that sends an uninflatable state to "gba" swallowed the error, and the window tests' GBA fixture (`NSZ1` followed by two junk bytes) passed only through that fallback. The cold review found it. A window test with a really deflated SNES state was RED until the page inflated through `new Response(bytes).body`.

**Why.** The fallback could not tell "this state is damaged" from "this environment cannot inflate". The window's fixtures were fake packed states, so nothing ever inflated in that test file.

**Cost.** One review round and a fix commit.

**Prevent by.** `web/src/ui/record_run.test.ts`: packed fixtures are made with `deflateRawSync` (as `autorun_file.test.ts` makes them), never `NSZ1` plus filler, so a missing inflate path fails a test rather than landing in the fallback.

**Seen before.** Not in `docs/retrospectives/`.
