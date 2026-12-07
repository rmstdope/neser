# nr-2gji: the comparison earlier beads described could report a missing scanline as a match

**What happened:** the bead asked to check in the "row-aligned (monotone)" comparison. Built as a free
monotone match per row (±8 rows), it printed 0 for a rectangle five scanlines short and for a line
missing altogether. The cold review found it; the first tests, all on clean or stretched input, did not.

**Why:** rows that are skipped or reused cost nothing in a per-row alignment. The console's stretch is
one scale for the whole frame, so the tool now fits one mapping per frame, with its remaining blind
spots documented.

**Cost:** one rework and a second review. Verdicts in nr-qwhh.7, .8 and .18 that relied on a per-row
alignment may have been weaker than they read (not re-checked).

**Prevent by:** a comparison tool's test plan includes cases that must NOT match, not only cases that must.

**Seen before:** not established.
