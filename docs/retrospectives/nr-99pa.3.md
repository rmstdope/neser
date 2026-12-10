# nr-99pa.3 — retrospective

- **Implementer:** Cyclops
- **Date:** 2026-12-10
- **PR:** #3721

## A 137 MB response from Playwright's routing closed Chrome with no error from the page

**What happened.** `node scripts/n64_bench_browser.mjs rsp` served a scene's RSP recording (137 MB)
to the page with one `route.fulfill({ path })`. Every run ended with
`page.evaluate: Target page, context or browser has been closed`, about 30 s in. The page's
`console.log` before the fetch never printed, and neither `pageerror` nor `crash` fired, so nothing
said which side died. Serving the same file as 16 MB pieces (`/tasks/<n>`), joined by the page,
works.
**Why.** Not established. A fulfilled body travels over the DevTools protocol in one message,
base64-encoded (about 182 MB here), which is a likely limit; the exact one was not found.
**Cost.** About 20 minutes, including one 6-minute `n64_bench --rsp` run whose browser half
failed, and a temporary dump hook to get a recording onto disk for runs by hand.
**Prevent by.** A note in `scripts/n64_bench_browser.mjs` (added: `PIECE`) and in architecture.md's
row for it: answer anything over a few tens of MB through Playwright's routing in pieces.
**Seen before.** None found.

## The first recording of 64Beats was 862 MB and took 2.6 GB to replay

**What happened.** Recording each task's reads, writes and copies raw, as the plan described, gave
5,349 tasks for 64Beats' 80 s with 3.2 million DMA copies (596 MB) and 51 million MFC0 reads
(mostly polling). Peak memory for `n64_bench --rsp --native-only` was 2.6 GB.
**Why.** The plan sized nothing: the microcode polls the DMA and the RDP constantly, and two
thirds of the copied bytes go *out* of DMEM, which a replay only needs to check.
**Cost.** One extra increment (the compact `Recording`: a blob pool, reads as runs, hashes for
what is only checked, 137 MB), and a 2-minute run to measure the breakdown.
**Prevent by.** When a plan records per-instruction or per-access data from a whole scene, measure
one scene's raw size in the first increment's integration test before designing the format.
**Seen before.** None found.
