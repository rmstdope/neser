/**
 * The game host as the page sees it when the core runs in a Web Worker (nr-99pa.9.6): every
 * request is a message answered by its id, every input a message applied in order, and the facts
 * are the ones the worker sent last, after its last reply or input. Nothing here touches wasm.
 */
import type { CoreFacts, GameHost, HostInput, HostRequest, ReplyTo } from "./game_host";
import { receivedError, transferable, type FromWorker, type HostPort, type ToWorker } from "./worker_protocol";

/** The host over `port`. `failed` rejects whatever is still waiting, and everything asked later. */
export function createWorkerHost(port: HostPort): GameHost & { failed(error: unknown): void; answered(): boolean } {
    let next = 1;
    const pending = new Map<number, { resolve(value: unknown): void; reject(error: unknown): void }>();
    let facts: CoreFacts | null = null;
    let generation = 0;
    let broken: { error: unknown } | null = null;
    let answered = false;

    port.onmessage = (event: MessageEvent) => {
        const message = event.data as FromWorker;
        answered = true;
        facts = message.facts;
        if (message.kind === "facts") return;
        const waiting = pending.get(message.id);
        if (!waiting) return;
        pending.delete(message.id);
        if (message.kind === "reply") waiting.resolve(message.reply);
        else waiting.reject(receivedError(message.sent, message.value));
    };

    function send(message: ToWorker) {
        const { value, transfer } = transferable(message, false);
        port.postMessage(value, transfer);
    }

    return {
        request<R extends HostRequest>(request: R): Promise<ReplyTo<R>> {
            // A new core from the moment it is asked for: a debugger call made after this is not the old core's.
            if (request.type === "create" || request.type === "drop") generation++;
            if (broken) return Promise.reject(broken.error);
            const id = next++;
            return new Promise<ReplyTo<R>>((resolve, reject) => {
                pending.set(id, { resolve: resolve as (value: unknown) => void, reject });
                send({ kind: "request", id, request });
            });
        },
        post(input: HostInput) {
            if (!broken) send({ kind: "input", input });
        },
        facts: () => facts,
        generation: () => generation,
        /** Whether the worker has sent anything yet, so it started. */
        answered: () => answered,
        failed(error: unknown) {
            broken = { error };
            for (const waiting of pending.values()) waiting.reject(error);
            pending.clear();
        },
    };
}
