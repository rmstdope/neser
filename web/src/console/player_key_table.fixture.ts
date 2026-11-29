/**
 * The table the wasm binding's `player_key_table()` returns, for tests that run without wasm.
 * Rust's `platform::key_bindings::KEY_BINDINGS` is the source: `wasm.rs` pins the texts it renders
 * and `wasm_tests.rs` pins the binding to them.
 */
export const PLAYER_KEY_TABLE: readonly (readonly [string, readonly string[]])[] = [
    ["nes", ["W/A/S/D: D-Pad\nR: B\nT: A\n4: Select\n5: Start", "I/J/K/L: D-Pad\nO: B\nP: A\n9: Select\n0: Start"]],
    ["gb", ["W/A/S/D: D-Pad\nR: B\nT: A\n4: Select\n5: Start"]],
    ["gba", ["W/A/S/D: D-Pad\nR: B\nT: A\nQ: L\nE: R\n4: Select\n5: Start"]],
    [
        "snes",
        [
            "W/A/S/D: D-Pad\nR: B\nT: A\nY: X\nG: Y\nQ: L\nE: R\n4: Select\n5: Start",
            "I/J/K/L: D-Pad\nP: B\nO: A\n9: Select\n0: Start",
        ],
    ],
];
