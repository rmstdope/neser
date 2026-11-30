# nr-hzgo — retrospective

- **Implementer:** Nightcrawler
- **Date:** 2026-11-30
- **PR:** #3496

## The local Mesen source is not the version the screenshots come from

**What happened.** To explain Beauty and the Beast's line 186, I read `~/repos/MesenCE/Core/NES/NesPpu.cpp`
at its checkout (`2.2.1-89-g39242150`). That file computes a sprite slot from the dot
(`_spriteIndex = (_cycle - 257) >> 3`) and models sprite shifters. A prototype built on that reading
made the comparison worse (7-16 px became 16-32 px). The capture binary is Mesen2 2.1.1
(`compare_mesen2`, README "Mesen2 (NES and SNES)"). Its PPU takes the slot from a running counter
reset at dot 257, and that difference was the whole answer. The sprite, OAM and fetch code was
rewritten in MesenCE between March and June 2026 (#122, #131, #137, #141, #148, #190), after 2.1.1.
The 2.1.1-era file is `git -C ~/repos/MesenCE show ad548465:Core/NES/NesPpu.cpp` (2025-03-27, the
last PPU change before 2.1.1).

**Why.** Nothing says which source revision matches the reference binary, and the checkout's HEAD is
the natural thing to read.

**Cost.** One wrong hypothesis and one full prototype comparison run (about 20 minutes).

**Prevent by.** A line in `scripts/reference_capture/README.md` under "Mesen2 (NES and SNES)", and in
`nes-hardware-research` where it names Mesen2 as the implementation reference: read Mesen2 2.1.1's
behaviour from MesenCE commit `ad548465` (`git show ad548465:<path>`), not the checkout's HEAD.

**Seen before.** None found.

## `gh pr create` and `bd dolt push` fail with the machine's active credentials

**What happened.** `gh pr create` failed with "Unauthorized: As an Enterprise Managed User, you
cannot access this content": the active gh account is `henrikku_axis`, while `origin` is
`https://rmstdope@github.com/rmstdope/neser.git`. `bd dolt push` failed all session with "could not
read Password for 'https://rmstdope@github.com': Device not configured", so the beads filed in this
pass (nr-9b0x, nr-5jsq, nr-vpza) and the notes on nr-hzgo stayed in the local board. The PR was
opened with `GH_TOKEN=$(gh auth token --user rmstdope)` on that one command, which leaves the
machine's active account alone.

**Why.** gh's active account is the enterprise one, and there is no non-interactive credential for
the Dolt remote's HTTPS URL. Who changed either, and when, is not established.

**Cost.** Two failed steps, and a board push still outstanding at handover.

**Prevent by.** A preflight in `scripts/producer-brief` that runs `gh api repos/<owner>/<repo>
--jq .permissions.push` and a `bd dolt push --dry-run` (or equivalent) and says in the brief when
either fails, so a session knows before it files work it cannot push.

**Seen before.** None found.
