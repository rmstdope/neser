# nr-qwhh.16: ares capture recipe

## What happened
Building the patched ares worked, but the first captures never arrived: ares pauses emulation
while its window is unfocused (`Input/Defocus=Pause`), so the video callback never fired and the
run sat until the timeout with no output. Then the pictures were not comparable to the goldens:
different heights, and blank SetScreen frames come out 1x1.

## Why
ares is a GUI app launched from a terminal, so it is never focused; its default is to pause.
Not established: why ares's VI output is vertically filtered even with
`DisableVideoInterfaceProcessing=true`.

## Cost
About an hour of debugging with sampling and source reading.

## Prevent by
The README's ares section now names `Input/Defocus=Allow` and the lower-case ROM extension.
`skills/n64-hardware-research` could say that ares needs the patched build to capture; left to the
navigator.

## Seen before
Nothing like it yet.
