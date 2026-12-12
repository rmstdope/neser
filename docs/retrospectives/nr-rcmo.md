# nr-rcmo: retrospective

## The bead's local reproduction was a different failure from the one on CI

**What happened:** The bead's command (8 workers, `--repeat-each 24`) failed about a third of the time, with the same message as CI: the game never "running". Probing showed every local failure was `python3 -m http.server` resetting requests for the app's bundle, so the ROM was handed to a page with no script. CI runs one worker and cannot hit that. Its stall was the library's news animation, drawn in software, and only showed in a Linux container.

**Why:** `socketserver` queues 5 connections. `openApp` waits for elements that are in the static HTML, so it passes on a page whose script never loaded.

**Cost:** About 20 minutes of load runs, and one experiment (news motion off) that seemed to rule out the real CI cause because it was measured against the other failure.

**Prevent by:** In a web spec's failure under load, read `requestfailed` before the app's state. For a CI-only timeout, download the `web-integration-test-results-<shard>` artifact and read the traces, then reproduce in `mcr.microsoft.com/playwright:v<version>-noble` (`CI=1`, `docker update --cpus 2`). A line in `fix-bug`'s reproduction step would carry the second.

**Seen before:** `nr-oi18.md` (a plausible cause that was not the CI one), `nr-7l3c.md` (reproducing in the Linux container).
