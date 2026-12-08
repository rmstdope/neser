# nr-w6bj: a scripted test edit deleted an unrelated assertion

**What happened.** A Python edit replaced an old assertion in `wasm_tests.rs` by slicing from it to
the function's closing brace, which also removed the failed-load toast check below it. The full
gate stayed green; the cold review found it.

**Why.** The span to replace was chosen by position, without the function having been read to its end.

**Cost.** One review finding and one more full gate run.

**Prevent by.** Changing a test with an exact old-text replacement (the Edit tool), and reading
`git diff origin/main` for removed lines in test files before opening the pull request.

**Seen before.** Not established.
