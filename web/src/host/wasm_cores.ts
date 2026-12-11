/**
 * The wasm cores the game host runs (nr-99pa.9.1): the one place a core is made, so the host's
 * backend, on the page today and in a worker later, is the only code that touches one.
 */
import { WasmGb, WasmGba, WasmN64, WasmNes, WasmSnes } from "../../pkg/neser";
import type { ConsoleKind } from "../console/consoles";
import type { ActiveCore, CreateOptions } from "./game_host";

export type WasmCore = WasmNes | WasmGb | WasmGba | WasmSnes | WasmN64;

/** The running core, by console, for the escape hatch's typed reads. */
export type ActiveEmulator =
    | { kind: "nes"; inst: WasmNes }
    | { kind: "gb"; inst: WasmGb }
    | { kind: "gba"; inst: WasmGba }
    | { kind: "snes"; inst: WasmSnes }
    | { kind: "n64"; inst: WasmN64 };

/** The host's core as the console-tagged union the page's escape-hatch code narrows on. */
export function activeEmulator(core: ActiveCore<WasmCore> | null): ActiveEmulator | null {
    return core as ActiveEmulator | null;
}

export function makeWasmCore(kind: ConsoleKind, options: CreateOptions): WasmCore {
    switch (kind) {
        case "gb": {
            const gb = new WasmGb();
            gb.set_cgb_color_correction(options.cgbColorCorrection ?? false);
            gb.set_original_games_on_color(options.originalGamesOnColor ?? false);
            return gb;
        }
        case "gba": {
            const gba = WasmGba.new_with_skip_bios_intro(options.skipGbaBiosIntro ?? false);
            if (options.gbaColorCorrection !== undefined) gba.set_color_correction(options.gbaColorCorrection);
            return gba;
        }
        case "snes":
            return new WasmSnes();
        case "n64":
            return new WasmN64();
        case "nes":
            return new WasmNes();
    }
}
