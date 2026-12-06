# nr-mlko: weights fitted to summed test durations missed one shard by four minutes

**What happened.** `scripts/web_shard_weights.py` balanced four shards at 510-520 s of summed test durations from run 47639837199. On the PR's own run the shards' test steps took 547-838 s: the suite ran about 40% slower than on the two-shard run. Refitted to five shards (572-577 s predicted), the next run's steps took 504-915 s. Four of five shards' step time matched their summed durations within 15 s; shard 5 (57 tests, summed 671 s) took 915 s, about 244 s more than its tests' durations explain, with no gap between tests over 25 s.

**Why.** Not established. Run-to-run speed differs by up to 40%, and the list reporter's per-test durations do not account for all of a shard's wall time on at least one shard.

**Cost.** One extra CI round and a fifth shard; the longest test step is still above the bead's 10 minutes on a bad run.

**Prevent by.** Treat the script's predicted seconds as a balance of the shards against each other, not as wall time: recompute from the logs of two or more recent runs after the suite changes (one run's weights were not enough: play-together and top-bar-narrow took 277 s on one run and 467 s on the next) (the ci.yml comment says how), and read the step timings, not the summed durations, when judging the result. The sibling speed-up bead (nr-2ecl) is what moves the whole level.

**Seen before.** nothing like it yet.
