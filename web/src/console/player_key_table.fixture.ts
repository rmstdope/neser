/**
 * The table the wasm binding's `player_key_table()` returns, for tests that run without wasm.
 * Rust's `platform::key_bindings::KEY_BINDINGS` is the source, and its test
 * `pad_key_lines_render_every_console_as_each_shell_shows_it` pins these texts: a binding change
 * edits both.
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
    [
        "n64",
        [
            "W/A/S/D: Analog stick\n↑/←/↓/→: D-pad\nT: A\nR: B\nI/J/K/L: C buttons\nQ: Z\n1: L\nE: R\n5: Start",
        ],
    ],
];
