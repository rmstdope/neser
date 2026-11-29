/**
 * @vitest-environment jsdom
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { clock, createRecordRun, ejectSaves, length, recordUnavailable, resetDiscards, type RecordGame, type RecordSystem, type RunStatus } from "./record_run";

const ZELDA: RecordGame = { title: "Zelda", romName: "Zelda.nes", fileBase: "Zelda", fps: 60, system: "nes" };
const FUSION: RecordGame = { title: "Metroid Fusion", romName: "Metroid Fusion.gba", fileBase: "Metroid Fusion", fps: 60, system: "gba" };

/** A run of `seconds` at 60 frames a second with checkpoints at the given seconds. */
function runBytes(seconds: number, checkpointSeconds: number[] = []): Uint8Array {
    const file = {
        version: 3,
        frames: [{ player1: 0, player2: 0, repeat: seconds * 60 }],
        checkpoints: checkpointSeconds.map((s) => ({ frame_index: s * 60 - 1, screen_crc: 0, state_bytes: [] })),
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
    const ok = { game: true, recordable: true, fromFile: true, together: false };

    it("Given an NES or Game Boy Advance game from a file, Then it is available", () => {
        expect(recordUnavailable(ok)).toBeNull();
    });

    it("Given no game started, Then the tip names both systems that record", () => {
        expect(recordUnavailable({ ...ok, game: false })).toBe("Start an NES or Game Boy Advance game to record or replay a run.");
    });

    it("Given another system or a bundled game, Then the tip says recording works for NES and Game Boy Advance games from a file", () => {
        expect(recordUnavailable({ ...ok, recordable: false })).toBe("Recording works for NES and Game Boy Advance games opened from a file.");
        expect(recordUnavailable({ ...ok, fromFile: false })).toBe("Recording works for NES and Game Boy Advance games opened from a file.");
    });

    it("Given playing together, Then that is the reason, whatever the game", () => {
        expect(recordUnavailable({ ...ok, together: true })).toBe("Not while playing together.");
        expect(recordUnavailable({ game: false, recordable: false, fromFile: false, together: true })).toBe("Not while playing together.");
    });
});

function setup(
    readFile = async (file: File) => (file as File & { bytes_: Uint8Array }).bytes_,
    { game = ZELDA, runSystem }: { game?: RecordGame; runSystem?: (bytes: Uint8Array) => RecordSystem | null } = {}
) {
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
        runSystem,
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
    await new Promise((r) => setTimeout(r, 0));
}

describe("the Record button", () => {
    beforeEach(() => document.body.replaceChildren());

    it("Given nothing running, Then it reads Record with no tip", () => {
        setup();
        const open = document.getElementById("record-open")!;
        expect(open.textContent).toBe("Record");
        expect(open.hasAttribute("data-tip")).toBe(false);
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

    it("Given another Game Boy Advance game's run, Then the warning names it with the game's own extension and replaying is allowed", async () => {
        const { run } = setup(undefined, { game: FUSION, runSystem: () => "gba" });
        run.open();
        await choose("Zero Mission.autorun", runBytes(30, [10]));
        const warning = body().querySelector('[data-tone="warn"]')!;
        expect(warning.textContent).toBe("⚠ This run was recorded on Zero Mission.gba. It may not play correctly on Metroid Fusion.");
        expect(button("▶ Replay")!.disabled).toBe(false);
    });

    it("Given the Game Boy Advance game's own run, Then there is no warning", async () => {
        const { run } = setup(undefined, { game: FUSION, runSystem: () => "gba" });
        run.open();
        await choose("Metroid Fusion.autorun", runBytes(30));
        expect(body().querySelector('[data-tone="warn"]')).toBeNull();
        expect(button("▶ Replay")!.disabled).toBe(false);
    });

    it("Given an NES run with a Game Boy Advance game, Then a red line refuses it, Replay is greyed, and neither Start at nor Keep recording shows", async () => {
        const { run } = setup(undefined, { game: FUSION, runSystem: () => "nes" });
        run.open();
        await choose("Mario.autorun", runBytes(185, [10]));
        expect(text()).toContain("Mario.autorun · 3:05");
        const error = body().querySelector('[data-tone="err"]')!;
        expect(error.textContent).toBe("This run was recorded on an NES game. It can’t play on a Game Boy Advance game.");
        expect(error.getAttribute("role")).toBe("alert");
        expect(body().querySelector('[data-tone="warn"]')).toBeNull();
        expect(button("▶ Replay")!.disabled).toBe(true);
        expect(body().querySelector("select")).toBeNull();
        expect(text()).not.toContain("Keep recording");
    });

    it("Given a Game Boy Advance run with an NES game, Then the red line says so the other way round", async () => {
        const { run, deps } = setup(undefined, { runSystem: () => "gba" });
        run.open();
        await choose("Zelda.autorun", runBytes(30));
        expect(body().querySelector('[data-tone="err"]')!.textContent).toBe("This run was recorded on a Game Boy Advance game. It can’t play on an NES game.");
        button("▶ Replay")!.click();
        expect(deps.replay).not.toHaveBeenCalled();
    });

    it("Given a refused run, When another file is chosen, Then the refusal goes", async () => {
        let system: RecordSystem = "nes";
        const { run } = setup(undefined, { game: FUSION, runSystem: () => system });
        run.open();
        await choose("Mario.autorun", runBytes(30));
        expect(button("▶ Replay")!.disabled).toBe(true);
        system = "gba";
        await choose("Metroid Fusion.autorun", runBytes(30, [10]));
        expect(body().querySelector('[data-tone="err"]')).toBeNull();
        expect(button("▶ Replay")!.disabled).toBe(false);
        expect(body().querySelector("select")).not.toBeNull();
    });

    it("Given a run whose console cannot be told, Then the card is as for a run of this console", async () => {
        const { run } = setup(undefined, { game: FUSION, runSystem: () => null });
        run.open();
        await choose("Metroid Fusion.autorun", runBytes(30));
        expect(body().querySelector('[data-tone="err"]')).toBeNull();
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
