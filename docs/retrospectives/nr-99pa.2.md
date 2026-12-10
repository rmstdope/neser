# nr-99pa.2 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-10
- **PR:** #3719

## A new ci.yml job failed two web-publishing tests that never mention it

**What happened.** I added an `n64-lockstep` job to `ci.yml`, just above `publish-web`, and put it in
`publish-web`'s `needs`. The full gate's Python leg then failed two tests in
`scripts/test_web_integration_ci.py`:
- `test_publish_is_gated_by_every_other_check_and_reruns_preserve_manifest` reported `'n64-lockstep'`
  as a need that is not a job.
- `test_container_downloads_the_app_web_integration_built` counted 4 building steps in `web-container`
  where it expected 3.

**Why.**
- Both tests cut the workflow text as `split("  web-container:\n")` and then
  `split("  publish-web:\n")`, so they assume `publish-web` comes straight after `web-container`.
  Any job placed between the two joins `web-container`'s body; here the new job's `rust-cache` step
  was counted as a fourth building step.
- The job list in the first test is `re.findall(r"^  ([a-z][a-z-]+):$")`, which skips any job name
  with a digit, so the new job's name was missing from it.

**Cost.** One full gate (about 20 minutes) spent before the cause was clear, and a second full run
after moving the job above `wasm` and widening the regex to `[a-z0-9-]`.

**Prevent by.** Change `scripts/test_web_integration_ci.py` to take a job's body from
`test_ci_job_timeouts.jobs()` rather than splitting on the next job's header, so a job's position
stops mattering. Until then, run
`python -m unittest discover -s scripts -t . -p "test_*.py"` as soon as `ci.yml` is edited,
before the full gate.

**Seen before.** None found.
