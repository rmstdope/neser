import { beforeEach, expect, it } from "vitest";
import { PLAYER_KEY_TABLE } from "./player_key_table.fixture";
import { installPlayerKeyTable, playerKeyBindings } from "./player_keys";

beforeEach(() => {
    installPlayerKeyTable(PLAYER_KEY_TABLE);
});

it("shows no player's keys until the table is installed", () => {
    installPlayerKeyTable([]);
    expect(playerKeyBindings("nes")).toEqual([]);
});

it("gives each console its players' key texts in the table's order", () => {
    expect(playerKeyBindings("snes")).toEqual(PLAYER_KEY_TABLE[3][1]);
    expect(playerKeyBindings("gb")).toHaveLength(1);
});

it("drops entries that are not a known console paired with a list of texts", () => {
    installPlayerKeyTable([
        ["nes", ["W: Up"]],
        ["dreamcast", ["X: Go"]],
        ["gb", "W: Up"],
        ["gba"],
        "snes",
        ["snes", ["T: A", 7]],
    ]);
    expect(playerKeyBindings("nes")).toEqual(["W: Up"]);
    expect(playerKeyBindings("gb")).toEqual([]);
    expect(playerKeyBindings("gba")).toEqual([]);
    expect(playerKeyBindings("snes")).toEqual(["T: A"]);
});
