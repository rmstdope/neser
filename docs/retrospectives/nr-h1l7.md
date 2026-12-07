# nr-h1l7: three rasterizer faults were filed as video interface effects

**What happened:** goldens approved by eye, and counts explained as "ares shows no shapes" or "VI
filter", hid three RDP faults. A replay through angrylion found them in minutes. The ares build
that drew only background for nr-iyau drew the same ROMs here (empty settings file).

**Why:** no checked-in angrylion replay, so the tie-break was only run where somebody rebuilt it.
The ares difference is not established.

**Cost:** the harness was built a third time; each test-binary launch took minutes on a loaded
machine.

**Prevent by:** a replay tool in `scripts/reference_capture/` that dumps RDRAM and commands from
NESER and runs angrylion's core (`scripts/reference_capture/README.md`, "The tie-break").

**Seen before:** nr-iyau.
