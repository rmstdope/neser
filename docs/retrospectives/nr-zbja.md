# nr-zbja

## serde_json does not bring every f64 back exactly

**What happened.** An N64 state saved, loaded into a fresh console and run on ended with the same
picture and sound as the original but different state bytes. The one difference was the audio
resampler's `f64` phase, off in its last digits from the moment of the load.

**Why.** `serde_json` is built without its `float_roundtrip` feature, so parsing a float it wrote
may land on a neighbouring value.

**Cost.** One failing test and a diff of two states to find the field.

**Prevent by.** A save state that must restore exactly stores an `f64` as `to_bits()`, as
`src/n64/save_state.rs` does. A line saying so belongs in `src/platform/save_state.rs`.

**Seen before.** Not found in `docs/retrospectives/`.

## A round-trip test that compared two blank screens

**What happened.** The first N64 round-trip test ran 1.2 million instructions and asserted that the
pictures matched. No ROM had drawn a frame by then; the review found it.

**Why.** The step counts were guessed and the test asserted only equality, never that there was
anything to compare.

**Cost.** One review finding and a second round of changes.

**Prevent by.** An equality check between two runs also asserts that the compared output is not
empty, as `src/n64/integration_tests/save_state.rs` now does.

**Seen before.** Not established.
