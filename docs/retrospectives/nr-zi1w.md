# nr-zi1w retrospective

## Reverting a temporary edit with `git checkout <file>` also dropped an uncommitted fix

**What happened.** To show that only the intended changes moved the pinned hashes in
`src/n64/rdp/pinned_tests.rs`, a temporary line was added to that file (hash memory only) and undone
with `git checkout`. The same file held an uncommitted, intended change (masking the hidden bits to
two), which went with it. The hashes were then repinned against the unmasked code and committed.
The cold review found it.

**Why.** The temporary edit and the real one were both uncommitted in the same file.

**Cost.** One more round of repinning and test runs, and pins that would have broken on a harmless
change had they merged.

**Prevent by.** In `skills/produce-bead/SKILL.md`, *Building*: commit before making a throwaway edit
for a comparison or mutation, so that `git checkout` can only undo the throwaway.

**Seen before.** Yes: the retrospective with the heading "Reverting a mutation with `git checkout
<file>` threw away an uncommitted test".
