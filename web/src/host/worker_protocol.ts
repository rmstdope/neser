/**
 * The messages between the page and the game host's worker (nr-99pa.9.6). The page asks and posts
 * input; the worker answers each request by its id and sends the core's facts after every reply
 * and every input, so the page's `facts()` stays as current as it was with the core on the page.
 */
import type { CoreFacts, HostInput, HostRequest } from "./game_host";

/** Anything messages go through: a `Worker` on the page, the worker's own scope, a `MessagePort` in tests. */
export interface HostPort {
    postMessage(message: unknown, transfer?: Transferable[]): void;
    onmessage: ((event: MessageEvent) => void) | null;
}

/** An error as it crosses: its name kept, so the page shows "RuntimeError: unreachable" as before. */
export interface SentError {
    name: string;
    message: string;
    stack?: string;
}

export type ToWorker = { kind: "request"; id: number; request: HostRequest } | { kind: "input"; input: HostInput };

export type FromWorker =
    | { kind: "reply"; id: number; reply: unknown; facts: CoreFacts | null }
    /** A request failed: an `Error` as `sent`, anything else (a core's refusal is a string) as `value`. */
    | { kind: "error"; id: number; sent: SentError | null; value: unknown; facts: CoreFacts | null }
    | { kind: "facts"; facts: CoreFacts | null };

/** Whether a typed array covers its whole buffer, so the buffer can be handed over as it is. */
function ownsBuffer(view: ArrayBufferView): boolean {
    // A page that is not cross-origin isolated, as this one is not, has no SharedArrayBuffer at all.
    const shared = typeof SharedArrayBuffer !== "undefined" && view.buffer instanceof SharedArrayBuffer;
    return !shared && view.byteOffset === 0 && view.byteLength === view.buffer.byteLength;
}

/**
 * `value` ready to post, and the buffers to transfer with it. A typed array that is a view into a
 * larger buffer (the SNES and N64 frames are views into wasm memory) is replaced by a copy of its
 * own bytes, because a structured clone would copy the whole buffer and a transfer would take the
 * core's memory away; the copy is always transferred. A typed array that owns its buffer is
 * transferred only with `transferOwned`: the worker hands its replies over, while the page keeps
 * what it sends (the game's file, a save) for itself.
 */
export function transferable<T>(value: T, transferOwned: boolean): { value: T; transfer: ArrayBuffer[] } {
    const transfer = new Set<ArrayBuffer>();
    const walk = (item: unknown, depth: number): unknown => {
        if (ArrayBuffer.isView(item)) {
            if (ownsBuffer(item)) {
                if (transferOwned) transfer.add(item.buffer as ArrayBuffer);
                return item;
            }
            const copy = (item as Uint8Array).slice();
            transfer.add(copy.buffer);
            return copy;
        }
        if (item === null || typeof item !== "object" || depth > 4) return item;
        let changed = false;
        const entries = Object.entries(item).map(([key, inner]) => {
            const next = walk(inner, depth + 1);
            if (next !== inner) changed = true;
            return [key, next] as const;
        });
        if (!changed) return item;
        return Array.isArray(item) ? entries.map(([, inner]) => inner) : Object.fromEntries(entries);
    };
    const ready = walk(value, 0) as T;
    return { value: ready, transfer: [...transfer] };
}

/** An error the worker caught, as it is posted. */
export function sendError(error: unknown): { sent: SentError | null; value: unknown } {
    if (error instanceof Error) return { sent: { name: error.name, message: error.message, stack: error.stack }, value: null };
    try {
        return { sent: null, value: structuredClone(error) };
    } catch {
        return { sent: null, value: String(error) };
    }
}

/** The error the page rejects with: an `Error` again, with the name it had in the worker. */
export function receivedError(sent: SentError | null, value: unknown): unknown {
    if (!sent) return value;
    const error = new Error(sent.message);
    error.name = sent.name;
    if (sent.stack) error.stack = sent.stack;
    return error;
}
