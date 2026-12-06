# nr-qwhh.4 — retrospective

- **Implementer:** Wolverine
- **Date:** 2026-12-06
- **PR:** #3603

## The bead's note named the wrong owner for four failures

**What happened:** nr-qwhh.3 filed the four nemu64-test `Loads from ... while using 64 bit addressing
mode` failures under nr-qwhh.4 as "FPU-owned". They are not: the failing check is `LWR result`, an
integer-core bug (a partial LWR must keep the register's upper 32 bits; only a whole-word LWR
sign-extends). nr-qwhh.2's own unit test had asserted the wrong behaviour, so the bug looked
verified. Likewise `COP3Usable (MFC3)` looked FPU-owned but wants RI even with CU3 clear.

**Why:** the known-failures list was written from test names, not from the failure text.

**Cost:** about an hour, reading the dump before the cause was clear.

**Prevent by:** when filing a `known_failures.txt` line, read the failure text in the dump
(`NEMU64_DUMP`) and name the owner from it.

**Seen before:** not established.

## nemu64-test's FPU rules are not the textbook's, and its source is the quickest reference

**What happened:** four rules were only learnt by running the suite: FCR0 reads 0x0A00 (not
0x0B00); MOV.fmt is the one FPU operation that leaves the Cause bits alone (a compiler's own
`mov.d` after an operation made every D-precision test look as if causes were lost); in FR=0 an odd
`fs` reads as the even register but an odd `ft` names its own, and results go to the named `fd`;
tininess is detected before rounding.

**Why:** the n64brew pages do not say, and the ares source (`interpreter-fpu.cpp`) agrees only in
part. The comments at the top of `thelemmy/nemu64-test` `src/tests/cop1/mod.rs` do.

**Cost:** four test rounds of about ten minutes each.

**Prevent by:** the n64-hardware-research skill now points at that comment block under nemu64-test (changed in this PR).

**Seen before:** not established.
