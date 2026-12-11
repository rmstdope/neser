import type { RunFacts } from "../host/game_host";
import { parseAutorunFile, type AutorunFileInfo, type RunSystem } from "../rom/autorun_file";

/**
 * The Record a run window, its top-bar button and the fullscreen badge (nr-5qo5; the agreed design
 * is docs/ui/nr-5qo5-window.html, -stopping.html and -states.html). Built like Play together: the
 * button opens one window, which pauses the game while it is open; while a run records or replays
 * the button is a red or green chip with its clock, and pressing it opens the window again to stop
 * the run. Outside fullscreen nothing sits on the picture; the badge shows only in fullscreen
 * (main.css), where the top bar is hidden.
 *
 * The run going lives in the emulator core, read from the game host's facts through `status`; this
 * module keeps only the run chosen in the window, which is forgotten when the window closes
 * without replaying it.
 */

export type RunStatus =
    | { kind: "idle" }
    | { kind: "recording"; seconds: number }
    | { kind: "replaying"; seconds: number; lengthSeconds: number };

/** The running game as the window names it. */
export type RecordGame = {
    /** The shown title, as in the top bar ("Zelda"). */
    title: string;
    /** The ROM's file name ("Zelda.nes"), which a run's file name is checked against. */
    romName: string;
    /** The saved run's file name without `.autorun` ("Zelda"). */
    fileBase: string;
    /** Frames a second, to turn a run's frames into time. */
    fps: number;
    /** The console it runs on, as a run recorded on it would say (nr-516e.2). */
    system: RunSystem;
};

const pad2 = (n: number) => String(n).padStart(2, "0");

/** A running clock: "01:23". */
export function clock(seconds: number): string {
    return `${pad2(Math.floor(seconds / 60))}:${pad2(seconds % 60)}`;
}

/** A run's length or a point in it: "2:14". */
export function length(seconds: number): string {
    return `${Math.floor(seconds / 60)}:${pad2(seconds % 60)}`;
}

/** Frames as whole seconds, the same rounding everywhere so a finished replay reads its length. */
export function secondsOf(frames: number, fps: number): number {
    return fps > 0 && Number.isFinite(fps) ? Math.round(frames / fps) : 0;
}

/** What Eject and Reset read of the core's run: the core alone, since a game stopped on an error still holds its run. Null with no core. */
export type RunCore = Pick<RunFacts, "active" | "recording" | "replaying"> | null;

/** Eject saves a recording; a replay, Keep-recording ones included until they record, just stops. */
export function ejectSaves(run: RunCore): boolean {
    return !!run && run.active && run.recording && !run.replaying;
}

/**
 * Reset throws away a run that records or will record (a Keep-recording replay, whose recording
 * would no longer follow the run after a reset); a pure replay plays on, as it always did.
 */
export function resetDiscards(run: RunCore): boolean {
    return !!run && run.active && run.recording;
}

/**
 * Why a run cannot be recorded or replayed now, or null when it can. Every console records runs
 * (nr-ughd.2), so the words name none.
 */
export function recordUnavailable(s: { game: boolean; fromFile: boolean; together: boolean }): string | null {
    if (s.together) return "Not while playing together.";
    if (!s.game) return "Start a game to record or replay a run.";
    if (!s.fromFile) return "Recording works for games opened from a file.";
    return null;
}

const CONSOLE_NAME: Record<RunSystem, string> = {
    nes: "an NES",
    gb: "a Game Boy",
    cgb: "a Game Boy Color",
    gba: "a Game Boy Advance",
    snes: "a Super Nintendo",
};
const RUN_EXTENSION: Record<RunSystem, string> = { nes: ".nes", gb: ".gb", cgb: ".gbc", gba: ".gba", snes: ".sfc" };
/** The extensions a console's games come in, when there is more than one. */
const GAME_EXTENSIONS: Partial<Record<RunSystem, RegExp>> = { gb: /\.(gb|gbc|cgb)$/i, snes: /\.(sfc|smc)$/i };
/** The Game Boy and the Game Boy Color count as one console: a run plays on either. */
const family = (system: RunSystem) => (system === "cgb" ? "gb" : system);

/** Why a run recorded on `run` cannot play on `game`'s console, or null when it can. */
export function otherConsole(run: RunSystem, game: RunSystem): string | null {
    if (family(run) === family(game)) return null;
    return `This run was recorded on ${CONSOLE_NAME[run]} game, so it can’t be replayed on ${CONSOLE_NAME[game]} game.`;
}

/**
 * The ROM a run was recorded on, named from its file name and console ("Mario.autorun" on the
 * NES → "Mario.nes", on the Super Nintendo → "Mario.sfc"), or null when that is the running
 * game's ROM. A Game Boy or Super Nintendo run is the game's own whatever its extension, since
 * either Game Boy may have played a Game Boy game and a Super Nintendo game is an .sfc or an .smc.
 */
function recordedOnOther(fileName: string, run: RunSystem, game: RecordGame): string | null {
    const base = fileName.replace(/\.autorun$/i, "");
    const named = base + RUN_EXTENSION[run];
    const extensions = GAME_EXTENSIONS[family(run)];
    if (!extensions) return named.toLowerCase() === game.romName.toLowerCase() ? null : named;
    const gameBase = game.romName.replace(extensions, "");
    return base.toLowerCase() === gameBase.toLowerCase() ? null : named;
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text) node.textContent = text;
    return node;
}

function btn(label: string, onClick: () => void, kind: "primary" | "plain" | "danger" = "plain"): HTMLButtonElement {
    const classes = { primary: "btn btn-sm btn-primary", plain: "btn btn-sm", danger: "btn btn-sm btn-outline btn-error" };
    const button = el("button", classes[kind], label);
    button.type = "button";
    button.addEventListener("click", onClick);
    return button;
}

function row(...nodes: Node[]): HTMLElement {
    const node = el("div", "record-row");
    node.append(...nodes);
    return node;
}

function card(heading: string, line: string, ...rest: Node[]): HTMLElement {
    const node = el("div", "record-card");
    node.append(el("b", "", heading), el("p", "record-note", line), ...rest);
    return node;
}

type Chosen = { name: string; bytes: Uint8Array; info: AutorunFileInfo | null; startAt: number | null; keep: boolean };

export function createRecordRun({
    dialog,
    title,
    body,
    closeButton,
    openButton,
    badge,
    status,
    unavailable,
    game,
    startRecording,
    replay,
    stopAndSave,
    throwAway,
    stopReplay,
    onOpen,
    onClose,
    readFile = async (file: File) => new Uint8Array(await file.arrayBuffer()),
}: {
    dialog: HTMLDialogElement;
    title: HTMLElement;
    body: HTMLElement;
    closeButton: HTMLButtonElement;
    openButton: HTMLButtonElement;
    badge: HTMLElement;
    status: () => RunStatus;
    unavailable: () => string | null;
    game: () => RecordGame | null;
    startRecording: () => void;
    /** Restart the game and play `bytes` from checkpoint `checkpoint` (null: the beginning). */
    replay: (bytes: Uint8Array, checkpoint: number | null, keepRecording: boolean) => void;
    stopAndSave: () => void;
    throwAway: () => void;
    stopReplay: () => void;
    onOpen: () => void;
    onClose: () => void;
    readFile?: (file: File) => Promise<Uint8Array>;
}) {
    let isOpen = false;
    let chosen: Chosen | null = null;
    /** The replay this window started: its file, and whether it records on after the run. */
    let replaying: { name: string; keep: boolean } | null = null;
    let drawnButton = "";
    let drawnBadge = "";
    let drawnKind: RunStatus["kind"] = "idle";
    /** What the last refresh saw, so the replay's name is forgotten only once it ends. */
    let lastKind: RunStatus["kind"] = "idle";
    const buttonLabel = openButton.textContent ?? "Record";

    const picker = el("input");
    picker.type = "file";
    picker.accept = ".autorun";
    picker.hidden = true;
    picker.setAttribute("aria-label", "Run file");
    picker.addEventListener("change", async () => {
        const file = picker.files?.[0];
        if (!file) return;
        let bytes: Uint8Array = new Uint8Array();
        let info: AutorunFileInfo | null = null;
        try {
            bytes = await readFile(file);
            info = await parseAutorunFile(bytes);
        } catch {
            // A file that cannot be read is shown as one that is not a run.
            info = null;
        }
        chosen = { name: file.name, bytes, info, startAt: null, keep: false };
        if (!isOpen) return;
        draw();
        body.querySelector<HTMLButtonElement>("[data-choose]")?.focus();
    });

    function close() {
        if (!isOpen) return;
        isOpen = false;
        chosen = null;
        if (typeof dialog.close === "function" && dialog.open) dialog.close();
        else dialog.removeAttribute("open");
        openButton.setAttribute("aria-expanded", "false");
        openButton.focus();
        onClose();
    }

    function open() {
        if (isOpen) return;
        if (status().kind === "idle" && unavailable()) return;
        isOpen = true;
        chosen = null;
        if (typeof dialog.showModal === "function") dialog.showModal();
        else dialog.setAttribute("open", "");
        openButton.setAttribute("aria-expanded", "true");
        onOpen();
        draw();
        body.querySelector<HTMLButtonElement>("button")?.focus();
    }

    /** Close first, so the game resumes, then act on what was pressed. */
    const closing = (act: () => void) => () => {
        close();
        act();
    };

    function draw() {
        const run = status();
        drawnKind = run.kind;
        const current = game();
        const name = current?.title ?? "";
        const note = el("p", "record-lede", "The game pauses while this is open.");
        if (run.kind === "recording") {
            title.textContent = "Recording";
            body.replaceChildren(
                note,
                card(
                    `● Recording ${name} · ${clock(run.seconds)}`,
                    `Stop and save downloads the run as ${current?.fileBase ?? "recording"}.autorun.`,
                    row(btn("■ Stop and save", closing(stopAndSave), "primary"), btn("Throw away", closing(throwAway), "danger"))
                )
            );
            return;
        }
        if (run.kind === "replaying") {
            title.textContent = "Replaying";
            const box = el("div", "record-card");
            box.append(el("b", "", `▶ Replaying ${replaying?.name ?? ""} · ${clock(run.seconds)} / ${length(run.lengthSeconds)}`));
            if (replaying?.keep) box.append(el("p", "record-note", "Keeps recording when the replay ends."));
            box.append(row(btn("■ Stop replay", closing(stopReplay), "primary")));
            body.replaceChildren(note, box);
            return;
        }
        title.textContent = "Record a run";
        body.replaceChildren(
            note,
            card(
                "Record from the start",
                `${name} restarts from the beginning. Everything you press is recorded until you stop.`,
                row(btn("● Start recording", closing(startRecording), "primary"))
            ),
            replayCard(current),
            picker
        );
    }

    function replayCard(current: RecordGame | null): HTMLElement {
        const choose = btn(chosen ? "Choose another…" : "Choose a run…", () => {
            picker.value = "";
            picker.click();
        });
        choose.dataset.choose = "";
        const box = card("Replay a run", "Play back a run you saved earlier.");
        if (!chosen) {
            box.append(row(choose));
            return box;
        }
        const pick = chosen;
        const fps = current?.fps ?? 0;
        const info = pick.info;
        box.append(row(choose, el("span", "record-file", info ? `${pick.name} · ${length(secondsOf(info.frameCount, fps))}` : pick.name)));
        if (!info) {
            const error = el("p", "record-alert", "Couldn’t read this file. Choose a run saved by NESER.");
            error.dataset.tone = "err";
            error.setAttribute("role", "alert");
            const go = btn("▶ Replay", () => {}, "primary");
            go.disabled = true;
            box.append(error, row(go));
            return box;
        }
        const refused = current ? otherConsole(info.system, current.system) : null;
        if (refused) {
            // Refused as an unreadable file is (nr-516e.2): its checkpoints cannot start on this console.
            const error = el("p", "record-alert", refused);
            error.dataset.tone = "err";
            error.setAttribute("role", "alert");
            const go = btn("▶ Replay", () => {}, "primary");
            go.disabled = true;
            box.append(error, row(go));
            return box;
        }
        const other = current ? recordedOnOther(pick.name, info.system, current) : null;
        if (current && other) {
            const warning = el("p", "record-alert", `⚠ This run was recorded on ${other}. It may not play correctly on ${current.title}.`);
            warning.dataset.tone = "warn";
            box.append(warning);
        }
        if (info.checkpointFrames.length > 0) {
            const select = el("select", "select select-sm");
            select.id = "record-start-at";
            select.append(new Option("The beginning", "-1"));
            info.checkpointFrames.forEach((frame, index) => {
                select.append(new Option(`Checkpoint ${index + 1} · ${length(secondsOf(frame + 1, fps))}`, String(index)));
            });
            select.value = String(pick.startAt ?? -1);
            select.addEventListener("change", () => {
                const value = Number(select.value);
                pick.startAt = value >= 0 ? value : null;
            });
            const label = el("label", "record-note", "Start at");
            label.htmlFor = select.id;
            box.append(row(label, select));
        }
        const keep = el("input", "checkbox checkbox-sm");
        keep.type = "checkbox";
        keep.checked = pick.keep;
        keep.addEventListener("change", () => (pick.keep = keep.checked));
        const keepLabel = el("label", "record-check");
        keepLabel.append(keep, " Keep recording when the replay ends");
        box.append(
            row(keepLabel),
            row(
                btn(
                    "▶ Replay",
                    closing(() => {
                        replaying = { name: pick.name, keep: pick.keep };
                        replay(pick.bytes, pick.startAt, pick.keep);
                    }),
                    "primary"
                )
            )
        );
        return box;
    }

    function drawButton(run: RunStatus) {
        const reason = run.kind === "idle" ? unavailable() : null;
        const key = run.kind === "recording" ? `rec ${clock(run.seconds)}` : run.kind === "replaying" ? `rep ${clock(run.seconds)} ${run.lengthSeconds}` : `idle ${reason ?? ""}`;
        if (key === drawnButton) return;
        drawnButton = key;
        openButton.removeAttribute("aria-label");
        // A very narrow window shows the chip as its dot alone, with these words as its hint (nr-m4cl).
        delete openButton.dataset.chipTip;
        if (run.kind === "recording") {
            const dot = el("span", "record-dot");
            dot.setAttribute("aria-hidden", "true");
            openButton.removeAttribute("data-icon");
            openButton.dataset.tone = "rec";
            openButton.replaceChildren(dot, el("span", "netplay-chip-long", "Recording "), clock(run.seconds));
            openButton.setAttribute("aria-label", `Recording ${clock(run.seconds)}`);
            openButton.dataset.chipTip = `Recording ${clock(run.seconds)}`;
        } else if (run.kind === "replaying") {
            const arrow = el("span", "record-arrow", "▶ ");
            arrow.setAttribute("aria-hidden", "true");
            openButton.removeAttribute("data-icon");
            openButton.dataset.tone = "rep";
            openButton.replaceChildren(
                arrow,
                el("span", "netplay-chip-long", "Replaying "),
                clock(run.seconds),
                el("span", "netplay-chip-long", ` / ${length(run.lengthSeconds)}`)
            );
            openButton.setAttribute("aria-label", `Replaying ${clock(run.seconds)} / ${length(run.lengthSeconds)}`);
            openButton.dataset.chipTip = `Replaying ${clock(run.seconds)} / ${length(run.lengthSeconds)}`;
        } else {
            openButton.dataset.icon = "record";
            delete openButton.dataset.tone;
            openButton.replaceChildren(buttonLabel);
        }
        if (reason) {
            openButton.setAttribute("aria-disabled", "true");
            openButton.dataset.tip = reason;
        } else {
            // Every top-bar button has a tip, at every width and in every state (nr-mykq).
            openButton.removeAttribute("aria-disabled");
            openButton.dataset.tip = "Record";
        }
    }

    function drawBadge(run: RunStatus) {
        const key = run.kind === "recording" ? `REC ${clock(run.seconds)}` : run.kind === "replaying" ? `▶ REPLAY ${clock(run.seconds)} / ${length(run.lengthSeconds)}` : "";
        if (key === drawnBadge) return;
        drawnBadge = key;
        if (run.kind === "idle") {
            badge.classList.add("hidden");
            badge.setAttribute("aria-hidden", "true");
            badge.replaceChildren();
            delete badge.dataset.tone;
            return;
        }
        badge.dataset.tone = run.kind === "recording" ? "rec" : "rep";
        if (run.kind === "recording") badge.replaceChildren(el("span", "rec-dot"), key);
        else badge.replaceChildren(key);
        badge.classList.remove("hidden");
        badge.setAttribute("aria-hidden", "false");
    }

    function refresh() {
        const run = status();
        drawButton(run);
        drawBadge(run);
        if (lastKind === "replaying" && run.kind !== "replaying") replaying = null;
        lastKind = run.kind;
        if (isOpen && run.kind !== drawnKind) draw();
    }

    openButton.addEventListener("click", () => open());
    closeButton.addEventListener("click", () => close());
    // Esc closes as ✕ does, with the same resume and focus.
    dialog.addEventListener("cancel", (event) => {
        event.preventDefault();
        close();
    });
    refresh();

    return { open, close, isOpen: () => isOpen, refresh };
}
