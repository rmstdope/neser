/**
 * The worker's side of the game host (nr-99pa.9.6): it answers the page's messages with the
 * in-page backend, strictly in the order they arrived, so input posted before a request is applied
 * before the request is answered, as the game host promises. Each reply and each input is followed
 * by the facts after it.
 */
import type { GameHost } from "./game_host";
import { sendError, transferable, type FromWorker, type HostPort, type ToWorker } from "./worker_protocol";

export function serveGameHost(port: HostPort, engine: Promise<GameHost>): void {
    // Cores that could not start are reported to each request, not left uncaught before the first.
    engine.catch(() => {});
    const send = (message: FromWorker, transfer: ArrayBuffer[] = []) => port.postMessage(message, transfer);

    async function handle(message: ToWorker) {
        let host: GameHost;
        try {
            host = await engine;
        } catch (error: unknown) {
            // The cores could not start: every request is told why, and input goes nowhere.
            if (message.kind === "request") send({ kind: "error", id: message.id, ...sendError(error), facts: null });
            return;
        }
        if (message.kind === "input") {
            try {
                host.post(message.input);
            } catch (error: unknown) {
                // A core that panicked refuses every call; the input is lost, and the host goes on.
                console.error("The game could not take an input:", error);
            }
            send({ kind: "facts", facts: host.facts() });
            return;
        }
        try {
            const reply = await host.request(message.request);
            const { value, transfer } = transferable(reply, true);
            send({ kind: "reply", id: message.id, reply: value, facts: host.facts() }, transfer);
        } catch (error: unknown) {
            send({ kind: "error", id: message.id, ...sendError(error), facts: host.facts() });
        }
    }

    let queue: Promise<void> = Promise.resolve();
    port.onmessage = (event: MessageEvent) => {
        const message = event.data as ToWorker;
        // Nothing a message does may stop the queue: every later request must still be answered.
        queue = queue.then(() => handle(message)).catch((error: unknown) => console.error("The game host could not answer:", error));
    };
}
