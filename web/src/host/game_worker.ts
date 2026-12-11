/**
 * The game host's worker (nr-99pa.9.6): the emulator runs here, off the page's main thread. It
 * loads its own instance of the wasm module, makes the cores, and answers the page's messages with
 * the in-page backend. The page keeps drawing, sound, input and the pace: it asks for each frame,
 * so a hidden tab asks for none and the game freezes there as before.
 */
import init from "../../pkg/neser";
import { createInPageHost } from "./in_page_host";
import { serveGameHost } from "./serve_host";
import { makeWasmCore } from "./wasm_cores";
import type { HostPort } from "./worker_protocol";

const cores = init({ module_or_path: new URL("../../pkg/neser_bg.wasm", import.meta.url) }).then(() =>
    createInPageHost(makeWasmCore),
);

serveGameHost(self as unknown as HostPort, cores);
