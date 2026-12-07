# nr-hgp6 — `cargo package` failed once in the Python gate and its reason was not printed

## What happened
The full gate stopped in `scripts/test_crate_package.py` (`setUpClass`): `cargo package --no-verify --allow-dirty` exited 101. The same command, and then the whole Python suite, passed when run again with no file changed.

## Why
Not established. The test captures cargo's output and the traceback of `CalledProcessError` does not print it, so the log holds only the exit status. The command updates the crates.io index, so a network failure is a guess.

## Cost
A reproduction run, and the gate steps after the Python suite run by hand.

## Prevent by
In `scripts/test_crate_package.py`, `cargo()`: put cargo's stderr in the raised error, so the next failure says why.

## Seen before
Not in `docs/retrospectives/` (`nr-ubcv` is the same test failing for a real reason).
