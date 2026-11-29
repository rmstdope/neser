# nr-fbpv — compare_mesen2 crashes on Mesen2 output that is not UTF-8

## The end-to-end tests waited on other sessions' real Mesen2

**What happened.** While reproducing the bug, `python -m unittest scripts.test_compare_mesen2` took 357 s instead of about 25 s, and `test_differing_frames_exit_one` failed with exit 2 rather than 1. The fake Mesen2 was named `Mesen`. `wait_for_other_mesen2` waits on `pgrep -f "Mesen --testRunner"`, and that pattern matched real testRunners that other fleet sessions were running. The test waited out the 300 s deadline, then hit `TimeoutError`.
**Why.** The test fake took the real binary's basename, and the "wait for other runs" guard matches by basename across the whole machine.
**Cost.** About ten minutes, and a red that looked like a regression.
**Prevent by.** Done in this PR: the fake is now `FakeMesen` (`scripts/test_compare_mesen2.py`, `setUp`). A fake binary for a process that is guarded with `pgrep` must have a name no real process uses.
**Seen before.** The 30 s Mesen2 timeout fixed here is the one described as open in nr-5ex, nr-9pn and nr-asq.
