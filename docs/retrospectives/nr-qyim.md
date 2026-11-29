# nr-qyim — a desktop recording validation an unattended producer cannot run

## The plan's "record about 20 s on the desktop" needs a person to close the window

**What happened.** The plan's *Validation* asked for about 20 s of armwrestler recorded on the
desktop, followed by an inspection of the `.autorun`. `--create-recording` opens a window and saves
only from `finish_recording`, which runs when the window is closed. The session could not close it:
macOS refused the Apple events (`Not authorized to send Apple events to System Events`, -1743), and
the app saves nothing on SIGINT or SIGTERM, since it has no signal handler. The recording was lost.
The same validation also named flags that do not exist (`--autorun-play`, `--from-checkpoint`). The
real flags are `--create-recording` and `--playback-headless-from-checkpoint=<k>` (in
`src/platform/config/autorun.rs`), and the GBA intro flag is `--skip-bios-intro`, not
`--gba-skip-bios-intro`.

**Why.** The plan was written from memory of the CLI, and nothing checks a validation line against
the flags. No headless way to record exists, so every desktop recording needs a window someone
closes.

**Cost.** About ten minutes and two failed attempts. To finish the validation, a temporary local
test (never committed) wrote out the tests' scripted windowed recording.

**Prevent by.** In `produce-bead`'s *The plan* (Validation), a command line is copied from
`--help` output, never written from memory. A validation that needs a window closed by hand says
so, and names the scripted-recording test that stands in for it when no person is present.

**Seen before.** Nothing like it in `docs/retrospectives/`.
