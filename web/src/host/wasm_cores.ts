/**
 * The wasm cores the game host runs (nr-99pa.9.1): the one place a core is made, so the host's
 * backend, on the page today and in a worker later, is the only code that touches one.
 */
import { WasmGb, WasmGba, WasmN64, WasmNes, WasmSnes } from "../../pkg/neser";
import type { ConsoleKind } from "../console/consoles";
import type { CreateOptions } from "./game_host";

export type WasmCore = WasmNes | WasmGb | WasmGba | WasmSnes | WasmN64;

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
        case "n64": {
            const n64 = new WasmN64();
            if (options.n64JoinHalves !== undefined) n64.set_join_halves(options.n64JoinHalves);
            return n64;
        }
        case "nes":
            return new WasmNes();
    }
}
