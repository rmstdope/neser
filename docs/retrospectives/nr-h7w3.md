# nr-h7w3 retrospective

- **Bead:** nr-h7w3, Top Gun 2: a $2006 split write in the prefetch window lands a tile off Mesen2's at frame 3000
- **PR:** #3497

## The active `gh` account could not reach the repository

**What happened.** `gh pr create` failed with `GraphQL: Unauthorized: As an Enterprise Managed User, you cannot access this content`. `gh auth status` showed two accounts in the keyring, and the active one was an Enterprise Managed User account; the account that owns the repository was logged in but inactive. `bd dolt push` failed at the same time with `could not read Password for 'https://<owner>@github.com': Device not configured`. The permission check refused a command-scoped `GH_TOKEN` for the other account. The navigator switched the account by hand, and both commands then worked at once.

**Why.** Not established: something outside this session changed the active account. `gh auth switch` is machine-wide, so every session on the machine depends on the one account that happens to be active.

**Cost.** One navigator question and about ten minutes with a finished, gated fix and no pull request.

**Prevent by.** Check the active account before a builder starts, in `.cerebro/cerebro/scripts/launch-preflight` or `scripts/producer-brief`. For example, `gh api repos/<owner>/<repo> --jq .permissions.push` should print `true`. Then a wrong account is reported at launch rather than at the pull request, after the work is done.

**Seen before.** none found.

## The whole-library old-against-new sweep was rebuilt by hand a third time

**What happened.** The acceptance asks for a whole-library sweep, and no tool runs one. I wrote a scratch script that copies each ROM into its own directory, runs the pre- and post-change binaries with `--headless --frames 3600 --capture-every 300 --nes-palette mesen`, and compares the twelve frames byte for byte. It then runs `compare_mesen2 --neser-bin` (old and new, both NMI rules) only on the four ROMs that changed. Two avoidable stumbles on the way: `--capture-every` names files `f_0300.png` (four-digit, zero-padded), and the loop in the first command over `$F` did not word-split under zsh.

**Why.** `scripts/reference_capture/README.md` documents comparing one ROM, not the sweep. Both earlier retrospectives proposed adding it there.

**Cost.** About 20 minutes to write and check the script. The sweep then ran in about 25 minutes on 12 jobs.

**Prevent by.** A `scripts/reference_capture/sweep_old_new` command (two binaries, a ROM directory, the checkpoint list; its output is the ROMs whose frames changed), or at least the recipe in the README's *Mesen2* section, as nr-6gs and nr-kyu proposed.

**Seen before.** nr-6gs, nr-kyu.
