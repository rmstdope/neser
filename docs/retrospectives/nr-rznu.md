# nr-rznu: the gliding release news

## One moving line is not cheap where SwiftShader stands in for a GPU

**What happened.** The plan assumed one unsplit line would cost almost nothing. CPU used over 10 s
of idle library, headless Chromium, 18-core Mac: with `--use-angle=swiftshader --use-gl=angle`
(as CI), wave 72-78 s, glide 55-60 s, still 0; with `--disable-gpu`, wave 3.4 s, glide 2.1 s,
still 0.

**Why.** In the SwiftShader-as-GPU setup the cost followed the area the moving element covers on
each frame: a line with no glow cost 19 s, and the same line with no glow but the glow's height
cost 64 s. Neither the letter count nor the blur was the main cost. The freeze was not reproduced
locally: a longest-frame-gap probe on efficiency cores (`taskpolicy -b`) showed the same 8 s gap
with motion off, so it measured the browser's startup.

**Cost.** About an hour of measuring.

**Prevent by.** When a bead is about what a software-drawing browser can afford, judge it by the
affected specs' durations on CI's 4-CPU runners against main's, and measure CPU per process
(CDP `SystemInfo.getProcessInfo`), not frame gaps.

**Seen before.** `docs/retrospectives/nr-oi18.md`: the SwiftShader GPU process takes about 1.6 cores on CI.

## The content-exclusion guard refused a command over a broken symlink

**What happened.** A `docker run` mounting the worktree was refused: "Broken symlink:
.../web/roms/manual_tests". The local 4-CPU container check was dropped, not worked around.

**Why.** Not established why the link is broken in a prepared worktree.

**Cost.** The local reproduction of CI's machine size.

**Prevent by.** A check in worktree preparation that `web/roms/*` links resolve.

**Seen before.** Not found.
