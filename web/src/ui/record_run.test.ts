/**
 * @vitest-environment jsdom
 */
import { deflateRawSync } from "node:zlib";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { clock, createRecordRun, ejectSaves, length, recordUnavailable, resetDiscards, type RecordGame, type RunStatus } from "./record_run";

const ZELDA: RecordGame = { title: "Zelda", romName: "Zelda.nes", fileBase: "Zelda", fps: 60, system: "nes" };
const TETRIS: RecordGame = { title: "Tetris", romName: "Tetris.gb", fileBase: "Tetris", fps: 60, system: "gb" };
const CRYSTAL: RecordGame = { title: "Pokémon Crystal", romName: "Pokémon Crystal.gbc", fileBase: "Pokémon Crystal", fps: 60, system: "cgb" };

/** A run of `seconds` at 60 frames a second with checkpoints at the given seconds. */
function runBytes(seconds: number, checkpointSeconds: number[] = []): Uint8Array {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: seconds * 60 }],
        checkpoints: checkpointSeconds.map((s) => ({ frame_index: s * 60 - 1, screen_crc: 0, state_bytes: [] })),
    };
    return new TextEncoder().encode(JSON.stringify(file));
}

/** A 30-second run recorded on a Game Boy ("Dmg") or Game Boy Color ("Cgb"), its checkpoint at 10 seconds. */
function gbRunBytes(busType: "Dmg" | "Cgb"): Uint8Array {
    const state = [...new TextEncoder().encode(JSON.stringify({ version: 1, bus: { bus_type: busType } }))];
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 30 * 60 }],
        checkpoints: [{ frame_index: 599, screen_crc: 0, state_bytes: state }],
    };
    return new TextEncoder().encode(JSON.stringify(file));
}

const FUSION: RecordGame = { title: "Metroid Fusion", romName: "Metroid Fusion.gba", fileBase: "Metroid Fusion", fps: 60, system: "gba" };

/** A 30-second run recorded on a Game Boy Advance, whose checkpoint state is packed (nr-gghl.2). */
function gbaRunBytes(): Uint8Array {
    const state = [..."NSZ1"].map((c) => c.charCodeAt(0)).concat([0x78, 0x01]);
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 30 * 60 }],
        checkpoints: [{ frame_index: 599, screen_crc: 0, state_bytes: state }],
    };
    return new TextEncoder().encode(JSON.stringify(file));
}

const DKC: RecordGame = { title: "Donkey Kong Country", romName: "Donkey Kong Country.smc", fileBase: "Donkey Kong Country", fps: 60, system: "snes" };

/** A 30-second run recorded on a Super Nintendo, its checkpoint state plain (nr-ughd.2). */
function snesRunBytes(): Uint8Array {
    const state = [...new TextEncoder().encode(JSON.stringify({ version: 1, rom_identity: { crc32: 1 }, bus: {} }))];
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: 30 * 60 }],
        checkpoints: [{ frame_index: 599, screen_crc: 0, state_bytes: state }],
    };
    return new TextEncoder().encode(JSON.stringify(file));
}

describe("the times", () => {
    it("Given seconds, When shown as a clock, Then it is mm:ss padded", () => {
        expect(clock(83)).toBe("01:23");
        expect(clock(0)).toBe("00:00");
        expect(clock(3665)).toBe("61:05");
    });

    it("Given seconds, When shown as a length, Then minutes are not padded", () => {
        expect(length(134)).toBe("2:14");
        expect(length(27)).toBe("0:27");
    });
});

describe("what Eject and Reset do to a run", () => {
    // Read from the core alone: a game stopped on an error is no longer running, but its recording is still there.
    const core = (active: boolean, recording: boolean, replaying: boolean) => ({
        is_autorun_active: () => active,
        autorun_is_recording: () => recording,
        autorun_is_replaying: () => replaying,
    });

    it("Given a recording, Then Eject saves it and Reset throws it away", () => {
        expect(ejectSaves(core(true, true, false))).toBe(true);
        expect(resetDiscards(core(true, true, false))).toBe(true);
    });

    it("Given a Keep-recording run still replaying, Then Eject saves nothing and Reset throws it away, since what it would record no longer follows the run", () => {
        expect(ejectSaves(core(true, true, true))).toBe(false);
        expect(resetDiscards(core(true, true, true))).toBe(true);
    });

    it("Given a pure replay or no run, Then neither saves nor throws away", () => {
        expect(ejectSaves(core(true, false, true))).toBe(false);
        expect(resetDiscards(core(true, false, true))).toBe(false);
        expect(ejectSaves(core(false, false, false))).toBe(false);
        expect(resetDiscards(core(false, false, false))).toBe(false);
    });
});

describe("why the Record button is greyed", () => {
    const ok = { game: true, fromFile: true, together: false };

    it("Given a game of any console from a file, Then it is available", () => {
        expect(recordUnavailable(ok)).toBeNull();
    });

    it("Given no game started, Then the tip says to start a game", () => {
        expect(recordUnavailable({ ...ok, game: false })).toBe("Start a game to record or replay a run.");
    });

    it("Given a bundled game, Then the tip says recording works for games opened from a file, naming no console", () => {
        expect(recordUnavailable({ ...ok, fromFile: false })).toBe("Recording works for games opened from a file.");
    });

    it("Given playing together, Then that is the reason, whatever the game", () => {
        expect(recordUnavailable({ ...ok, together: true })).toBe("Not while playing together.");
        expect(recordUnavailable({ game: false, fromFile: false, together: true })).toBe("Not while playing together.");
    });
});

function setup(readFile = async (file: File) => (file as File & { bytes_: Uint8Array }).bytes_, game: RecordGame = ZELDA) {
    document.body.innerHTML = `
        <button id="record-open" data-icon="record">Record</button>
        <dialog id="record-panel"><div class="netplay-head"><h2 id="record-title">Record a run</h2>
        <button id="record-close">Close</button></div><div id="record-body"></div></dialog>
        <div id="rec-overlay" class="rec-overlay hidden" aria-hidden="true"></div>`;
    let status: RunStatus = { kind: "idle" };
    let unavailable: string | null = null;
    const deps = {
        dialog: document.getElementById("record-panel") as HTMLDialogElement,
        title: document.getElementById("record-title") as HTMLElement,
        body: document.getElementById("record-body") as HTMLElement,
        closeButton: document.getElementById("record-close") as HTMLButtonElement,
        openButton: document.getElementById("record-open") as HTMLButtonElement,
        badge: document.getElementById("rec-overlay") as HTMLElement,
        status: () => status,
        unavailable: () => unavailable,
        game: () => game,
        startRecording: vi.fn(),
        replay: vi.fn(),
        stopAndSave: vi.fn(),
        throwAway: vi.fn(),
        stopReplay: vi.fn(),
        onOpen: vi.fn(),
        onClose: vi.fn(),
        readFile,
    };
    const run = createRecordRun(deps);
    return {
        run,
        deps,
        setStatus: (s: RunStatus) => {
            status = s;
            run.refresh();
        },
        setUnavailable: (u: string | null) => {
            unavailable = u;
            run.refresh();
        },
    };
}

const body = () => document.getElementById("record-body")!;
const button = (label: string) =>
    [...body().querySelectorAll("button")].find((b) => b.textContent === label) as HTMLButtonElement | undefined;
const text = () => body().textContent ?? "";

async function choose(name: string, bytes: Uint8Array) {
    const input = body().querySelector<HTMLInputElement>('input[type="file"]')!;
    const file = Object.assign(new File([], name), { bytes_: bytes });
    Object.defineProperty(input, "files", { value: [file], configurable: true });
    input.dispatchEvent(new Event("change"));
    // A packed state is inflated before the window draws the file, which takes more than a tick.
    if (body().closest("dialog[open]")) await vi.waitFor(() => expect(body().textContent).toContain(name));
    else await new Promise((r) => setTimeout(r, 0));
}

describe("the Record button", () => {
    beforeEach(() => document.body.replaceChildren());

    it("Given nothing running, Then it reads Record with the tip Record, as every top-bar button has a tip", () => {
        setup();
        const open = document.getElementById("record-open")!;
        expect(open.textContent).toBe("Record");
        expect(open.dataset.tip).toBe("Record");
        expect(open.getAttribute("aria-disabled")).toBeNull();
    });

    it("Given the game cannot be recorded, Then it is greyed in place with the reason as its tip, still reachable by Tab, and does not open", () => {
        const { setUnavailable, run } = setup();
        setUnavailable("Not while playing together.");
        const open = document.getElementById("record-open") as HTMLButtonElement;
        expect(open.getAttribute("aria-disabled")).toBe("true");
        expect(open.dataset.tip).toBe("Not while playing together.");
        expect(open.disabled).toBe(false);
        open.click();
        expect(run.isOpen()).toBe(false);
    });

    it("Given a recording, Then it is a red chip with the clock, shortened on a phone", () => {
        const { setStatus } = setup();
        setStatus({ kind: "recording", seconds: 83 });
        const open = document.getElementById("record-open")!;
        expect(open.dataset.tone).toBe("rec");
        expect(open.textContent).toBe("Recording 01:23");
        expect(open.querySelector(".netplay-chip-long")!.textContent).toBe("Recording ");
        expect(open.getAttribute("aria-label")).toBe("Recording 01:23");
    });

    it("Given a replay, Then it is a green chip with time played of the run's length", () => {
        const { setStatus } = setup();
        setStatus({ kind: "replaying", seconds: 62, lengthSeconds: 134 });
        const open = document.getElementById("record-open")!;
        expect(open.dataset.tone).toBe("rep");
        expect(open.textContent).toBe("▶ Replaying 01:02 / 2:14");
        const short = [...open.childNodes].filter((n) => !(n instanceof HTMLElement && n.classList.contains("netplay-chip-long")));
        expect(short.map((n) => n.textContent).join("")).toBe("▶ 01:02");
    });

    it("Given a recording or a replay, Then the chip keeps the tip Record", () => {
        const { setStatus } = setup();
        const open = document.getElementById("record-open")!;
        setStatus({ kind: "recording", seconds: 3 });
        expect(open.dataset.tip).toBe("Record");
        setStatus({ kind: "replaying", seconds: 1, lengthSeconds: 9 });
        expect(open.dataset.tip).toBe("Record");
    });

    // nr-m4cl: in a very narrow window the chip is only its dot, and these words are its hint there.
    it("Given a recording or a replay, Then the chip carries its full words for the dot's hint, the same as its screen-reader name", () => {
        const { setStatus } = setup();
        const open = document.getElementById("record-open")!;
        setStatus({ kind: "recording", seconds: 42 });
        expect(open.dataset.chipTip).toBe("Recording 00:42");
        setStatus({ kind: "replaying", seconds: 12, lengthSeconds: 65 });
        expect(open.dataset.chipTip).toBe("Replaying 00:12 / 1:05");
        expect(open.dataset.chipTip).toBe(open.getAttribute("aria-label"));
        expect(open.querySelector(".record-arrow")!.textContent).toBe("▶ ");
    });

    it("Given a run ends, Then the button has no chip words", () => {
        const { setStatus } = setup();
        const open = document.getElementById("record-open")!;
        setStatus({ kind: "recording", seconds: 42 });
        setStatus({ kind: "idle" });
        expect(open.dataset.chipTip).toBeUndefined();
    });

    it("Given the game can be recorded again after it could not, Then the reason gives way to the tip Record", () => {
        const { setUnavailable } = setup();
        const open = document.getElementById("record-open")!;
        setUnavailable("Not while playing together.");
        setUnavailable(null);
        expect(open.dataset.tip).toBe("Record");
    });

    it("Given a run going while the game cannot be recorded any more, Then the chip still shows and opens", () => {
        const { setStatus, setUnavailable, run } = setup();
        setUnavailable("Start an NES game to record or replay a run.");
        setStatus({ kind: "recording", seconds: 1 });
        const open = document.getElementById("record-open") as HTMLButtonElement;
        expect(open.getAttribute("aria-disabled")).toBeNull();
        open.click();
        expect(run.isOpen()).toBe(true);
    });
});

describe("the fullscreen badge", () => {
    beforeEach(() => document.body.replaceChildren());

    it("Given nothing running, Then it is hidden", () => {
        setup();
        expect(document.getElementById("rec-overlay")!.classList.contains("hidden")).toBe(true);
    });

    it("Given a recording, Then it reads REC and the clock, red", () => {
        const { setStatus } = setup();
        setStatus({ kind: "recording", seconds: 83 });
        const badge = document.getElementById("rec-overlay")!;
        expect(badge.classList.contains("hidden")).toBe(false);
        expect(badge.dataset.tone).toBe("rec");
        expect(badge.textContent).toBe("REC 01:23");
        expect(badge.querySelector(".rec-dot")).not.toBeNull();
    });

    it("Given a replay, Then it reads REPLAY with time of length, green", () => {
        const { setStatus } = setup();
        setStatus({ kind: "replaying", seconds: 62, lengthSeconds: 134 });
        const badge = document.getElementById("rec-overlay")!;
        expect(badge.dataset.tone).toBe("rep");
        expect(badge.textContent).toBe("▶ REPLAY 01:02 / 2:14");
    });
});

describe("the Record a run window", () => {
    beforeEach(() => document.body.replaceChildren());

    it("Given it opens, Then it pauses the game, holds both cards and focuses Start recording", () => {
        const { run, deps } = setup();
        run.open();
        expect(deps.onOpen).toHaveBeenCalled();
        expect(document.getElementById("record-title")!.textContent).toBe("Record a run");
        expect(text()).toContain("The game pauses while this is open.");
        expect(text()).toContain("Record from the start");
        expect(text()).toContain("Zelda restarts from the beginning. Everything you press is recorded until you stop.");
        expect(text()).toContain("Replay a run");
        expect(text()).toContain("Play back a run you saved earlier.");
        expect(document.activeElement).toBe(button("● Start recording"));
    });

    it("Given nothing chosen, Then Replay a run shows only Choose a run…", () => {
        const { run } = setup();
        run.open();
        expect(button("Choose a run…")).toBeDefined();
        expect(button("▶ Replay")).toBeUndefined();
        expect(text()).not.toContain("Start at");
        expect(text()).not.toContain("Keep recording");
    });

    it("Given Start recording is pressed, Then the window closes and recording starts", () => {
        const { run, deps } = setup();
        run.open();
        button("● Start recording")!.click();
        expect(run.isOpen()).toBe(false);
        expect(deps.onClose).toHaveBeenCalled();
        expect(deps.startRecording).toHaveBeenCalled();
    });

    it("Given a run with checkpoints is chosen, Then it shows its name and length, Start at, Keep recording and Replay", async () => {
        const { run } = setup();
        run.open();
        await choose("Zelda.autorun", runBytes(134, [27, 54]));
        expect(text()).toContain("Zelda.autorun · 2:14");
        expect(button("Choose another…")).toBeDefined();
        const select = body().querySelector("select")!;
        expect([...select.options].map((o) => o.textContent)).toEqual([
            "The beginning",
            "Checkpoint 1 · 0:27",
            "Checkpoint 2 · 0:54",
        ]);
        expect(text()).toContain("Start at");
        expect(text()).toContain("Keep recording when the replay ends");
        expect(button("▶ Replay")!.disabled).toBe(false);
    });

    it("Given a run with no checkpoints, Then the Start at row is left out", async () => {
        const { run } = setup();
        run.open();
        await choose("Zelda.autorun", runBytes(10));
        expect(body().querySelector("select")).toBeNull();
        expect(text()).not.toContain("Start at");
        expect(button("▶ Replay")).toBeDefined();
    });

    it("Given Replay is pressed, Then the window closes and the run plays from the chosen point", async () => {
        const { run, deps } = setup();
        run.open();
        const bytes = runBytes(134, [27, 54]);
        await choose("Zelda.autorun", bytes);
        const select = body().querySelector("select")!;
        select.value = "1";
        select.dispatchEvent(new Event("change"));
        const keep = body().querySelector<HTMLInputElement>('input[type="checkbox"]')!;
        keep.checked = true;
        keep.dispatchEvent(new Event("change"));
        button("▶ Replay")!.click();
        expect(run.isOpen()).toBe(false);
        expect(deps.replay).toHaveBeenCalledWith(bytes, 1, true);
    });

    it("Given The beginning, Then Replay starts at no checkpoint", async () => {
        const { run, deps } = setup();
        run.open();
        const bytes = runBytes(30, [10]);
        await choose("Zelda.autorun", bytes);
        button("▶ Replay")!.click();
        expect(deps.replay).toHaveBeenCalledWith(bytes, null, false);
    });

    it("Given a file that is not a run, Then a red error shows and Replay is greyed", async () => {
        const { run } = setup();
        run.open();
        await choose("notes.txt", new TextEncoder().encode("hello"));
        const error = body().querySelector('[data-tone="err"]')!;
        expect(error.textContent).toBe("Couldn’t read this file. Choose a run saved by NESER.");
        expect(text()).toContain("notes.txt");
        expect(button("▶ Replay")!.disabled).toBe(true);
        expect(body().querySelector("select")).toBeNull();
    });

    it("Given a file the browser cannot read, Then it shows as one that is not a run", async () => {
        const { run } = setup(async () => {
            throw new Error("gone");
        });
        run.open();
        const input = body().querySelector<HTMLInputElement>('input[type="file"]')!;
        Object.defineProperty(input, "files", { value: [new File([], "lost.autorun")], configurable: true });
        input.dispatchEvent(new Event("change"));
        await new Promise((r) => setTimeout(r, 0));
        expect(body().querySelector('[data-tone="err"]')!.textContent).toBe("Couldn’t read this file. Choose a run saved by NESER.");
        expect(button("▶ Replay")!.disabled).toBe(true);
    });

    it("Given another game's run, Then an amber warning shows and replaying is still allowed", async () => {
        const { run } = setup();
        run.open();
        await choose("Mario.autorun", runBytes(30, [10]));
        const warning = body().querySelector('[data-tone="warn"]')!;
        expect(warning.textContent).toBe("⚠ This run was recorded on Mario.nes. It may not play correctly on Zelda.");
        expect(body().querySelector("select")).not.toBeNull();
        expect(button("▶ Replay")!.disabled).toBe(false);
    });

    it("Given the run's file name differs only in case, Then there is no warning", async () => {
        const { run } = setup();
        run.open();
        await choose("zelda.autorun", runBytes(30));
        expect(body().querySelector('[data-tone="warn"]')).toBeNull();
    });

    it("Given a chosen run, When the window closes without replaying, Then it is forgotten", async () => {
        const { run } = setup();
        run.open();
        await choose("Zelda.autorun", runBytes(30));
        run.close();
        run.open();
        expect(button("Choose a run…")).toBeDefined();
        expect(button("▶ Replay")).toBeUndefined();
    });

    it("Given Esc, Then the window closes, the game resumes and focus returns to Record", () => {
        const { run, deps } = setup();
        run.open();
        const cancel = new Event("cancel", { cancelable: true });
        document.getElementById("record-panel")!.dispatchEvent(cancel);
        expect(run.isOpen()).toBe(false);
        expect(deps.onClose).toHaveBeenCalled();
        expect(document.activeElement).toBe(document.getElementById("record-open"));
    });

    it("Given ✕, Then the window closes", () => {
        const { run } = setup();
        run.open();
        (document.getElementById("record-close") as HTMLButtonElement).click();
        expect(run.isOpen()).toBe(false);
    });
});

describe("a run from another console (nr-516e.2)", () => {
    beforeEach(() => document.body.replaceChildren());
    const bytesOf = async (file: File) => (file as File & { bytes_: Uint8Array }).bytes_;

    /** The run is refused as "Couldn't read" is: a red line, Replay greyed, no Start at or Keep recording. */
    function expectRefused(line: string) {
        const error = body().querySelector('[data-tone="err"]')!;
        expect(error.textContent).toBe(line);
        expect(error.getAttribute("role")).toBe("alert");
        expect(button("▶ Replay")!.disabled).toBe(true);
        expect(body().querySelector("select")).toBeNull();
        expect(text()).not.toContain("Start at");
        expect(text()).not.toContain("Keep recording");
        expect(body().querySelector('[data-tone="warn"]')).toBeNull();
    }

    it("Given a Game Boy run while an NES game runs, Then it is refused in red", async () => {
        const { run } = setup();
        run.open();
        await choose("Tetris.autorun", gbRunBytes("Dmg"));
        expectRefused("This run was recorded on a Game Boy game, so it can’t be replayed on an NES game.");
        expect(text()).toContain("Tetris.autorun · 0:30");
    });

    it("Given a Game Boy Color run while an NES game runs, Then the line names the Game Boy Color", async () => {
        const { run } = setup();
        run.open();
        await choose("Crystal.autorun", gbRunBytes("Cgb"));
        expectRefused("This run was recorded on a Game Boy Color game, so it can’t be replayed on an NES game.");
    });

    it("Given an NES run while a Game Boy game runs, Then it is refused in red", async () => {
        const { run } = setup(bytesOf, TETRIS);
        run.open();
        await choose("Tetris.autorun", runBytes(30, [10]));
        expectRefused("This run was recorded on an NES game, so it can’t be replayed on a Game Boy game.");
    });

    it("Given an NES run while a Game Boy Color game runs, Then the line names the Game Boy Color", async () => {
        const { run } = setup(bytesOf, CRYSTAL);
        run.open();
        await choose("Zelda.autorun", runBytes(30));
        expectRefused("This run was recorded on an NES game, so it can’t be replayed on a Game Boy Color game.");
    });

    it("Given a refused run, When another file is chosen, Then the red line goes", async () => {
        const { run } = setup();
        run.open();
        await choose("Tetris.autorun", gbRunBytes("Dmg"));
        await choose("Zelda.autorun", runBytes(30, [10]));
        expect(body().querySelector('[data-tone="err"]')).toBeNull();
        expect(button("▶ Replay")!.disabled).toBe(false);
        expect(body().querySelector("select")).not.toBeNull();
    });

    it("Given a Game Boy run of another game on a Game Boy Color game, Then the amber warning shows and it can be replayed", async () => {
        const { run, deps } = setup(bytesOf, CRYSTAL);
        run.open();
        const bytes = gbRunBytes("Dmg");
        await choose("Tetris.autorun", bytes);
        expect(body().querySelector('[data-tone="err"]')).toBeNull();
        expect(body().querySelector('[data-tone="warn"]')!.textContent).toBe("⚠ This run was recorded on Tetris.gb. It may not play correctly on Pokémon Crystal.");
        expect(body().querySelector("select")).not.toBeNull();
        expect(text()).toContain("Keep recording when the replay ends");
        button("▶ Replay")!.click();
        expect(deps.replay).toHaveBeenCalledWith(bytes, null, false);
    });

    it("Given a Game Boy Color run of another game on a Game Boy game, Then the warning names it with .gbc", async () => {
        const { run } = setup(bytesOf, TETRIS);
        run.open();
        await choose("Crystal.autorun", gbRunBytes("Cgb"));
        expect(body().querySelector('[data-tone="warn"]')!.textContent).toBe("⚠ This run was recorded on Crystal.gbc. It may not play correctly on Tetris.");
    });

    it("Given the game's own run recorded on the other Game Boy, Then there is no warning", async () => {
        const { run } = setup(bytesOf, TETRIS);
        run.open();
        await choose("tetris.autorun", gbRunBytes("Cgb"));
        expect(body().querySelector('[data-tone="warn"]')).toBeNull();
        expect(body().querySelector('[data-tone="err"]')).toBeNull();
    });

    // ── the Game Boy Advance (nr-gghl.2) ──

    it("Given an NES run while a Game Boy Advance game runs, Then it is refused in red", async () => {
        const { run } = setup(bytesOf, FUSION);
        run.open();
        await choose("Zelda.autorun", runBytes(30, [10]));
        expectRefused("This run was recorded on an NES game, so it can’t be replayed on a Game Boy Advance game.");
        expect(text()).toContain("Zelda.autorun · 0:30");
    });

    it("Given a Game Boy run while a Game Boy Advance game runs, Then it is refused in red", async () => {
        const { run } = setup(bytesOf, FUSION);
        run.open();
        await choose("Tetris.autorun", gbRunBytes("Dmg"));
        expectRefused("This run was recorded on a Game Boy game, so it can’t be replayed on a Game Boy Advance game.");
    });

    it("Given a Game Boy Advance run while a Game Boy Color game runs, Then it is refused in red", async () => {
        const { run } = setup(bytesOf, CRYSTAL);
        run.open();
        await choose("Minish Cap.autorun", gbaRunBytes());
        expectRefused("This run was recorded on a Game Boy Advance game, so it can’t be replayed on a Game Boy Color game.");
    });

    it("Given a Game Boy Advance run while an NES game runs, Then it is refused in red", async () => {
        const { run } = setup();
        run.open();
        await choose("Minish Cap.autorun", gbaRunBytes());
        expectRefused("This run was recorded on a Game Boy Advance game, so it can’t be replayed on an NES game.");
    });

    it("Given a Game Boy Advance run of another game, Then the amber warning names its .gba and it can be replayed", async () => {
        const { run, deps } = setup(bytesOf, FUSION);
        run.open();
        const bytes = gbaRunBytes();
        await choose("Other.autorun", bytes);
        expect(body().querySelector('[data-tone="err"]')).toBeNull();
        expect(body().querySelector('[data-tone="warn"]')!.textContent).toBe("⚠ This run was recorded on Other.gba. It may not play correctly on Metroid Fusion.");
        expect(text()).toContain("Keep recording when the replay ends");
        button("▶ Replay")!.click();
        expect(deps.replay).toHaveBeenCalledWith(bytes, null, false);
    });

    it("Given the Game Boy Advance game's own run, Then there is no warning and no refusal", async () => {
        const { run } = setup(bytesOf, FUSION);
        run.open();
        await choose("Metroid Fusion.autorun", gbaRunBytes());
        expect(body().querySelector('[data-tone="warn"]')).toBeNull();
        expect(body().querySelector('[data-tone="err"]')).toBeNull();
        expect(button("▶ Replay")!.disabled).toBe(false);
    });

    // ── the Super Nintendo (nr-ughd.2) ──

    it("Given a Super Nintendo run while an NES game runs, Then it is refused in red", async () => {
        const { run } = setup();
        run.open();
        await choose("Super Mario World.autorun", snesRunBytes());
        expectRefused("This run was recorded on a Super Nintendo game, so it can’t be replayed on an NES game.");
    });

    it("Given an NES run while a Super Nintendo game runs, Then it is refused in red", async () => {
        const { run } = setup(bytesOf, DKC);
        run.open();
        await choose("Zelda.autorun", runBytes(30, [10]));
        expectRefused("This run was recorded on an NES game, so it can’t be replayed on a Super Nintendo game.");
        expect(text()).toContain("Zelda.autorun · 0:30");
    });

    it("Given a Game Boy Color run while a Super Nintendo game runs, Then it is refused in red", async () => {
        const { run } = setup(bytesOf, DKC);
        run.open();
        await choose("Crystal.autorun", gbRunBytes("Cgb"));
        expectRefused("This run was recorded on a Game Boy Color game, so it can’t be replayed on a Super Nintendo game.");
    });

    it("Given a Super Nintendo run while a Game Boy or Game Boy Advance game runs, Then it is refused in red", async () => {
        for (const [game, words] of [
            [TETRIS, "a Game Boy game"],
            [FUSION, "a Game Boy Advance game"],
        ] as const) {
            document.body.replaceChildren();
            const { run } = setup(bytesOf, game);
            run.open();
            await choose("Super Mario World.autorun", snesRunBytes());
            expectRefused(`This run was recorded on a Super Nintendo game, so it can’t be replayed on ${words}.`);
        }
    });

    it("Given a Super Nintendo run of another game, Then the amber warning names its .sfc and it can be replayed", async () => {
        const { run, deps } = setup(bytesOf, DKC);
        run.open();
        const bytes = snesRunBytes();
        await choose("Super Mario World.autorun", bytes);
        expect(body().querySelector('[data-tone="err"]')).toBeNull();
        expect(body().querySelector('[data-tone="warn"]')!.textContent).toBe(
            "⚠ This run was recorded on Super Mario World.sfc. It may not play correctly on Donkey Kong Country."
        );
        button("▶ Replay")!.click();
        expect(deps.replay).toHaveBeenCalledWith(bytes, null, false);
    });

    it("Given a Super Nintendo run whose checkpoint state is packed, as the page saves it, Then the game's own run is not refused", async () => {
        const json = new TextEncoder().encode(JSON.stringify({ version: 1, rom_identity: { crc32: 1 }, bus: {} }));
        const state = [..."NSZ1"].map((c) => c.charCodeAt(0)).concat([...deflateRawSync(json)]);
        const file = { version: 3, frames: [{ player1: 0, player2: 0, repeat: 30 * 60 }], checkpoints: [{ frame_index: 599, screen_crc: 0, state_bytes: state }] };
        const { run } = setup(bytesOf, DKC);
        run.open();
        await choose("Donkey Kong Country.autorun", new TextEncoder().encode(JSON.stringify(file)));
        expect(body().querySelector('[data-tone="err"]')).toBeNull();
        expect(button("▶ Replay")!.disabled).toBe(false);
    });

    it("Given an .smc game's own run, Then there is no warning and no refusal", async () => {
        const { run } = setup(bytesOf, DKC);
        run.open();
        await choose("donkey kong country.autorun", snesRunBytes());
        expect(body().querySelector('[data-tone="warn"]')).toBeNull();
        expect(body().querySelector('[data-tone="err"]')).toBeNull();
        expect(button("▶ Replay")!.disabled).toBe(false);
    });
});

describe("stopping a run", () => {
    beforeEach(() => document.body.replaceChildren());

    it("Given a recording, When the chip is pressed, Then the Recording window shows and Stop and save has focus", () => {
        const { setStatus, deps } = setup();
        setStatus({ kind: "recording", seconds: 83 });
        (document.getElementById("record-open") as HTMLButtonElement).click();
        expect(deps.onOpen).toHaveBeenCalled();
        expect(document.getElementById("record-title")!.textContent).toBe("Recording");
        expect(text()).toContain("● Recording Zelda · 01:23");
        expect(text()).toContain("Stop and save downloads the run as Zelda.autorun.");
        expect(document.activeElement).toBe(button("■ Stop and save"));
        expect(button("Throw away")).toBeDefined();
    });

    it("Given the Recording window, When Stop and save is pressed, Then it saves and closes", () => {
        const { setStatus, run, deps } = setup();
        setStatus({ kind: "recording", seconds: 3 });
        run.open();
        button("■ Stop and save")!.click();
        expect(deps.stopAndSave).toHaveBeenCalled();
        expect(run.isOpen()).toBe(false);
    });

    it("Given the Recording window, When Throw away is pressed, Then it discards and closes", () => {
        const { setStatus, run, deps } = setup();
        setStatus({ kind: "recording", seconds: 3 });
        run.open();
        button("Throw away")!.click();
        expect(deps.throwAway).toHaveBeenCalled();
        expect(deps.stopAndSave).not.toHaveBeenCalled();
        expect(run.isOpen()).toBe(false);
    });

    it("Given a replay started with Keep recording, Then the Replaying window names the file and says it keeps recording", async () => {
        const { setStatus, run } = setup();
        run.open();
        await choose("Zelda.autorun", runBytes(134));
        body().querySelector<HTMLInputElement>('input[type="checkbox"]')!.click();
        button("▶ Replay")!.click();
        setStatus({ kind: "replaying", seconds: 62, lengthSeconds: 134 });
        run.open();
        expect(document.getElementById("record-title")!.textContent).toBe("Replaying");
        expect(text()).toContain("▶ Replaying Zelda.autorun · 01:02 / 2:14");
        expect(text()).toContain("Keeps recording when the replay ends.");
        expect(document.activeElement).toBe(button("■ Stop replay"));
    });

    it("Given a replay without Keep recording, Then the keeps-recording line is left out, and Stop replay stops it", async () => {
        const { setStatus, run, deps } = setup();
        run.open();
        await choose("Zelda.autorun", runBytes(134));
        button("▶ Replay")!.click();
        setStatus({ kind: "replaying", seconds: 1, lengthSeconds: 134 });
        run.open();
        expect(text()).not.toContain("Keeps recording");
        button("■ Stop replay")!.click();
        expect(deps.stopReplay).toHaveBeenCalled();
        expect(run.isOpen()).toBe(false);
    });

    it("Given the window open while running, When closed with Esc, Then the run is left going", () => {
        const { setStatus, run, deps } = setup();
        setStatus({ kind: "recording", seconds: 3 });
        run.open();
        document.getElementById("record-panel")!.dispatchEvent(new Event("cancel", { cancelable: true }));
        expect(deps.stopAndSave).not.toHaveBeenCalled();
        expect(deps.throwAway).not.toHaveBeenCalled();
        expect(run.isOpen()).toBe(false);
    });
});
