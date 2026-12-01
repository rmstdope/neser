# nr-i8g9 — retrospective

- **Implementer:** Wolverine
- **Date:** 2026-12-01
- **PR:** #3534

## Shipping sent the pull request back three times for conflicts with main

**What happened.** `ship` returned #3534 as conflicting at 10:13, 10:55 and 12:00 on 2026-12-01, after
nr-hhfy.4, nr-famo and nr-hhfy.5 merged. During the third rebuild a fourth bead, nr-fqll, merged
within minutes and conflicted again. All of them edit the shared SNES debugger controller, the web
waiting card, `snes-debugger.integration.spec.ts` or the long table rows in `architecture.md`.

**Why.** Several beads on one debugger were in flight at once, and each merge landed while this one
waited for its checks. `architecture.md` keeps a whole module's description on one table line, so
any two beads that describe the same module conflict.

**Cost.** Three extra builder passes, each with a rebase and a full gate (about 10 minutes of gate
per run on this machine), and a fourth rebase and gate inside the third pass.

**Prevent by.** Ranking: beads that touch `web/src/debugger/` and `src/snes/debugging/` should carry
`blocks` dependencies on each other instead of being built side by side. And splitting the
`run_to_wait.rs` and `web/src/debugger/` rows of `architecture.md` into one line per bead's concern.

## A rebase with its conflicts resolved did not compile

**What happened.** After nr-hhfy.5, one conflict in `controller.rs` was resolved, but this branch's
tests still passed `&snes` to `enter_debugger` and `open`, which now take `&mut Snes`. Git merged
those lines cleanly; `./scripts/gate-full.sh` failed with four E0308 errors.

**Why.** A signature changed on main and the callers added on the branch were new lines.

**Cost.** One failed gate run.

**Prevent by.** Nothing beyond the existing rule to gate the rebased head, which caught it.

## This bead's agreed words quoted a line another bead replaced before it shipped

**What happened.** The acceptance lists "Continue (F5) lets it run freely." as unchanged. nr-fqll
merged first and replaced that line in the browser with "Pause (F5) stops it where it is.". Its own
acceptance says the rule covers Super Nintendo work still to come, so the browser took the new line
and the desktop kept the old one. The decision is in this bead's design under *Decided by me*.

**Why.** The two experiences were agreed separately, and this bead's text was not amended when
nr-fqll's was widened to the Super Nintendo panel.

**Cost.** A read of nr-fqll's acceptance to settle which line ships.

**Prevent by.** `agree-experience`: when an agreement replaces a string, search open beads'
acceptances for it and amend them in the same sitting.

**Seen before.** nr-gghl.2 (two sibling agreements quoting one shared string, with nr-516e.2).

## A browser test passed locally and failed on both CI attempts

**What happened.** "Run to IRQ pressed twice" expected the first press to raise the panel's frame
number. CI read the same number (23, then 20 on the retry), and shipping parked the pull request.
Rogue reproduced it by waiting 1.5 s before F5.

**Why.** The SNES frame count rises as VBlank begins, and F5 holds a running game there, so the
timer match at line 0 that follows carries the same number. Locally F5 landed before the ROM's
countdown had ended, so the first match came frames later and the assertion held.

**Cost.** One parked pull request and a fourth builder pass.

**Prevent by.** In a browser spec on the SNES panel, assert where a stop lands (`Scanline:`), and
count frames only between two stops of the same kind. A Rust controller test already did.

**Seen before.** Nothing found.
