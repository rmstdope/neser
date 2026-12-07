# nr-8rpx — retrospective

- **Implementer:** Wolverine
- **Date:** 2026-12-07
- **PR:** #3679

## The difference the PR explained was fixed by a parallel bead before it merged

**What happened.** The first version of PR #3679 documented a 9,577 px VI-output difference from
ares, measured at `92614fe9`. nr-h1l7, building at the same time, fixed the frame buffer pixels
behind it and merged first. The PR came back as conflicting; the conflict was the only sign that
its whole explanation had become false, and the 0 px golden was now possible.

**Why.** The two beads covered the same ROM (`Cycle1ShadeTriangle16BPP`) and the same README
table, with no dependency between them. The design named only nr-no02 as the fix to wait for.

**Cost.** A second build pass, gate and review.

**Prevent by.** In `produce-bead` step 2, before recording a measured difference as remaining, check
the in-progress beads for the same ROM and add a dependency on any that changes what it renders.
After a conflict on a measurement, measure again before resolving the text.

**Seen before.** none found
