# nr-n9y3

## A freshly linked test binary was killed at launch

**What happened.** `cargo test --lib -- platform::...` ended with `signal: 9, SIGKILL` and no test output, several times in a row. Running the binary with `--list` in place was killed too, while a copy of the same file ran `--list`. A copy running the tests was killed once, then passed module by module, and a few minutes later both the original and the copy passed all 247 tests. Deleting and relinking the binary did not help.

**Why.** Not established. Swap was 23.0 of 23.5 GB used at the time (`sysctl vm.swapusage`), and an endpoint security agent (Palo Alto Traps) runs on this machine. No kernel log line or crash report named the process.

**Cost.** About ten minutes.

**Prevent by.** A step in `produce-bead`, *Building*: on a SIGKILL with no test output, check `sysctl vm.swapusage` and rerun after a minute before suspecting the change.

**Seen before.** None found; the `signal: 9` entries in this directory are the ChromeDriver version mismatch, a different fault.
