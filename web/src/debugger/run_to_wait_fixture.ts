import type { RunToEvent, WaitWordsSource } from "./run_to_wait";

const IRQ_TIMER_OFF =
    "The game has the H/V timer interrupt turned off ($4200), so there is no IRQ to stop at until it turns it on.";

const EVENTS: Record<RunToEvent, [name: string, until: string]> = {
    frame: ["next frame", "the next frame"],
    scanline: ["next scanline", "the next scanline"],
    vblank: ["VBlank", "the next VBlank event"],
    stat: ["STAT", "the next STAT event"],
    hblank: ["HBlank", "the next HBlank event"],
    timer: ["Timer", "the next Timer event"],
    irq: ["IRQ", "the next IRQ event"],
};

/**
 * What the wasm export `run_to_wait_words` returns, for the tests that cannot load wasm. The words
 * are the desktop's, copied by hand: `wasm_tests.rs` pins the export against the same table, so
 * reword both together.
 */
export const agreedWaitWords: WaitWordsSource = (event, irqTimerOff) => {
    const [name, until] = EVENTS[event];
    const amberFirst = irqTimerOff && event === "irq";
    return {
        title: `Running to ${name}…`,
        first: amberFirst ? IRQ_TIMER_OFF : `The game runs on until ${until} or a breakpoint.`,
        amberFirst,
    };
};
