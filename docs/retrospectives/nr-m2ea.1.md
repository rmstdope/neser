# nr-m2ea.1

## The full gate went red on a mapper-tool test the change did not touch

**What happened:** `test_row_highlight_requests_cursor_scroll_into_view` failed in
`gate-full.sh` ("Called 0 times") and passed five times alone.

**Why:** `MapperToolApp.on_mount` fills the ROM table from a worker, and the test only did
`pilot.pause()`. Under load the table was still empty, so the highlight handler returned early.
Delaying `_start_scan` by 0.5 s reproduced it every time.

**Cost:** one full gate run.

**Prevent by:** a test that reads the mapper tool's ROM table awaits
`app.workers.wait_for_complete()` first. The test is fixed in this pull request; other tests in
`scripts/mappertool/test_mapper_tool_app.py` that only pause were not audited.

**Seen before:** not found in `docs/retrospectives/`.
