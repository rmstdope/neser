# nr-ybzm: every relinked lib test binary was killed with SIGKILL at start

**What happened:** after a rebase, `cargo test --all-features --lib` died at once with `signal: 9,
SIGKILL`, before any test ran, and so did `--list`. The full gate failed the same way at its own
relink. `codesign -v` called the binary valid; `codesign -f -s - <binary>` made it run.

**Why:** not established. The binary carried the linker's ad-hoc signature (`linker-signed`), and
deleting it and linking again did not help. Disk and memory were not short.

**Cost:** several reruns and one failed full gate.

**Prevent by:** when a freshly linked test binary is killed before its first test on macOS, set
`CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER` to a script that runs `codesign -f -s - "$1"` and then
`exec "$@"`, and run the gate with it. It changes nothing in the repository.

**Seen before:** yes, `nr-n9y3.md`, the second time. There the cause was suspected to be swap
pressure or the endpoint security agent and the advice was to wait and rerun; re-signing the binary
is the quicker remedy.
