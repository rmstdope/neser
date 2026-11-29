# nr-uwqk — retrospective

- **Implementer:** Rogue
- **Date:** 2026-11-29
- **PR:** #3440

## Playwright's shard order is not file order, and the CI comment said it was

**What happened.** The ci.yml comment and the Python test docstring, both from nr-ks6 and
nr-y7yu, said Playwright cuts shards "by test count in file order", and told the next rebalancer to
"sum them by position". The two latest main runs did not fit that: `dialog-centring-scrollbars`
sorts before `dialog-centring` alphabetically, yet it ran on shard 2. Playwright 1.60's
`createTestGroups` groups tests by worker hash before file. A spec with its own `test.use` launch
options (the scrollbars spec) gets a different worker hash, so it sorts after every default-hash
spec. A cut summed by alphabetical position would have been off by those tests, and by any future
spec that sets `test.use`.

**Why.** The earlier retunes happened to land where the difference did not matter, so "file order"
was never checked against Playwright's source.

**Cost.** About ten minutes reading `node_modules/.../playwright/lib/runner/index.js`. No wrong
cut shipped. Shard 2 had drifted to 18–21 min against shard 1's 5–7 by the time this bead was
taken.

**Prevent by.** `scripts/web_shard_weights.py` (this PR) asks `playwright test --list --shard=1/2`
for each candidate count instead of modelling the order, and the ci.yml comment now names it as
the way to rebalance.

**Seen before.** nr-ks6 states the file-order belief in its **Why**. That was right for that suite,
which then had no `test.use` spec.
