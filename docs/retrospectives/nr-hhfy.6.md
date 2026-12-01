# nr-hhfy.6 — retrospective

- **Implementer:** Storm
- **Date:** 2026-12-01
- **PR:** #3540

## The agreed experience still said Continue closes the panel, after a later bead had changed that

**What happened.** The bead's acceptance said "F5, the bug button or `Continue` closes the panel"
and ended its waiting card "Continue (F5) lets it run freely.". nr-fqll (#3508), merged the same
day, had replaced both, and its acceptance names this bead. The acceptance was amended after that
merge (for the PPU Viewer question) with the old lines and the old mockup words left in. The build
followed nr-fqll and says so in the plan and the pull request.

**Why.** The amendment answered one returned question and did not reread the rest against what had
merged since the first agreement; nr-fqll recorded its effect on this bead only in its own record.

**Cost.** Reading nr-fqll's whole record to decide which of two agreed texts to build.

**Prevent by.** The `agree-experience` skill: when a later experience changes one an open bead
already agreed, amend that bead's acceptance (or add a note on it) in the same pass; when amending
a record, check it against the sibling beads merged since it was written. The skill lives in the
Cerebro harness, so it is not changed here.

**Seen before.** none found.

## A mapper tool test failed once in the full gate and passes alone

**What happened.** `./scripts/gate-full.sh` stopped in the Python suite:
`test_header_sort_toggles_name_column_direction`
(`scripts/mappertool/test_mapper_tool_app.py`) raised `RowDoesNotExist: Row index 0 is not valid`.
The branch touches nothing there. It then passed 5 of 5 alone and twice in the whole suite.

**Why.** Not established. The test pauses the Textual pilot once and then reads the table's first
row, so a table not yet filled on a busy machine would give this error.

**Cost.** One stopped gate run; the legs after the Python suite were run by hand.

**Prevent by.** In that test, wait until the table has its three rows before pressing the header.

**Seen before.** none found.
