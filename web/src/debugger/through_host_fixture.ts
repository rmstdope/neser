// A test's fake core as the debugger panels reach it through the game host (nr-99pa.9.4): every
// call is a `debug` message, answered a turn later, so a test proves the panel waits for the
// answer, and a call the host does not forward is missing, as it would be on the page.

import { hostDebugger, type HostDebugger, type HostRequest } from "../host/game_host";

/** `fake`'s debugger calls, each one a `debug` message answered on a later turn. */
export function throughHost<C extends object>(fake: C): HostDebugger<C> {
    const calls = fake as unknown as Record<string, (...args: unknown[]) => unknown>;
    return hostDebugger<C>({
        request: (request: HostRequest) => {
            if (request.type !== "debug") throw new Error(`not a debugger call: ${request.type}`);
            return Promise.resolve().then(() => {
                const call = calls[request.method];
                if (typeof call !== "function") throw new Error(`the fake core has no ${request.method}`);
                return (call.apply(fake, request.args) ?? null) as never;
            });
        },
    });
}

/** Lets every answer on its way arrive, and the panel be drawn with it. */
export async function settle(): Promise<void> {
    for (let turn = 0; turn < 200; turn++) await Promise.resolve();
}
