import { replayFinishedNote } from "./ui/replay_note";
import init, {
    WasmNes,
    WasmGb,
    WasmGba,
    WasmLockstep,
    gamepad_init_toast_message,
    key_binding_table,
    player_key_table,
    rom_extension_table,
    run_to_wait_words,
    snes_firmware_chips_json,
    snes_dsp_firmware_is_genuine,
    snes_rom_dsp_chip
} from "../pkg/neser";
import { createWorkerHost } from "./host/worker_host";
import { hostCartridgeSave, hostDebugger, hostSaveState, inputCore, type HostDebugger, type InputCore, type PlaybackAudio, type RunFacts } from "./host/game_host";
import { createFramePump } from "./host/frame_pump";
import { createFirmwareSidebar, obtainSnesFirmware, requestSnesFirmware } from "./firmware/snes_firmware_dialog";
import { createSnesFirmwareStore } from "./firmware/snes_firmware_store";
import {
    type SnesFirmwareChip,
    chipByKey,
    notStartedMessage,
    romDisplayName,
    initializeSnesFirmwareChips
} from "./firmware/snes_firmware_words";
import { loadRawButtonLayoutsFromDb, mapStandardGamepadState, selectGamepads } from "./input/gamepad";

// Load per-pad raw button layouts for browser-unmapped gamepads from the
// bundled gamecontrollerdb.txt. Fire-and-forget: until (or without) the db,
// built-in seeds and the standard layout apply.
void loadRawButtonLayoutsFromDb();
import {
    createRomSaveKey,
    hasState,
    loadState,
    openSaveStateDb,
    saveState
} from "./save-state/save_state_storage";
import { createSaveStateController } from "./save-state/save_state_controller";
import { cartridgeSaveKey, keepCartridgeSave, type CartridgeSaveKeeper } from "./save-state/cartridge_save";
import { supportsWebSaveState } from "./save-state/save_state_support";
import type { SaveStateRuntime } from "./save-state/save_state_runtime";
import { applyJoypadButtonIfAllowed, applyMouseMotion, applyMouseButton, isZapperActive } from "./input/mouse_input";
import {
    isSnesMouseActive,
    isSnesSuperScopeActive,
    applySnesMouseButton,
    applySnesSuperScopePosition,
    applySnesSuperScopeButton,
    shouldSuppressSnesJoypadInput,
} from "./input/snes_input";
import { createSaveStateContext } from "./save-state/save_state_context";
import { fetchRomList } from "./rom/rom_list";
import { handleRomSelection } from "./rom/rom_selection";
import { shouldCreateFreshEmulatorForRomStart } from "./rom/emulator_lifecycle";
import {
    applyRomExtensionTable,
    supportedRomExtensions,
    webRomConsoleKindForName,
    webRomExtensionForName
} from "./rom/rom_extensions";
import { CONSOLES, type ConsoleKind } from "./console/consoles";
import { installPlayerKeyTable, playerKeyBindings } from "./console/player_keys";
import { createFrameLimiter } from "./audio/frame_limiter";
import { computePlaybackRate } from "./audio/audio_resampler";
import { AUDIO_PROFILES, resolveAudioProfileName } from "./audio/audio_profiles";
import { monoSampleNormalizer, normalizeGbaSample } from "./audio/audio_normalizer";
import { planFrame } from "./audio/frame_plan";
import { createAudioFade, fadeSecondsFor, type AudioFade } from "./audio/audio_fade";
import { gameTitle } from "./ui/game_title";
import { BROWSER_CANNOT_DRAW, errorPlace, libraryAlert, refusalAlert, showLibraryAlert, unsupportedFileMessage } from "./ui/errors";
import { readDebuggerButton, writeDebuggerButton } from "./debugger/debugger_dock";
import { closeOpenChoiceMenus, createChoiceMenu } from "./ui/choice_menu";
import { phoneFpsChip, sheetDragCloses } from "./ui/handheld";
import { drawFpsCounter, fpsCounterTexts, watchFpsCounterFit } from "./ui/fps_counter";
import { DEFAULT_VOLUME, parseStoredVolume, readStoredVolume, volumeIconState, volumeToGain, writeStoredVolume } from "./ui/volume";
import { filterLibrary, groupLibrary, renderLibrary, renderNews, type LibraryGroup, type LibrarySystem } from "./ui/library";
import { drawsWithGraphicsCard } from "./ui/graphics_card";
import { applyPendingThumbnail, createRecentGamesStore, keepThumbnail, renderRecentGames, type RecentGame } from "./rom/recent_games";
import { frameThumbnail } from "./display/thumbnail";
import { followsFrameSize, frameSizeChange, type FrameSizeSource } from "./display/frame_size";
import { createSavePreviewStore, savedAgo, savedAtLine, type SavePreview } from "./save-state/save_preview";
import { readN64JoinHalves, writeN64JoinHalves } from "./display/n64_join_halves";
import { createSettingsPanel, gamepadLines, renderKeyList, settingsKeyTexts } from "./ui/settings_panel";
import { belongsToOpenDialog, isEditableKeyboardTarget } from "./shortcuts/keyboard_target";
import {
    type KeyBindingRow,
    type KeyBindingSink,
    applyKeyBindings,
    keyBindingsFor,
    keyboardPorts,
    parseKeyBindingTable,
} from "./input/key_bindings";
import { remapLegacySnesButtonId } from "./input/snes_button_mapping";
import { applyN64Gamepad, emptyN64GamepadState, mapN64Gamepad } from "./input/n64_gamepad";
import { initTouchControls, isTouchDevice, isHandheldDevice } from "./input/touch_controls";
import { dispatchWebShortcutAction } from "./shortcuts/shortcut_actions";
import { applyHelpPadFit, helpChips, helpPadKeys, helpPadZoom, renderHelpShortcuts, renderN64KeyList, renderN64Pad, renderPad, renderPadKeyList } from "./ui/help_panel";
import { THIS_BUILD } from "./netplay/build_id";
import { liaisonSignaling } from "./netplay/liaison";
import { webRtcLinks } from "./netplay/peer_link";
import { NETPLAY_KINDS, type GamePackage, type NetplayKind } from "./netplay/game_package";
import { createNetplaySession, type NetplayStart, type Role } from "./netplay/session";
import { createPlay, type CountLabel, type EndedHow, type Play, type PlayCore, type PlayView } from "./netplay/play";
import { createPlayScreen, type PlayScreen } from "./ui/play_screen";
import { createPlayTogether } from "./ui/play_together";
import { createRecordRun, ejectSaves, recordUnavailable, resetDiscards, secondsOf, type RunStatus } from "./ui/record_run";
import { createLeaveRecording } from "./ui/leave_recording";
import { createExperimentalNote } from "./ui/experimental_note";
import { createSlowNote } from "./ui/slow_note";
import { runCountdown } from "./ui/countdown";
import { createCrosshair } from "./display/crosshair";
import {
    createSuperScopeSession,
    superScopeTurboMessage,
    type ClickCaptureSession,
} from "./input/super_scope";
import { activeCaptureSession, createSnesMouseSession } from "./input/snes_mouse";
import {
    assignBackingStoreSize,
    computeFullscreenCanvasSize,
    computeWindowedCanvasSize,
    computeHandheldCanvasSize,
    dockedPictureMaxWidth,
    initialWindowedHeight,
    scrollToShowDockedDebugger,
} from "./display/canvas_size";
import {
    zoomLevelLabel, probeNextZoomHeight, probeZoomAvailability, MIN_CANVAS_HEIGHT } from "./display/zoom_controls";
import type { ZoomProbeCanvas } from "./display/zoom_controls";
import { withZoomProbe } from "./display/zoom_probe";
import { createToastContainer, createToastOverlay, drainNesToasts } from "./ui/toast_overlay";
import {
    browserStorage,
    gbHardwareNoteVisible,
    readGbHardwareChoice,
    writeGbHardwareChoice,
    type GbHardwareChoice
} from "./rom/gb_hardware_choice";
import { createGamepadInitToastNotifier } from "./ui/gamepad_init_toast";
import { renderDisasmLines } from "./debugger/debugger_disasm";
import { GbaDebuggerView, type GbaDebuggerCore } from "./debugger/gba_debugger_view";
import { SnesDebuggerView, type SnesDebuggerCore } from "./debugger/snes_debugger_view";
import { holdBeforeRunTo, letGameRun, setAsideForSharedGame, type CpuPanelCore, type CpuPanelView } from "./debugger/cpu_debugger_view";
import { RunToWait, type RunToEvent, type WaitWordsSource } from "./debugger/run_to_wait";
import { barPauseAction, controlsPaused, debuggerF5Action } from "./debugger/debugger_run";
import { DEBUGGER_CLOSE_ID, debuggerHeaderHtml, isPressOfDebuggerClose } from "./debugger/debugger_header";
import { newGbaPpuViewerUi } from "./debugger/gba_ppu_viewer";
import { newSnesPpuViewerUi } from "./debugger/snes_ppu_viewer";
import { buildOamHtml } from "./debugger/debugger_oam";
import { hexdumpScrollLeftToKeep, restoreHexdumpScrollLeft } from "./debugger/debugger_hexdump_scroll";
import { formatWatchEntry, parseWatchAddressInput } from "./debugger/debugger_watch";
import {
    computeNtscDisplayWidth,
    computeScrollViewportRects,
} from "./debugger/ppu_viewer_layout";
import { clampScrollTop, sanitizeScrollTop } from "./debugger/ppu_viewer_scroll";
import { GbDebuggerView, type GbDebuggerCore } from "./debugger/gb_debugger_view";
import { readGbPpuViewerUi } from "./debugger/gb_debugger_storage";
import { computeMouseCursorStyle } from "./display/cursor_visibility";
import {
    shouldForwardArkanoidMouseInput,
    shouldKeepPointerLocked,
} from "./input/pointer_lock";
import { computeButtonStates, computeSaveStateButtons, type SaveSlotState } from "./ui/emulation_controls";
import { cycleFilterKey, defaultFilterForConsole, filterKeysForConsole, filterOnConsoleSwitch, filterPipelineNeedsRebuild, type FilterDef } from "./display/filters";
import {
    buttonFilterKey,
    filterFailed,
    filterReady,
    requestFilter,
    selectionAt,
    type FilterSelection,
} from "./display/filter_selection";
import { createGbaPipeline, isGbaLook } from "./display/gba_pipeline";
import { cgbColorButtonVisible, createCgbColorControl } from "./display/cgb_color_correction";
import { gbShadePaletteShown, paletteButtonVisible, stablePaletteOrder } from "./display/palette_button";
import { SCREEN_CONTEXT_ATTRIBUTES, selectRenderPipeline } from "./display/render_pipeline";
import commonVertGlsl from "./shaders/common.vert.glsl?raw";
import stockFragGlsl from "./shaders/stock.frag.glsl?raw";
import crtFragGlsl from "./shaders/crt.frag.glsl?raw";
import ntscPass1VertGlsl from "./shaders/ntsc-pass1.vert.glsl?raw";
import ntscPass1FragGlsl from "./shaders/ntsc-pass1.frag.glsl?raw";
import ntscPass2VertGlsl from "./shaders/ntsc-pass2.vert.glsl?raw";
import ntscPass2FragGlsl from "./shaders/ntsc-pass2.frag.glsl?raw";
import gbPass0VertGlsl from "./shaders/gb-pass0.vert.glsl?raw";
import gbPass0FragGlsl from "./shaders/gb-pass0.frag.glsl?raw";
import gbPass1VertGlsl from "./shaders/gb-pass1.vert.glsl?raw";
import gbPass1FragGlsl from "./shaders/gb-pass1.frag.glsl?raw";
import gbBlurVertGlsl from "./shaders/gb-blur.vert.glsl?raw";
import gbPass2FragGlsl from "./shaders/gb-pass2.frag.glsl?raw";
import gbPass3FragGlsl from "./shaders/gb-pass3.frag.glsl?raw";
import gbPass4VertGlsl from "./shaders/gb-pass4.vert.glsl?raw";
import gbPass4FragGlsl from "./shaders/gb-pass4.frag.glsl?raw";

const statusEl = document.getElementById("status");
const fpsCounterEl = document.getElementById("fps-counter");
// The counter and the game's name share the bar's room: the name is cut, the counter gives way,
// and only then does the name go (nr-mykq, nr-836u, nr-r9fl).
const fitFpsCounterNow = fpsCounterEl?.parentElement
    ? watchFpsCounterFit({ slot: fpsCounterEl.parentElement, chip: fpsCounterEl, title: document.getElementById("game-title"), badge: document.getElementById("game-system"), name: document.getElementById("game-name") })
    : () => {};

// Screen Wake Lock and AudioWorklet CPU keepalive were tried but did not
// improve idle-state FPS on Android (S21 FE). The idle/touch FPS gap is caused
// by the kernel input-boost policy, which cannot be replicated from userspace.
const startBtn = document.getElementById("start") as HTMLButtonElement;
const romInput = document.getElementById("rom") as HTMLInputElement;
const canvasEl = document.getElementById("screen");
if (!(canvasEl instanceof HTMLCanvasElement)) {
    throw new Error("Canvas element with id 'screen' not found or not a canvas");
}
const canvas: HTMLCanvasElement = canvasEl;
const screenWrap = canvas.closest(".screen-wrap") as HTMLElement;
if (!screenWrap) {
    throw new Error("Screen wrapper with class 'screen-wrap' not found");
}
const debuggerPanel = document.getElementById("debugger-panel");
/**
 * A Game Boy, GBA or SNES run-to still on its way (nr-8q1n): after half a second its card sits over the
 * dimmed stop the panel still shows. A stop, Pause, a step or leaving the game ends it. Every
 * decorate also puts on the running state (nr-fqll) while the panel shows a game running.
 */
const wasmWaitWords: WaitWordsSource = (event, irqTimerOff) => JSON.parse(run_to_wait_words(event, irqTimerOff));
const runToWait = debuggerPanel
    ? new RunToWait(debuggerPanel, wasmWaitWords, () => debuggerShowsRunning())
    : null;

// Use WebGL for rendering with filter support
const gl = canvas.getContext("webgl", SCREEN_CONTEXT_ATTRIBUTES)!;
if (!gl) {
    // Nothing else can start without it, so the library says so of the browser before stopping.
    showLibraryAlert(document, libraryAlert(BROWSER_CANNOT_DRAW, null));
    throw new Error("WebGL rendering context not available for canvas 'screen'");
}

// NES display dimensions after overscan removal (updated after NES instance is created).
let width = 256 - 2 * 8; // default: horizontal_overscan=8 → 240
let height = 240 - 2 * 8; // default: vertical_overscan=8  → 224
const SCROLLER_TEXT = "This is NESER - Nintendo Emulation System Engine in Rust - an NES, SNES, GB, CGB, and GBA emulator designed for both desktop and web play. The aim is set for hardware accuracy, and it shoots pretty close to the target. Nintendo 64 support is experimental and does not run at full frame rate yet. The web frontend supports network play for two players using WebRTC, either via a direct connection (if possible) or using a TURN server in Sweden. Happy gaming!";

const toastContainer = createToastContainer(screenWrap);

const toastOverlay = createToastOverlay({ container: toastContainer });
/** Shows the notes a core made (a load's "loaded" and timing notes), as draining them did. */
function showToasts(toasts: unknown[]) {
    drainNesToasts({ drain_toasts: () => toasts }, toastOverlay);
}

/** Nintendo 64 support is experimental: each game started says so once, briefly (nr-yjxh.1). */
const experimentalNote = createExperimentalNote((message, ms) => toastOverlay.show(message, ms));

const PLAY_TOGETHER_N64 = "Play together is not available for Nintendo 64 games yet";
/** Play together is greyed, with its reason, while a Nintendo 64 game runs; opening it does nothing then. */
function updatePlayTogetherAvailability() {
    const button = document.getElementById("netplay-open");
    if (!button) return;
    const unavailable = running && emulator?.kind === "n64";
    const kept = button.dataset.n64Tip !== undefined;
    if (unavailable && !kept) {
        button.dataset.n64Tip = button.dataset.tip ?? "";
        button.setAttribute("aria-disabled", "true");
        button.dataset.tip = PLAY_TOGETHER_N64;
    } else if (!unavailable && kept) {
        button.removeAttribute("aria-disabled");
        button.dataset.tip = button.dataset.n64Tip;
        delete button.dataset.n64Tip;
    }
}
document.getElementById("netplay-open")?.addEventListener(
    "click",
    (event) => {
        if (document.getElementById("netplay-open")?.dataset.n64Tip === undefined) return;
        event.stopImmediatePropagation();
        toastOverlay.show(PLAY_TOGETHER_N64);
    },
    true
);

// SNES coprocessor firmware (nr-auv, nr-608): asked for once per chip, kept in this browser,
// listed in the sidebar one row per chip.
const snesFirmwareStore = createSnesFirmwareStore();
const snesFirmwareSidebar = createFirmwareSidebar({
    elements: {
        section: document.getElementById("snes-firmware-section") as HTMLElement,
        rows: document.getElementById("snes-firmware-rows") as HTMLElement,
        fileInput: document.getElementById("snes-firmware-replace-file") as HTMLInputElement
    },
    store: snesFirmwareStore,
    isGenuine: snes_dsp_firmware_is_genuine,
    // The rows sit in the settings panel, so their words show there rather than behind it.
    showMessage: (message) => {
        const line = document.getElementById("snes-firmware-message");
        if (line) line.textContent = message;
    }
});
void snesFirmwareSidebar.refresh();

/** The stored firmware for `chip`, or the one the player chooses now (stored at once); `null` if they cancel. */
function obtainFirmwareForChip(chip: SnesFirmwareChip): Promise<Uint8Array | null> {
    return obtainSnesFirmware({
        chip,
        store: snesFirmwareStore,
        isGenuine: snes_dsp_firmware_is_genuine,
        request: () =>
            requestSnesFirmware(
                {
                    dialog: document.getElementById("snes-firmware-modal") as HTMLDialogElement,
                    title: document.getElementById("snes-firmware-title") as HTMLElement,
                    text: document.getElementById("snes-firmware-text") as HTMLElement,
                    chooseButton: document.getElementById("snes-firmware-choose") as HTMLButtonElement,
                    cancelButton: document.getElementById("snes-firmware-cancel") as HTMLButtonElement,
                    fileInput: document.getElementById("snes-firmware-file") as HTMLInputElement
                },
                chip,
                snes_dsp_firmware_is_genuine
            ),
        showMessage: (message) => toastOverlay.show(message),
        onStored: () => snesFirmwareSidebar.refresh()
    });
}

const gamepadInitToastNotifier = createGamepadInitToastNotifier({
    buildMessage: gamepad_init_toast_message,
    showToast: (message) => toastOverlay.show(message)
});

let wasmInitPromise: Promise<unknown> | null = null;

function createWasmUrl() {
    const wasmUrl = new URL("../pkg/neser_bg.wasm", import.meta.url);
    return wasmUrl;
}

function ensureWasmInitialized() {
    if (!wasmInitPromise) {
        wasmInitPromise = init({ module_or_path: createWasmUrl() }).then((result) => {
            return initializeSnesFirmwareChips(snes_firmware_chips_json, () => snesFirmwareSidebar.refresh()).then(
                () => result
            );
        });
    }
    return wasmInitPromise;
}

let romExtensionTableReady: Promise<void> | null = null;

/**
 * Install the wasm binding's ROM extension table and set the picker's accept list from it, once.
 * Everything that classifies a ROM by name waits for this: before it, no extension is known.
 * The keys each player is shown arrive in the same step, and a key panel already open is drawn
 * again with them.
 */
function ensureRomExtensionTable(): Promise<void> {
    if (!romExtensionTableReady) {
        romExtensionTableReady = ensureWasmInitialized().then(() => {
            installPlayerKeyTable(player_key_table());
            applyRomExtensionTable(rom_extension_table(), romInput);
            if (helpPanel.open) renderHelpController();
            if ((document.getElementById("settings-panel") as HTMLDialogElement | null)?.open) renderSettingsKeys();
        });
    }
    return romExtensionTableReady;
}

// WebGL shader setup for filters
const filters: Record<string, FilterDef> = {
    stock: {
        name: "None",
        type: "single",
        fragmentShader: stockFragGlsl
    },
    ntsc: {
        name: "NTSC",
        type: "ntsc"
    },
    crt: {
        name: "CRT",
        type: "single",
        params: {
            hardScan: -8.0,
            hardPix: -3.0,
            warpX: 0.031,
            warpY: 0.041,
            maskDark: 0.5,
            maskLight: 1.5,
            scaleInLinearGamma: 1.0,
            shadowMask: 3.0,
            brightBoost: 1.0,
            hardBloomScan: -2.0,
            hardBloomPix: -1.5,
            bloomAmount: 0.15,
            shape: 2.0
        },
        fragmentShader: crtFragGlsl
    },
    gameboy: {
        name: "Game Boy",
        type: "gb"
    },
    // Game Boy Advance looks (display/gba_pipeline.ts), in the order F4 cycles them.
    agb001: { name: "AGB-001", type: "gba" },
    nsoGbaColor: { name: "Switch Online", type: "gba" },
    sp101Color: { name: "GBA SP", type: "gba" },
    gbaLcdGrid: { name: "LCD Grid", type: "gba" },
};

// ── GB Dot-Matrix Shader (5-pass) ───────────────────────────────────────
// Ported from vendor/slang-shaders/handheld/gameboy.slangp (GPLv3)
// Original: Copyright (C) 2013 Harlequin, 2024-2025 Matt Akins

// Precision header shared by all GB shaders.
// Fragment shaders probe for highp support; vertex shaders always use highp.
const GB_PREC = `
    #ifdef GL_FRAGMENT_SHADER
        #ifdef GL_FRAGMENT_PRECISION_HIGH
            precision highp float;
        #else
            precision mediump float;
        #endif
    #else
        precision highp float;
    #endif
`;

// Pass 0 vertex — fullscreen mode dot-matrix geometry pre-calculations
const gbPass0VertexSource = GB_PREC + gbPass0VertGlsl;

// Pass 0 fragment — dot-matrix generation + response time + palette
const gbPass0FragmentSource = GB_PREC + gbPass0FragGlsl;

// Pass 1 vertex — pre-compute neighbor texel offsets
const gbPass1VertexSource = GB_PREC + gbPass1VertGlsl;

// Pass 1 fragment — alpha blending between adjacent pixels
const gbPass1FragmentSource = GB_PREC + gbPass1FragGlsl;

// Pass 2 vertex — horizontal blur setup
const gbBlurVertexSource = GB_PREC + gbBlurVertGlsl;

// Pass 2 fragment — horizontal 5-tap Gaussian blur on alpha (sigma=4.0)
const gbPass2FragmentSource = GB_PREC + gbPass2FragGlsl;

// Pass 3 fragment — vertical 5-tap Gaussian blur on alpha (sigma=4.0)
const gbPass3FragmentSource = GB_PREC + gbPass3FragGlsl;

// Pass 4 vertex — resolution scale for shadow compensation
const gbPass4VertexSource = GB_PREC + gbPass4VertGlsl;

// Pass 4 fragment — final compositing: foreground + background + shadows
const gbPass4FragmentSource = GB_PREC + gbPass4FragGlsl;

type ShaderProgram = WebGLProgram & Record<string, unknown>;

// Use the imported FilterDef type from filters.ts (re-exported for local use)

let currentFilter = "ntsc"; // Start with NTSC filter as requested
/** The look the Filter button names; ahead of currentFilter (the drawn look) while a look's images load. */
let filterSelection: FilterSelection = selectionAt(currentFilter);
/** The last frame drawn, redrawn when a GBA game's look changes while paused. */
let lastFrame: { frame: Uint8Array; format: number } | null = null;
/** The running game's save-state key (name, size and hash), which its preview is kept under too. */
let savePreviewKey: string | null = null;
/** Why save states are not offered for the loaded console, if they are not; Save and Load say so. */
let saveStateUnavailableReason: string | null = null;
/** True until a look is chosen or a game has loaded: the first game then starts on its console's default. */
let filterUntouched = true;
/** The look last shown on each filter family's games, which its next game comes back on (nr-7r8k). */
const lookByFilterFamily: Partial<Record<(typeof CONSOLES)[ConsoleKind]["filterFamily"], string>> = {};
/** Remember the look now shown as the running console's family's. */
function rememberShownLook() {
    if (emulator) lookByFilterFamily[CONSOLES[emulator.kind].filterFamily] = currentFilter;
}
const filterKeys = Object.keys(filters);
let shaderProgram: ShaderProgram | null = null;
let ntscPass1Program: ShaderProgram | null = null;
let ntscPass2Program: ShaderProgram | null = null;
let ntscPass1Texture: WebGLTexture | null = null;
let ntscPass1Framebuffer: WebGLFramebuffer | null = null;
let ntscPass1TextureType = null;
let ntscPass1Width = width * 4;
let ntscPass1Height = height;
let ntscChromaEncode = 0.0;
const ntscChromaSum = 0.538021759;
let nesTexture: WebGLTexture | null = null;
let positionBuffer: WebGLBuffer | null = null;
let texCoordBuffer: WebGLBuffer | null = null;
// ── GB filter resources ─────────────────────────────────────────────────
let gbPass0Program: ShaderProgram | null = null;
let gbPass1Program: ShaderProgram | null = null;
let gbPass2Program: ShaderProgram | null = null;
let gbPass3Program: ShaderProgram | null = null;
let gbPass4Program: ShaderProgram | null = null;
let gbFbo: (WebGLFramebuffer | null)[] = [null, null, null, null];
let gbTex: (WebGLTexture | null)[] = [null, null, null, null];
let gbFboWidth = 0;
let gbFboHeight = 0;
let gbPrevFrameTex: WebGLTexture | null = null;
let gbPaletteTex: WebGLTexture | null = null;
let gbBackgroundTex: WebGLTexture | null = null;
let gbPrevFrameData: Uint8Array | null = null;
let gbAssetsLoaded = false;
let frameCount = 0; // For NTSC phase animation
const frameLimiter = createFrameLimiter(60);
let webglInitialized = false; // Track WebGL initialization state
let crosshair: ReturnType<typeof createCrosshair> | null = null; // Light-gun sight overlay
let crosshairPictureWidth = 256; // The picture width the sight overlay was created for
// Capture state for playing a Super Scope or SNES Mouse game with the mouse; fresh for every
// game load.
let superScopeSession = createSuperScopeSession();
let snesMouseSession = createSnesMouseSession();
let windowFocused = true;
let pointerReleasedByEscape = false;
let lockedPointerX = 0;
let lockedPointerY = 0;

function requestPointerLockFromUserGesture() {
    pointerReleasedByEscape = false;
    if (document.pointerLockElement !== canvas) {
        try {
            const pointerLockResult = canvas.requestPointerLock?.();
            pointerLockResult?.catch?.(() => {});
        } catch (_) {
        }
    }
}

function resetWebGLResources() {
    if (nesTexture) gl.deleteTexture(nesTexture);
    if (positionBuffer) gl.deleteBuffer(positionBuffer);
    if (texCoordBuffer) gl.deleteBuffer(texCoordBuffer);
    if (shaderProgram) gl.deleteProgram(shaderProgram);
    if (ntscPass1Program) gl.deleteProgram(ntscPass1Program);
    if (ntscPass2Program) gl.deleteProgram(ntscPass2Program);
    if (ntscPass1Texture) gl.deleteTexture(ntscPass1Texture);
    if (ntscPass1Framebuffer) gl.deleteFramebuffer(ntscPass1Framebuffer);
    nesTexture = null;
    positionBuffer = null;
    texCoordBuffer = null;
    shaderProgram = null;
    ntscPass1Program = null;
    ntscPass2Program = null;
    ntscPass1Texture = null;
    ntscPass1Framebuffer = null;
    ntscPass1TextureType = null;
    // GB resources
    for (const p of [gbPass0Program, gbPass1Program, gbPass2Program, gbPass3Program, gbPass4Program]) {
        if (p) gl.deleteProgram(p);
    }
    for (let i = 0; i < 4; i++) {
        if (gbTex[i]) gl.deleteTexture(gbTex[i]);
        if (gbFbo[i]) gl.deleteFramebuffer(gbFbo[i]);
    }
    if (gbPrevFrameTex) gl.deleteTexture(gbPrevFrameTex);
    // Keep gbPaletteTex and gbBackgroundTex alive (asset textures reusable)
    gbPass0Program = null;
    gbPass1Program = null;
    gbPass2Program = null;
    gbPass3Program = null;
    gbPass4Program = null;
    gbFbo = [null, null, null, null];
    gbTex = [null, null, null, null];
    gbFboWidth = 0;
    gbFboHeight = 0;
    gbPrevFrameTex = null;
}

function cacheProgramLocations(program: ShaderProgram) {
    program._uTextureLocation = gl.getUniformLocation(program, "u_texture");
    program._uTextureSizeLocation = gl.getUniformLocation(program, "u_textureSize");
    program._uOutputSizeLocation = gl.getUniformLocation(program, "u_outputSize");
    program._uFrameCountLocation = gl.getUniformLocation(program, "u_frameCount");
    program._uSourceSizeLocation = gl.getUniformLocation(program, "u_sourceSize");
    program._uChromaEncodeLocation = gl.getUniformLocation(program, "u_chromaEncode");
    program._uChromaSumLocation = gl.getUniformLocation(program, "u_chromaSum");
    program._uHardScanLocation = gl.getUniformLocation(program, "u_hardScan");
    program._uHardPixLocation = gl.getUniformLocation(program, "u_hardPix");
    program._uWarpXLocation = gl.getUniformLocation(program, "u_warpX");
    program._uWarpYLocation = gl.getUniformLocation(program, "u_warpY");
    program._uMaskDarkLocation = gl.getUniformLocation(program, "u_maskDark");
    program._uMaskLightLocation = gl.getUniformLocation(program, "u_maskLight");
    program._uScaleInLinearGammaLocation = gl.getUniformLocation(program, "u_scaleInLinearGamma");
    program._uShadowMaskLocation = gl.getUniformLocation(program, "u_shadowMask");
    program._uBrightBoostLocation = gl.getUniformLocation(program, "u_brightBoost");
    program._uHardBloomScanLocation = gl.getUniformLocation(program, "u_hardBloomScan");
    program._uHardBloomPixLocation = gl.getUniformLocation(program, "u_hardBloomPix");
    program._uBloomAmountLocation = gl.getUniformLocation(program, "u_bloomAmount");
    program._uShapeLocation = gl.getUniformLocation(program, "u_shape");
    program._aPositionLocation = gl.getAttribLocation(program, "a_position");
    program._aTexCoordLocation = gl.getAttribLocation(program, "a_texCoord");
    // GB-specific uniforms
    program._uPrevFrameLocation = gl.getUniformLocation(program, "u_prevFrame");
    program._uColorPaletteLocation = gl.getUniformLocation(program, "u_colorPalette");
    program._uBackgroundLocation = gl.getUniformLocation(program, "u_background");
    program._uGbPass1Location = gl.getUniformLocation(program, "u_gbPass1");
    program._uGbPass1SizeLocation = gl.getUniformLocation(program, "u_gbPass1Size");
}

function createProgram(vertexSource: string, fragmentSource: string) {
    const vertexShader = gl.createShader(gl.VERTEX_SHADER)!;
    gl.shaderSource(vertexShader, vertexSource);
    gl.compileShader(vertexShader);
    if (!gl.getShaderParameter(vertexShader, gl.COMPILE_STATUS)) {
        console.error("Vertex shader compilation failed:", gl.getShaderInfoLog(vertexShader));
        gl.deleteShader(vertexShader);
        return null;
    }

    const fragmentShader = gl.createShader(gl.FRAGMENT_SHADER)!;
    gl.shaderSource(fragmentShader, fragmentSource);
    gl.compileShader(fragmentShader);
    if (!gl.getShaderParameter(fragmentShader, gl.COMPILE_STATUS)) {
        console.error("Fragment shader compilation failed:", gl.getShaderInfoLog(fragmentShader));
        gl.deleteShader(fragmentShader);
        gl.deleteShader(vertexShader);
        return null;
    }

    const program = gl.createProgram()!;
    gl.attachShader(program, vertexShader);
    gl.attachShader(program, fragmentShader);
    gl.linkProgram(program);
    gl.deleteShader(vertexShader);
    gl.deleteShader(fragmentShader);

    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
        console.error("Shader program linking failed:", gl.getProgramInfoLog(program));
        gl.deleteProgram(program);
        return null;
    }

    cacheProgramLocations(program as ShaderProgram);
    return program as ShaderProgram;
}

function createNtscPass1Target() {
    ntscPass1Width = width * 4;
    ntscPass1Height = height;
    const floatTexExt = gl.getExtension("OES_texture_float");
    const colorBufferFloatExt = gl.getExtension("WEBGL_color_buffer_float") || gl.getExtension("EXT_color_buffer_float");
    const useFloat = Boolean(floatTexExt && colorBufferFloatExt);

    ntscPass1TextureType = useFloat ? gl.FLOAT : gl.UNSIGNED_BYTE;
    ntscChromaEncode = useFloat ? 0.0 : 1.0;
    ntscPass1Texture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, ntscPass1Texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, ntscPass1Width, ntscPass1Height, 0, gl.RGBA, ntscPass1TextureType, null);

    ntscPass1Framebuffer = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, ntscPass1Framebuffer);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, ntscPass1Texture, 0);

    const status = gl.checkFramebufferStatus(gl.FRAMEBUFFER);
    if (status !== gl.FRAMEBUFFER_COMPLETE) {
        console.warn("NTSC pass1 framebuffer incomplete, falling back to UNSIGNED_BYTE", status);
        gl.bindTexture(gl.TEXTURE_2D, ntscPass1Texture);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, ntscPass1Width, ntscPass1Height, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
        ntscPass1TextureType = gl.UNSIGNED_BYTE;
        ntscChromaEncode = 1.0;
        const retryStatus = gl.checkFramebufferStatus(gl.FRAMEBUFFER);
        if (retryStatus !== gl.FRAMEBUFFER_COMPLETE) {
            console.error("NTSC pass1 framebuffer still incomplete", retryStatus);
            return false;
        }
    }
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    return true;
}

// ── GB filter setup & asset loading ─────────────────────────────────────

function createGbFbo(w: number, h: number, linear: boolean): { tex: WebGLTexture; fbo: WebGLFramebuffer } | null {
    const tex = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    const filt = linear ? gl.LINEAR : gl.NEAREST;
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filt);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filt);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);

    const fbo = gl.createFramebuffer()!;
    gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
    if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) {
        console.error("GB framebuffer incomplete");
        gl.deleteTexture(tex);
        gl.deleteFramebuffer(fbo);
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        return null;
    }
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    return { tex, fbo };
}

function ensureGbFbos(w: number, h: number) {
    if (gbFboWidth === w && gbFboHeight === h && gbFbo[0]) return true;
    // Recreate all 4 intermediate FBOs at new size
    for (let i = 0; i < 4; i++) {
        if (gbTex[i]) gl.deleteTexture(gbTex[i]);
        if (gbFbo[i]) gl.deleteFramebuffer(gbFbo[i]);
    }
    for (let i = 0; i < 4; i++) {
        const pair = createGbFbo(w, h, false);
        if (!pair) return false;
        gbTex[i] = pair.tex;
        gbFbo[i] = pair.fbo;
    }
    gbFboWidth = w;
    gbFboHeight = h;
    return true;
}

/**
 * Fetch an image into a texture. `rawColor` uploads the stored bytes without the browser's colour
 * space conversion, as look-up tables need.
 */
function loadImageTexture(url: string, linear: boolean, rawColor = false): Promise<WebGLTexture | null> {
    return new Promise((resolve) => {
        const img = new Image();
        img.onload = () => {
            const tex = gl.createTexture()!;
            gl.bindTexture(gl.TEXTURE_2D, tex);
            if (rawColor) gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
            gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
            if (rawColor) gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.BROWSER_DEFAULT_WEBGL);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
            const filt = linear ? gl.LINEAR : gl.NEAREST;
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filt);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filt);
            resolve(tex);
        };
        img.onerror = () => {
            console.error("Failed to load filter texture:", url);
            resolve(null);
        };
        img.src = url;
    });
}

async function loadGbAssets() {
    if (gbAssetsLoaded && gbBackgroundTex) return true;
    const bgUrl = new URL("./assets/gb-background.png", import.meta.url).href;
    const bg = await loadImageTexture(bgUrl, true);
    if (!bg) return false;
    gbBackgroundTex = bg;
    gbAssetsLoaded = true;
    return true;
}

/**
 * Upload the Game Boy LCD filter's palette texture: 2x1 RGBA, background
 * then foreground, as the shader samples it at x = 0.25 and x = 0.75.
 */
function uploadGbPaletteTexture(rgba: Uint8Array) {
    if (!gbPaletteTex) gbPaletteTex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, gbPaletteTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 2, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, rgba);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
}

/**
 * Keep a Game Boy game's shade palette and the LCD filter in step: the game
 * draws grey under the filter, and the filter draws the chosen palette.
 * `starting` applies the filter's DMG Green starting palette.
 */
function syncGbPaletteWithFilter(starting: boolean): Promise<void> {
    if (emulator?.kind !== "gb") return Promise.resolve();
    const filterOn = filters[currentFilter]?.type === "gb";
    // Asked before the next frame, so the answer is in before that frame is drawn.
    return host.request({ type: "lcdFilter", starting, on: filterOn }).then(uploadGbPaletteTexture, (error: unknown) => {
        // A core that panicked answers nothing more; its game has stopped.
        console.error("Could not set the LCD filter:", error);
    });
}

/** The shade palette last shown on an original Game Boy game, which the next one starts on (nr-5cdb). */
let rememberedGbPalette: string | null = null;
/** Remember the palette now shown, if it is an original Game Boy game's. */
function rememberGbPalette() {
    rememberedGbPalette = gbShadePaletteShown(host.facts()) ?? rememberedGbPalette;
}

/**
 * A game has just loaded: a Game Boy game starts on the LCD filter's starting palette, and an
 * original Game Boy game then on the palette last shown on one, whichever console came between.
 */
async function startGbPalette() {
    await syncGbPaletteWithFilter(true);
    const shown = gbShadePaletteShown(host.facts());
    const remembered = rememberedGbPalette;
    if (shown !== null && remembered !== null && shown !== remembered) {
        try {
            if (await host.request({ type: "paletteTo", name: remembered })) await syncGbPaletteWithFilter(false);
        } catch (error: unknown) {
            console.error("Could not start on the remembered palette:", error);
        }
    }
    rememberGbPalette();
}

function setupGbPrograms() {
    const stockProgram = createProgram(commonVertGlsl, stockFragGlsl);
    const pass0Program = createProgram(gbPass0VertexSource, gbPass0FragmentSource);
    const pass1Program = createProgram(gbPass1VertexSource, gbPass1FragmentSource);
    const pass2Program = createProgram(gbBlurVertexSource, gbPass2FragmentSource);
    const pass3Program = createProgram(gbBlurVertexSource, gbPass3FragmentSource);
    const pass4Program = createProgram(gbPass4VertexSource, gbPass4FragmentSource);
    if (!stockProgram || !pass0Program || !pass1Program || !pass2Program || !pass3Program || !pass4Program) {
        for (const program of [stockProgram, pass0Program, pass1Program, pass2Program, pass3Program, pass4Program]) {
            if (program) {
                gl.deleteProgram(program);
            }
        }
        shaderProgram = null;
        gbPass0Program = null;
        gbPass1Program = null;
        gbPass2Program = null;
        gbPass3Program = null;
        gbPass4Program = null;
        return false;
    }
    shaderProgram = stockProgram;
    gbPass0Program = pass0Program;
    gbPass1Program = pass1Program;
    gbPass2Program = pass2Program;
    gbPass3Program = pass3Program;
    gbPass4Program = pass4Program;
    // Create previous-frame texture at source (GB) resolution
    gbPrevFrameTex = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, gbPrevFrameTex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, width, height, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);

    // FBOs created lazily in renderGbPass (to match canvas size)
    // Start async asset loading (palette + background PNGs)
    loadGbAssets();
    return true;
}

const gbaPipeline = createGbaPipeline(gl, {
    createProgram,
    loadImageTexture: (url, linear) => loadImageTexture(url, linear, true),
    positionBuffer: () => positionBuffer,
});

/** The size of the frame the host delivered last, as `frameSizeChange` reads a core's. */
function hostFrameSize(): FrameSizeSource {
    const facts = host.facts();
    if (facts?.frameWidth == null || facts.frameHeight == null) return {};
    const { frameWidth, frameHeight } = facts;
    return { frame_width: () => frameWidth, frame_height: () => frameHeight };
}

/** The console's own lines (224 for a SNES, 240 for an N64), whatever size its current frame has. */
function nominalLines(): number {
    const facts = host.facts();
    return followsFrameSize(emulator?.kind) && facts ? facts.screenHeight : height;
}

function renderFrameWithCurrentPipeline(frame: Uint8Array, sourceFormat: number = gl.RGBA): boolean {
    // A SNES frame is 512x448 in hi-res and interlace, an N64's 640x480 at high resolution: the texture follows it, unaveraged.
    const resized = followsFrameSize(emulator?.kind) ? frameSizeChange({ width, height }, hostFrameSize()) : null;
    if (resized) {
        ({ width, height } = resized);
        if (nesTexture) {
            gl.bindTexture(gl.TEXTURE_2D, nesTexture);
            allocateFrameTextureStorage();
        }
        // The NTSC first pass is sized from the frame: a stale one would sample half the rows.
        if (filterPipelineNeedsRebuild(currentFilter, currentFilter, filters, { width: ntscPass1Width, height: ntscPass1Height }, { width, height })) {
            initWebGL();
        }
    }
    lastFrame = { frame, format: sourceFormat };
    if (isGbaLook(currentFilter)) {
        return gbaPipeline.render(currentFilter, frame, sourceFormat, width, height, canvas.width, canvas.height);
    }
    const pipeline = selectRenderPipeline({
        filterType: filters[currentFilter]?.type,
        gbAssetsLoaded,
        hasSinglePassShader: shaderProgram !== null,
    });

    if (pipeline === "ntsc") {
        return renderNtscPass(frame);
    }

    if (pipeline === "gb") {
        return renderGbPass(frame);
    }

    return renderSinglePass(frame, sourceFormat);
}

function setupFilterPrograms(filterName: string) {
    const filter = (filters as Record<string, FilterDef>)[filterName];
    if (!filter) {
        console.error("Unknown filter:", filterName);
        return false;
    }

    if (filter.type === "ntsc") {
        ntscPass1Program = createProgram(ntscPass1VertGlsl, ntscPass1FragGlsl);
        ntscPass2Program = createProgram(ntscPass2VertGlsl, ntscPass2FragGlsl);
        if (!ntscPass1Program || !ntscPass2Program) {
            return false;
        }
        if (!createNtscPass1Target()) {
            return false;
        }
        shaderProgram = null;
        return true;
    }

    if (filter.type === "gb") {
        return setupGbPrograms();
    }

    if (filter.type === "gba") {
        // Drawn by gbaPipeline, which prepared the look before it became the drawn one.
        shaderProgram = null;
        return true;
    }

    shaderProgram = createProgram(commonVertGlsl, filter.fragmentShader!);
    return Boolean(shaderProgram);
}

function initWebGL() {
    // Make this function idempotent - clean up if re-initializing
    if (webglInitialized) {
        resetWebGLResources();
    }

    // Create texture for NES framebuffer
    nesTexture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, nesTexture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);

    // Allocate texture storage once (we'll update with texSubImage2D per frame)
    allocateFrameTextureStorage();

    // Create vertex buffers for a full-screen quad
    positionBuffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, positionBuffer);
    const positions = new Float32Array([
        -1.0, -1.0,
        1.0, -1.0,
        -1.0, 1.0,
        1.0, 1.0
    ]);
    gl.bufferData(gl.ARRAY_BUFFER, positions, gl.STATIC_DRAW);

    texCoordBuffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, texCoordBuffer);
    const texCoords = new Float32Array([
        0.0, 1.0,
        1.0, 1.0,
        0.0, 0.0,
        1.0, 0.0
    ]);
    gl.bufferData(gl.ARRAY_BUFFER, texCoords, gl.STATIC_DRAW);

    if (!setupFilterPrograms(currentFilter)) {
        webglInitialized = false;
        return false;
    }

    webglInitialized = true;
    return true;
}

/**
 * Move the Filter button to the next look at once; the picture follows when the look is ready
 * (a GBA look's images are fetched the first time), and the button goes back if it cannot be.
 */
function cycleFilter() {
    const consoleKind = emulator?.kind ?? "nes";
    chooseFilter(cycleFilterKey(buttonFilterKey(filterSelection), filterKeys, filters, consoleKind));
}

/** Draw with the look `next` from now on, once its images are ready. */
function chooseFilter(next: string) {
    filterSelection = requestFilter(filterSelection, next);
    if (!isGbaLook(next)) {
        showFilter(filterReady(filterSelection, next));
        return;
    }
    void gbaPipeline.prepare(next).then((ready) => {
        if (ready) {
            showFilter(filterReady(filterSelection, next));
        } else {
            filterSelection = filterFailed(filterSelection, next);
            updateFilterToggleButtonLabel();
        }
    });
}

/** Draw with the selection's shown look from now on. */
function showFilter(selection: FilterSelection) {
    const changed = selection.shown !== currentFilter;
    filterSelection = selection;
    if (changed) {
        currentFilter = selection.shown;
        rememberShownLook();
        // Recreate buffers and textures but keep running state
        if (!initWebGL()) {
            console.error("Failed to switch filter");
        }
        void syncGbPaletteWithFilter(false);
        if (paused && emulator?.kind === "gba" && lastFrame) {
            renderFrameWithCurrentPipeline(lastFrame.frame, lastFrame.format);
        }
    }
    updateFilterToggleButtonLabel();
}

/**
 * The game host (nr-99pa.9.1): loading, the frame loop, the picture, sound, input and resetting go
 * through its messages. The core runs in its worker, off this page's main thread (nr-99pa.9.6).
 */
const gameWorker = new Worker(new URL("./host/game_worker.ts", import.meta.url), { type: "module" });
const host = createWorkerHost(gameWorker);
// A worker that could not even start answers nothing: whatever waits on it is told so. Once it has
// answered, an error in it is the request's own, answered as such.
gameWorker.addEventListener("error", (event) => {
    if (!host.answered()) host.failed(new Error(event.message || "The game could not start"));
});
/** The host's input as a core-shaped object: device questions from its facts, setters as messages. */
const hostInput = inputCore(host);

/** The console the game host runs, of the game that last started; null before one. */
type ActiveEmulator = { kind: ConsoleKind };
let emulator: ActiveEmulator | null = null;
/** The running console is the NES, for NES-specific code paths. */
let nes = false;
/**
 * A game's CPU debugger panel and the core it drives through the game host, of any console; made
 * when the game starts, gone with its core.
 */
let cpuDebugger: { view: CpuPanelView; core: CpuPanelCore } | null = null;

/** What the NES panel asks of `WasmNes`, through the game host. */
type NesDebuggerCore = HostDebugger<
    Pick<
        WasmNes,
        | "debugger_snapshot_json"
        | "debugger_disasm_json"
        | "debugger_ppu_pattern_tables_rgba"
        | "debugger_ppu_nametables_rgba"
        | "debugger_ppu_scroll_json"
        | "debugger_toggle_ppu_viewer"
        | "debugger_hexdump_prev_16"
        | "debugger_hexdump_next_16"
        | "debugger_hexdump_set_base"
        | "debugger_watch_add"
        | "debugger_watch_remove"
        | "debugger_watch_update"
        | "debugger_run_to_next_frame"
        | "debugger_run_to_next_scanline"
        | "debugger_run_to_nmi"
        | "debugger_run_to_irq"
    >
> &
    CpuPanelCore;

/** An NES game's debugger, through the game host; null for any other console or with no game. */
let nesDebug: NesDebuggerCore | null = null;

/**
 * The debugger's calls through the game host, typed as the panel at hand asks for them: the host
 * forwards the debugger's calls only, whatever the type says.
 */
function debuggerThroughHost<D>(): D {
    return hostDebugger(host) as D;
}

function frameTextureFormat(): number {
    return emulator && CONSOLES[emulator.kind].frameFormat === "rgb" ? gl.RGB : gl.RGBA;
}

function allocateFrameTextureStorage() {
    const textureFormat = frameTextureFormat();
    gl.texImage2D(gl.TEXTURE_2D, 0, textureFormat, width, height, 0, textureFormat, gl.UNSIGNED_BYTE, null);
}

let romBytes: Uint8Array | null = null;
/** The game from a file or the library that last loaded, which a file that fails to load must not displace (nr-lz3y). */
let loadedGame: { bytes: Uint8Array; metadata: { name: string; size: number; bytes: Uint8Array } | null } | null = null;
let romMetadata: { name: string; size: number; bytes: Uint8Array } | null = null;
let saveStateController: { save(): Promise<boolean>; load(): Promise<boolean> } | null = null;
/** Counts the cores the host has made, so what was set up for one core is never used with the next. */
let coreGeneration = 0;
/** The running Nintendo 64 game's cartridge save, kept as the game writes it, with the core it keeps it for. */
let cartridgeSave: { generation: number; keeper: CartridgeSaveKeeper } | null = null;
let saveSlot: SaveSlotState = "empty";
let running = false;
let paused = false;
let romFromFile = false; // true only when ROM was loaded from the file input
/** The firmware the running SNES game was given, which the host sends along with it (nr-ayk5.4). */
let currentFirmware: { chip: string; image: Uint8Array } | null = null;
/**
 * The running game came from the host of a network game (nr-ayk5.4): it is not kept, so it gets no
 * library entry, no picture and no save state, and it goes when playing together ends.
 */
let receivedGame: GamePackage | null = null;
/** The 3-2-1 count before playing together is on; nothing may skip or interrupt it. */
let netplayCounting = false;
/**
 * Playing together (nr-ayk5.5): the game both browsers play, from the start until it is left —
 * the host playing on alone, or the joiner going back to the library.
 */
let play: Play | null = null;
let playScreen: PlayScreen | null = null;
let playRole: Role | null = null;
/** The picture of the last frame of the shared game the frame loop asked for, as the game host gives it. */
let playFrame: Promise<Uint8Array> | null = null;
/** This player ended playing together, rather than the other ending it or leaving. */
let endingHere = false;
const PLAY_LOCKED = "Not available while playing together";

/** Playing together, and not yet ended. */
function playing(): boolean {
    return play !== null && play.view().phase !== "ended";
}

/** What playing together greys out: while it lasts, and for the joiner until they go back to the library. */
function playLocked(): boolean {
    return play !== null && (play.view().phase !== "ended" || playRole === "join");
}

/** Playing together has ended and this is the joiner: only Back to library is left. */
function playEndedForJoiner(): boolean {
    return play?.view().phase === "ended" && playRole === "join";
}

/** A greyed-out control was used: it says why, briefly, over the game. */
function refusedWhilePlaying(): boolean {
    if (!playLocked()) return false;
    toastOverlay.show(PLAY_LOCKED);
    return true;
}

/** While playing together every local pad press drives this player, whichever port it aims at. */
function playPress(controller: number, button: number, pressed: boolean): boolean {
    if (!playing()) return false;
    play!.press(controller, button, pressed);
    return true;
}
/** Game Boy Color LCD colour correction; lives for the page, not across reloads (like Filter). */
const cgbColor = createCgbColorControl({
    refreshButton: () => updateCgbColorButton(),
    showMessage: (message) => toastOverlay.show(message)
});
/** Game Boy Advance LCD colour correction; its own choice, kept for the page like the one above. */
let gbaColorCorrection = false;
const cgbColorToggleBtn = document.getElementById("cgb-color-toggle") as HTMLButtonElement | null;

/**
 * Show the Colors button only while a colour Game Boy or a Game Boy Advance game is running (not paused),
 * labelled in the core's words. It also remembers the running game's choice (F8 may have changed it) so the
 * next game starts from it.
 */
function updateCgbColorButton() {
    const facts = host.facts();
    if (emulator?.kind === "gb") {
        cgbColor.follow(facts?.picture.colorCorrection ?? false);
    } else if (emulator?.kind === "gba") {
        gbaColorCorrection = facts?.picture.colorCorrection ?? false;
    }
    if (!cgbColorToggleBtn) return;
    const visible = cgbColorButtonVisible({
        kind: emulator?.kind ?? null,
        isColor: facts?.isColor ?? false,
        running,
        paused,
    });
    cgbColorToggleBtn.style.display = visible ? "" : "none";
    cgbColorToggleBtn.disabled = paused;
    if ((emulator?.kind === "gb" || emulator?.kind === "gba") && facts) cgbColorToggleBtn.textContent = facts.picture.colorLabel;
}

/** The running Game Boy game's colour correction, through the game host. */
const cgbColorCore = {
    colorCorrection: () => host.facts()?.picture.colorCorrection ?? false,
    setColorCorrection: async (on: boolean) => (await host.request({ type: "setColorCorrection", on })).picture.colorLabel,
};

/** Switch the running game's colour correction, as F8 does on a GBA and the old button did. */
function toggleColorCorrection() {
    if (emulator?.kind === "gba") {
        cyclePaletteAction();
    } else if (emulator?.kind === "gb") {
        cgbColor.click(cgbColorCore).catch((error: unknown) => console.error("Could not switch the colours:", error));
    }
}

/** The Colors list: the correction off and on, in the core's own words, the current one ticked. */
async function colorChoices(): Promise<{ labels: string[]; on: boolean }> {
    if (emulator?.kind !== "gb" && emulator?.kind !== "gba") return { labels: [], on: false };
    return host.request({ type: "colorChoices" });
}

if (cgbColorToggleBtn) {
    createChoiceMenu({
        anchor: cgbColorToggleBtn,
        title: "Colours",
        footer: "Switch with",
        footerKeys: ["F8"],
        choices: async () => {
            const { labels, on } = await colorChoices();
            return labels.map((label, index) => ({ label: label.replace(/^Colors: /, ""), selected: (index === 1) === on }));
        },
        onPick: (index) => {
            if ((index === 1) !== (host.facts()?.picture.colorCorrection ?? false)) toggleColorCorrection();
        },
    });
}

/** The Palette button names the palette in use and lists them all; F8 steps to the next. */
const paletteCycleBtn = document.getElementById("palette-cycle") as HTMLButtonElement | null;

/** Show the Palette button only where F8 changes something; its label is the core's. */
function updatePaletteButton() {
    if (!paletteCycleBtn) return;
    const label = emulator?.kind === "nes" || emulator?.kind === "gb" ? (host.facts()?.picture.paletteLabel ?? "") : "";
    const visible = paletteButtonVisible({ kind: emulator?.kind ?? null, label, running, paused });
    paletteCycleBtn.style.display = visible ? "" : "none";
    paletteCycleBtn.disabled = paused;
    if (visible) paletteCycleBtn.textContent = label;
}

/** Whether the running console has palettes F8 steps through. */
function hasPalettes(): boolean {
    return emulator?.kind === "nes" || emulator?.kind === "gb";
}

/** The palette in use, as the game host's facts last said. */
function paletteInUse(): string {
    return host.facts()?.picture.paletteLabel ?? "";
}

if (paletteCycleBtn) {
    let paletteNames: string[] = [];
    /** The order the palettes were first listed in for this game, so the list keeps still. */
    let paletteOrder: string[] | null = null;
    let paletteOrderGame: string | null = null;
    paletteCycleBtn.addEventListener("click", () => {
        if (paletteOrderGame !== (romMetadata?.name ?? null)) {
            paletteOrder = null;
            paletteOrderGame = romMetadata?.name ?? null;
        }
    }, { capture: true });
    createChoiceMenu({
        anchor: paletteCycleBtn,
        title: "Palette",
        footer: "Cycle with",
        footerKeys: ["F8"],
        choices: async () => {
            const listed = hasPalettes() ? await host.request({ type: "palettes" }) : [];
            const current = paletteInUse();
            paletteNames = listed.length ? stablePaletteOrder(paletteOrder, listed) : [];
            paletteOrder = paletteNames.length ? paletteNames : paletteOrder;
            return paletteNames.map((name) => ({ label: name.replace(/^Palette: /, ""), selected: name === current }));
        },
        onPick: (index) => {
            const name = paletteNames[index];
            if (!hasPalettes() || paused || name === paletteInUse()) return;
            void host.request({ type: "paletteTo", name }).then(
                (found) => {
                    if (found) {
                        toastOverlay.show(name);
                        void syncGbPaletteWithFilter(false);
                        rememberGbPalette();
                    }
                    updateCgbColorButton();
                    updatePaletteButton();
                },
                (error: unknown) => console.error("Could not change the palette:", error),
            );
        },
    });
}

/** "Game Boy games run on": remembered in this browser, applied when an original Game Boy game starts or is Reset. */
const gbHardwareSelect = document.getElementById("gb-hardware") as HTMLSelectElement | null;
const gbHardwareNote = document.getElementById("gb-hardware-note");
let gbHardware: GbHardwareChoice = readGbHardwareChoice(browserStorage());
if (gbHardwareSelect) gbHardwareSelect.value = gbHardware;

/** Show "Applies when you press Reset" only while an original Game Boy game runs on the other console. */
function updateGbHardwareNote() {
    if (!gbHardwareNote) return;
    const facts = emulator?.kind === "gb" ? host.facts() : null;
    const visible = gbHardwareNoteVisible({
        kind: emulator?.kind ?? null,
        running,
        isOriginalGame: facts?.picture.isOriginalGame ?? false,
        runsOnColor: facts?.isColor ?? false,
        choice: gbHardware
    });
    gbHardwareNote.classList.toggle("hidden", !visible);
}

gbHardwareSelect?.addEventListener("change", () => {
    gbHardware = gbHardwareSelect.value === "cgb" ? "cgb" : "dmg";
    writeGbHardwareChoice(browserStorage(), gbHardware);
    if (emulator?.kind === "gb") {
        host.request({ type: "setOriginalGamesOnColor", on: gbHardware === "cgb" }).catch((error: unknown) => {
            console.error("Could not choose the console Game Boy games run on:", error);
        });
    }
    updateGbHardwareNote();
});

/** After a Reset or a state load, which may have moved a Game Boy game to the other console. */
function refreshAfterGbConsoleChange() {
    if (emulator?.kind !== "gb") return;
    void syncGbPaletteWithFilter(false);
    updateCgbColorButton();
    updatePaletteButton();
    updateGbHardwareNote();
}

// ── Recording and replaying runs (nr-5qo5): the Record button, its window and the badge ──
/** Made once Play together exists, since what it may do depends on playing together. */
let recordRun: ReturnType<typeof createRecordRun> | null = null;
/** The Record window paused the game, so its closing resumes it. */
let pausedByRecord = false;

/** What a run should do when the game restarts for it. */
type RunRequest = { mode: "record" } | { mode: "replay"; bytes: Uint8Array; checkpoint: number | null; keep: boolean };

/** Draws the Record button, its chip and the fullscreen badge again for the game as it is now. */
function updateAutorunControls() {
    recordRun?.refresh();
}

/** The run the core records or replays, whichever console it is, from the host's facts; null with no core. */
function runFacts(): RunFacts | null {
    return host.facts()?.run ?? null;
}

/** What the core's run is doing, in the window's terms. */
function recordStatus(): RunStatus {
    const facts = running ? host.facts() : null;
    if (!facts || !facts.run.active) return { kind: "idle" };
    const fps = facts.frameRateHz;
    const seconds = secondsOf(facts.run.frameIndex, fps);
    if (facts.run.replaying) {
        return { kind: "replaying", seconds, lengthSeconds: secondsOf(facts.run.totalFrames, fps) };
    }
    return facts.run.recording ? { kind: "recording", seconds } : { kind: "idle" };
}

/**
 * Ends the run the way Eject does: a recording is saved, a replay stops. A Keep-recording run is
 * a replay until its recorded part ends, as its chip says, so it is not saved before then. Both
 * messages are sent at once, so the run ends before anything asked of the host after this.
 */
async function endRun(): Promise<void> {
    const run = runFacts();
    if (!run) return;
    // Named now: whatever follows Eject (joining a game played together) may open another game
    // before the run's file comes back, and the file is the recorded game's.
    const romName = romMetadata?.name;
    const saved = ejectSaves(run) ? host.request({ type: "stopRun" }) : null;
    const cleared = host.request({ type: "clearRun" });
    try {
        const bytes = saved ? await saved : null;
        await cleared;
        if (bytes && bytes.length > 0) triggerAutorunDownload(bytes, romName);
    } catch (error: unknown) {
        // A core that panicked answers nothing more: its run is gone with it.
        console.error("Could not end the run:", error);
    }
}

// ── Opening another game while a run records asks first (nr-3cgc) ──
const leaveRecording = createLeaveRecording({
    dialog: document.getElementById("leave-recording") as HTMLDialogElement,
    line: document.getElementById("leave-recording-line") as HTMLElement,
    saveButton: document.getElementById("leave-recording-save") as HTMLButtonElement,
    discardButton: document.getElementById("leave-recording-discard") as HTMLButtonElement,
    keepButton: document.getElementById("leave-recording-keep") as HTMLButtonElement,
});
/** The leave-recording window paused the game, so Keep recording resumes it. */
let pausedByLeave = false;

/**
 * Whether the running game may be left for the game `name`: at once, unless a run records. Then
 * the game pauses and the player is asked first: Save and open saves the run as Eject does, Throw
 * away and open throws it away as Reset does, and Keep recording goes back to the game, out of
 * the library too, as it was before the window opened. A replay just stops, as Eject stops it.
 */
async function mayLeaveRecording(name: string): Promise<boolean> {
    const run = running ? runFacts() : null;
    if (!run || !emulator || !romMetadata || !ejectSaves(run)) return true;
    // The window already holds the question; another game chosen meanwhile is not opened.
    if (leaveRecording.isOpen()) return false;
    pausedByLeave = !shownPaused();
    if (pausedByLeave) pauseResume();
    const choice = await leaveRecording.ask(gameTitle(name, emulator.kind).title, gameTitle(romMetadata.name, emulator.kind).title);
    const resume = pausedByLeave;
    pausedByLeave = false;
    if (choice === "keep") {
        // The same file can be chosen again later.
        romInput.value = "";
        if (libraryOverGame) backToGame();
        else canvas.focus();
        if (resume && running && paused) pauseResume();
        return false;
    }
    if (choice === "save") {
        await endRun();
        updateAutorunControls();
    } else {
        await cancelActiveRecording();
    }
    return true;
}

/** Restarts the game from power-on with a run armed: a recording, or a replay from its start point. */
async function restartForRun(run: RunRequest) {
    if (!running || !host.facts() || !romBytes) return;
    if (run.mode === "replay") {
        // The core reads a run more strictly than the window does: ask it first, so a run it
        // refuses leaves the game playing rather than restarting it for nothing.
        try {
            await host.request({ type: "checkReplay", bytes: run.bytes, checkpoint: run.checkpoint, keep: run.keep });
        } catch {
            toastOverlay.show("Couldn’t read this file. Choose a run saved by NESER.");
            return;
        }
    }
    running = false;
    paused = false;
    startBtn!.disabled = false;
    await start(run);
}

// ── Which view shows: the library (no game, or opened over a paused one) or the game ──
/** The name of the game last picked, for the library's error heading. */
let lastPickedName: string | null = null;
/** The running game stopped on an error: its picture stays, with the stopped-game message. */
let gameCrashed = false;
/** WebGL is missing, so no game can be shown; the library says so of the browser. */
let browserCannotDraw = false;

const appMain = document.querySelector("main.app-main") as HTMLElement;
const libraryChooseBtn = document.getElementById("library-choose") as HTMLButtonElement;
const libraryBackBtn = document.getElementById("library-back") as HTMLButtonElement;
const libraryOpenBtn = document.getElementById("library-open") as HTMLButtonElement;
const libraryAgainEl = document.getElementById("library-again") as HTMLElement;
const libraryAgainNameEl = document.getElementById("library-again-name") as HTMLElement;
const libraryDropEl = document.getElementById("library-drop") as HTMLElement;
/** The library is showing over a game that waits under it. */
let libraryOverGame = false;
/** Opening the library paused the game, so going back resumes it. */
let pausedByLibrary = false;

function updateView() {
    const view = (!running && !gameCrashed) || libraryOverGame ? "library" : "game";
    const shownNow = appMain.dataset.view !== view;
    appMain.dataset.view = view;
    // Brief notes show wherever the player is: over the picture, or at the top of the library.
    const toastHost = view === "library" ? document.getElementById("library") : screenWrap;
    if (toastHost && toastContainer.parentElement !== toastHost) toastHost.appendChild(toastContainer);
    // Zoom's limits are measured on the shown picture, so measure again once it shows.
    if (shownNow && view === "game") updateZoomButtonState();
    libraryOpenBtn.setAttribute("aria-pressed", view === "library" ? "true" : "false");
    libraryBackBtn.classList.toggle("hidden", !(running && libraryOverGame));
    const again = !running && romMetadata !== null;
    libraryAgainEl.classList.toggle("hidden", !again);
    if (again) libraryAgainNameEl.textContent = gameTitle(romMetadata!.name, "nes").title;
}

function openLibraryOverGame() {
    if (refusedWhilePlaying()) return;
    // A stopped game has nothing to go back to: the Library is then Back to library.
    if (gameCrashed) {
        clearGameStopped();
        stop();
        return;
    }
    if (!running || libraryOverGame) return;
    captureRecentThumbnail();
    libraryOverGame = true;
    pausedByLibrary = !shownPaused();
    if (pausedByLibrary) pauseResume();
    updateView();
    libraryChooseBtn.focus();
}

function backToGame() {
    if (!libraryOverGame) return;
    libraryOverGame = false;
    hideLibraryError();
    if (pausedByLibrary && running && paused) pauseResume();
    pausedByLibrary = false;
    updateView();
    canvas.focus();
}

/** A new game replaces the one under the library, so there is nothing to go back to. */
function leaveLibraryForNewGame() {
    libraryOverGame = false;
    pausedByLibrary = false;
    clearGameStopped();
}

libraryChooseBtn.addEventListener("click", () => romInput.click());

/** The library's own keys: O chooses a file, / goes to the search. */
function libraryKey(event: KeyboardEvent) {
    // The game's Ctrl shortcuts wait with the game, rather than reaching the browser's reload or find.
    if ((event.ctrlKey || event.metaKey) && (event.code === "KeyR" || event.code === "KeyF")) {
        event.preventDefault();
        return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.code === "KeyO") {
        event.preventDefault();
        romInput.click();
    } else if (event.key === "/") {
        event.preventDefault();
        (document.getElementById("library-search") as HTMLInputElement).focus();
    }
}

document.getElementById("library-error-choose")!.addEventListener("click", () => romInput.click());
// A game that stopped on an error starts again on a fresh console: the old one may have panicked,
// and a panicked core refuses every later call.
document.getElementById("game-error-reset")!.addEventListener("click", async () => {
    const kind = emulator?.kind;
    clearGameStopped();
    // The old console's run is over, stopped or not: start() loads the game only onto a console
    // at rest, and would otherwise leave the fresh one without it (nr-0o0n).
    running = false;
    paused = false;
    updateEmulationButtons();
    if (kind) await createEmulatorInstance(kind);
    await start();
    if (running) canvas.focus();
});
document.getElementById("game-error-library")!.addEventListener("click", () => {
    clearGameStopped();
    stop();
});
libraryBackBtn.addEventListener("click", backToGame);
libraryOpenBtn.addEventListener("click", () => {
    if (libraryOverGame) backToGame();
    else openLibraryOverGame();
});

// ── "Continue playing": the games last played in this browser ──
const recentGames = createRecentGamesStore();
const recentEl = document.getElementById("recent") as HTMLElement;
const recentRowEl = document.getElementById("recent-row") as HTMLElement;

async function refreshRecentGames() {
    const games = await recentGames.list().catch(() => [] as RecentGame[]);
    renderRecentGames(recentRowEl, games, new Date(), (game) => void loadRecentGame(game));
    recentEl.classList.toggle("hidden", games.length === 0);
}

/** Remembers the game that just started, as played now. */
function rememberRecentGame() {
    const facts = host.facts();
    if (!romMetadata || !romBytes || !facts || receivedGame) return;
    const game: RecentGame & { bytes: Uint8Array } = {
        name: romMetadata.name,
        system: gameTitle(romMetadata.name, facts.kind, facts.isColor).system,
        bytes: romBytes,
        fromFile: romFromFile,
        playedAt: Date.now(),
        thumbnail: null,
    };
    void recentGames.remember(game).then(refreshRecentGames, (err) => console.error("Failed to remember the game", err));
}

/** Keeps a picture of the running game's last frame for its card, before it stops or is left. */
function captureRecentThumbnail() {
    if (!running || !lastFrame || !romMetadata || receivedGame) return;
    const channels = lastFrame.format === gl.RGB ? 3 : 4;
    const picture = frameThumbnail(lastFrame.frame, channels, width, height);
    if (!picture) return;
    void keepThumbnail(recentGames, browserStorage(), romMetadata.name, picture).then(refreshRecentGames, (err) =>
        console.error("Failed to keep the game's picture", err)
    );
}

document.getElementById("recent-clear")!.addEventListener("click", () => {
    void recentGames.clear().then(refreshRecentGames, (err) => console.error("Failed to clear the recent games", err));
});
// Most players leave by closing the tab, so the picture is also taken whenever the page is hidden.
document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") captureRecentThumbnail();
});
window.addEventListener("pagehide", () => captureRecentThumbnail());
// A picture the last page took as it went may not have reached the database before it did.
void applyPendingThumbnail(recentGames, browserStorage())
    .catch((err) => console.error("Failed to keep the last game's picture", err))
    .then(refreshRecentGames);

// A game file dropped anywhere on the page is loaded and started.
const dragHasFiles = (event: DragEvent) => event.dataTransfer?.types.includes("Files") ?? false;
document.addEventListener("dragover", (event) => {
    if (!dragHasFiles(event)) return;
    event.preventDefault();
    libraryDropEl.classList.add("library-hero-drag");
});
document.addEventListener("dragleave", (event) => {
    if (event.relatedTarget === null) libraryDropEl.classList.remove("library-hero-drag");
});
document.addEventListener("drop", (event) => {
    if (!dragHasFiles(event)) return;
    event.preventDefault();
    libraryDropEl.classList.remove("library-hero-drag");
    const file = event.dataTransfer?.files[0];
    if (file) void loadRomFile(file);
});

const gameTitleEl = document.getElementById("game-title");
/** The top bar names the running game and its system; it is empty while nothing runs. */
function updateGameTitle() {
    if (!gameTitleEl) return;
    const shown = running && emulator !== null && romMetadata !== null;
    gameTitleEl.classList.toggle("hidden", !shown);
    if (!shown) return;
    const isColor = host.facts()?.isColor ?? false;
    const { system, title, file } = gameTitle(romMetadata!.name, emulator!.kind, isColor);
    const systemEl = document.getElementById("game-system")!;
    systemEl.textContent = system;
    systemEl.dataset.system = system;
    document.getElementById("game-name")!.textContent = title;
    document.getElementById("game-file")!.textContent = file;
}

/**
 * Centralized emulation button state update.
 * Computes enabled/disabled and label for Start, Pause, Reset, Stop
 * based on current emulation state, and applies the result to the DOM.
 */
function updateEmulationButtons() {
    // The game's state changed (paused, resumed, stopped), so a list showing it closes.
    closeOpenChoiceMenus();
    const states = computeButtonStates({
        romLoaded: romBytes !== null,
        running,
        paused: shownPaused(),
    });
    lastShownPaused = shownPaused();
    experimentalNote.draw({ experimental: emulator?.kind === "n64", playing: running && !shownPaused() });
    updatePlayTogetherAvailability();
    if (emulationControls) emulationControls.dataset.emulationState = states.lifecycle;
    startBtn.disabled = !states.startEnabled;
    startBtn.textContent = states.startLabel;
    // pauseBtn, stopBtn, resetBtn are module-level and non-null (checked at init)
    if (pauseBtn) {
        pauseBtn.disabled = !states.pauseEnabled;
        pauseBtn.textContent = states.pauseLabel;
        const hhPause = document.getElementById("hh-pause") as HTMLButtonElement | null;
        if (hhPause) {
            hhPause.disabled = !states.pauseEnabled;
            hhPause.textContent = states.pauseLabel;
            hhPause.dataset.icon = states.lifecycle === "paused" ? "play" : "pause";
        }
    }
    // On a phone the frame-rate chip says Paused while the game waits (the drawn sheet's top bar).
    if (fpsCounterEl && document.body.classList.contains("handheld") && running && shownPaused()) {
        fpsCounterEl.textContent = phoneFpsChip(0, true);
        fpsCounterEl.removeAttribute("data-tip");
        (fpsCounterEl as HTMLElement).style.display = "";
    }
    if (stopBtn) {
        stopBtn.disabled = !states.stopEnabled;
        stopBtn.textContent = states.stopLabel;
    }
    if (resetBtn) {
        resetBtn.disabled = !states.resetEnabled;
    }
    // The joiner's game has stopped for good once playing together ends: only Back to library is left.
    if (playEndedForJoiner()) {
        for (const button of [pauseBtn, resetBtn, document.getElementById("hh-pause")]) {
            if (button) (button as HTMLButtonElement).disabled = true;
        }
    }
    // The count before playing together cannot be skipped or interrupted.
    if (netplayCounting) {
        for (const button of [pauseBtn, stopBtn, resetBtn, document.getElementById("hh-pause")]) {
            if (button) (button as HTMLButtonElement).disabled = true;
        }
    }
    updateCgbColorButton();
    updatePaletteButton();
    updateGameTitle();
    updateDebuggerButton();
    updateView();
    updateZoomLevel();
    updateGbHardwareNote();
}

/**
 * Whether a GBA core starts past the BIOS intro. Only an integration test sets this flag, through
 * an init script, so it can check the screen filters without waiting out the intro (nr-20cu);
 * players always get the intro.
 */
function skipGbaBiosIntroForTests(): boolean {
    return (window as { __neserSkipGbaBiosIntro?: unknown }).__neserSkipGbaBiosIntro === true;
}

/** Create a fresh emulator instance and update kind-dependent UI. */
async function createEmulatorInstance(kind: ConsoleKind): Promise<void> {
    resetGamepadState();
    // A new console starts with the debugger closed; the old panel belonged to the old game.
    hideDebuggerPanel();
    nes = false;
    emulator = null;
    cpuDebugger = null;
    nesDebug = null;
    // The host frees the previous core to avoid leaking its linear memory.
    coreGeneration++;
    await host.request({
        type: "create",
        kind,
        options: {
            cgbColorCorrection: cgbColor.enabled(),
            originalGamesOnColor: gbHardware === "cgb",
            gbaColorCorrection,
            skipGbaBiosIntro: skipGbaBiosIntroForTests(),
            n64JoinHalves: readN64JoinHalves(browserStorage()),
        },
    });
    emulator = { kind };
    nes = kind === "nes";
    // A fresh controller holds nothing, so the pad's next state is sent whole.
    if (kind === "n64") lastN64GamepadState = emptyN64GamepadState();
    updateNesDisplayDimensions();
    resizeCanvasForCurrentDisplayMode();
    updateEmulatorKindUI();
}

/**
 * Show or hide emulator-specific UI elements depending on which emulator is active.
 * Called whenever the emulator kind changes.
 */
function updateEmulatorKindUI() {
    // The debugger panel is there for every console's games.
    if (debuggerPanel) {
        debuggerPanel.style.display = emulator ? "" : "none";
    }
    // Save and Load stay in the bar; where save states are not supported they say why, disabled.
    const saveStateNote = emulator?.kind === "gba" && !supportsWebSaveState("gba")
        ? "Save states are not available for Game Boy Advance games yet"
        : null;
    saveStateUnavailableReason = saveStateNote;
    updateSaveStateButtons();
    // Switch to a console-appropriate filter if the current one isn't valid
    const kind = emulator?.kind ?? "nes";
    const newFilter = filterOnConsoleSwitch(
        currentFilter,
        filterKeys,
        filters,
        kind,
        filterUntouched,
        lookByFilterFamily[CONSOLES[kind].filterFamily],
    );
    const rebuild = filterPipelineNeedsRebuild(
        currentFilter,
        newFilter,
        filters,
        { width: ntscPass1Width, height: ntscPass1Height },
        { width, height },
    );
    currentFilter = newFilter;
    filterSelection = selectionAt(newFilter);
    rememberShownLook();
    if (rebuild) {
        initWebGL();
    }
    filterToggleBtn.disabled = false;
    updateFilterToggleButtonLabel();
}

/**
 * Update display dimensions from the active emulator instance and reallocate the GL texture.
 * Must be called after `emulator` is created so the correct resolution is reflected.
 */
function updateNesDisplayDimensions() {
    const facts = host.facts();
    if (!emulator || !facts) return;
    width = facts.screenWidth;
    height = facts.screenHeight;
    NES_ASPECT_RATIO = width / height;
    // Reallocate the texture with the correct dimensions.
    if (nesTexture) {
        gl.bindTexture(gl.TEXTURE_2D, nesTexture);
        allocateFrameTextureStorage();
    }
}
let lastFrameTime = 0;
const fpsLogIntervalMs = 1000;
let fpsLastTime = 0;
let fpsFrames = 0;
let fpsWasmTimeAccMs = 0;
let fpsRenderTimeAccMs = 0;

// Web Audio API setup
let audioContext: AudioContext | null = null;
let nextAudioTime = 0;
const AUDIO_SAMPLE_RATE = 44100; // Target output sample rate for Web Audio (NES audio is downsampled to this rate)
const NES_APU_MAX = 1.177; // Conservative max output from NES APU mixer including expansion audio
const AUDIO_PROFILE_NAME = resolveAudioProfileName(new URLSearchParams(window.location.search).get("audio-profile"));
const AUDIO_PROFILE = AUDIO_PROFILES[AUDIO_PROFILE_NAME];
const AUDIO_TARGET_LATENCY = AUDIO_PROFILE.targetLatencySeconds; // seconds
const AUDIO_MAX_ADJUST = AUDIO_PROFILE.maxAdjust; // +/- playback rate bound
const AUDIO_LATENCY_GAIN = 0.1; // scale factor for latency correction
let audioMuted = false;
let masterGain: GainNode | null = null;
/** Playing together, the sound fades out wherever it runs dry and back in after (nr-ayk5.7); otherwise always full. */
let fadeGain: GainNode | null = null;
let audioFade: AudioFade | null = null;
let volumePercent = DEFAULT_VOLUME;
function createEmptyGamepadState(): GamepadButtonState {
    return {
        a: false,
        b: false,
        x: false,
        y: false,
        select: false,
        start: false,
        up: false,
        down: false,
        left: false,
        right: false,
        l: false,
        r: false
    };
}

let lastN64GamepadState = emptyN64GamepadState();
let lastGamepadState1 = createEmptyGamepadState();
let lastGamepadState2 = createEmptyGamepadState();

const SNES_LEGACY_BUTTON = {
    B: 0,
    Y: 1,
    SELECT: 2,
    START: 3,
    UP: 4,
    DOWN: 5,
    LEFT: 6,
    RIGHT: 7,
    A: 8,
    X: 9,
    L: 10,
    R: 11
} as const;

/** Takes the last error off the status line and out of the library. */
function clearStatus() {
    // A browser that cannot draw stays said: nothing the player picks changes it.
    if (browserCannotDraw) return;
    statusEl!.textContent = "";
    statusEl!.dataset.state = "";
    const libraryError = document.getElementById("library-error");
    if (libraryError) libraryError.hidden = true;
}

/**
 * Says what went wrong where the player is: by the file in the library, on the stopped picture,
 * or as a brief message over a running game.
 */
function setStatus(error: string) {
    if (error === BROWSER_CANNOT_DRAW) browserCannotDraw = true;
    const view = appMain.dataset.view === "game" ? "game" : "library";
    const place = errorPlace(view, error);
    if (place === "game") {
        showGameStopped(error);
    } else if (place === "library") {
        showLibraryAlert(document, libraryAlert(error, lastPickedName ?? romMetadata?.name ?? null));
    } else {
        toastOverlay.show(error);
    }
}

/**
 * Says that a console refused `fileName` for `reason` (nr-tszf): on the library's card, or as a
 * brief two-line message over a running game.
 */
function sayRefused(fileName: string, reason: string) {
    const alert = refusalAlert(reason, fileName);
    if (appMain.dataset.view === "game") toastOverlay.show(alert.text, undefined, alert.title);
    else showLibraryAlert(document, alert);
}

function showGameStopped(message: string) {
    gameCrashed = true;
    document.getElementById("game-error-text")!.textContent = message;
    document.getElementById("game-error")!.hidden = false;
    updateEmulationButtons();
    // The ways on are under the player's hand.
    (document.getElementById("game-error-reset") as HTMLButtonElement).focus();
}

function clearGameStopped() {
    gameCrashed = false;
    const overlay = document.getElementById("game-error");
    if (overlay) overlay.hidden = true;
    // Without a stopped game the library may be the view again, where a failure is then said.
    updateView();
}

/** The library alert goes when the player leaves the library, so it never greets them later. */
function hideLibraryError() {
    const libraryError = document.getElementById("library-error");
    if (libraryError) libraryError.hidden = true;
}

/** Takes `bytes` as the game to start; `received` is the network game's package when it came from the host. */
async function applyRomBytes(bytes: Uint8Array, name: string, received: GamePackage | null = null) {
    receivedGame = received;
    romBytes = bytes;
    savePreviewKey = null;
    romMetadata = {
        name,
        size: romBytes.length,
        bytes: romBytes
    };
    clearStatus();
    await refreshSaveStateController();
    updateEmulationButtons();
}

/**
 * Puts the game's kept cartridge save back before it runs, then keeps what it writes (nr-yjxh.4):
 * only a Nintendo 64 game, from a file of this browser's. Nothing is shown about it.
 */
async function keepN64CartridgeSave() {
    cartridgeSave = null;
    if (host.facts()?.kind !== "n64" || !romMetadata || receivedGame) return;
    const generation = coreGeneration;
    try {
        const romKey = await createRomSaveKey({ name: romMetadata.name, size: romMetadata.size, bytes: romMetadata.bytes });
        // The host holds whichever core was made last: a core made meanwhile is another game's, so
        // this game's kept save is not put back into it (it is refused as one that does not fit).
        const cartridge = hostCartridgeSave(host);
        const core = {
            ...cartridge,
            restore_cartridge_save: (bytes: Uint8Array) =>
                generation === coreGeneration ? cartridge.restore_cartridge_save(bytes) : Promise.reject(new Error("another game is running")),
        };
        const keeper = await keepCartridgeSave({ core, openDb: () => openSaveStateDb(), key: cartridgeSaveKey(romKey) });
        // Nor is that game's save polled and kept under this game's key.
        if (generation === coreGeneration) cartridgeSave = { generation, keeper };
    } catch (error) {
        // The game plays on; its save lasts this visit only.
        console.warn("The browser keeps no cartridge save this visit", error);
    }
}

async function refreshSaveStateController() {
    let saveStateRuntime: SaveStateRuntime | null = null;
    const kind = host.facts()?.kind;
    if (kind && kind !== "gba" && supportsWebSaveState(kind)) {
        saveStateRuntime = hostSaveState(host);
    }
    if (!saveStateRuntime || !romMetadata || receivedGame) {
        saveStateController = null;
        saveSlot = "empty";
        updateSaveStateButtons();
        return;
    }
    try {
        saveStateController = await createSaveStateContext({
            runtime: saveStateRuntime,
            romMetadata,
            openDb: openSaveStateDb,
            createRomSaveKey,
            createSaveStateController,
            saveStateFn: saveState,
            loadStateFn: loadState,
            setStatus,
            // News that is not an error is a brief note, and takes the last error with it.
            announce: (message) => {
                clearStatus();
                toastOverlay.show(message);
            }
        });
        if (saveStateController) {
            const db = await openSaveStateDb();
            const key = await createRomSaveKey({
                name: romMetadata.name,
                size: romMetadata.size,
                bytes: romMetadata.bytes
            });
            savePreviewKey = key;
            saveSlot = (await hasState(db, key)) ? "saved" : "empty";
        } else {
            saveSlot = "empty";
        }
    } catch (error) {
        console.error("Failed to initialize save state", error);
        saveStateController = null;
        saveSlot = "empty";
        setStatus("Failed to initialize save state");
    }
    updateSaveStateButtons();
    void refreshLoadPreview();
}

/** firmwareBeforeLeaving holds a question: from the pick, before its dialog has opened. */
let askingFirmware = false;

/**
 * Asks for a DSP game's firmware while the game under way still is there (nr-if7p): that game
 * waits, paused, and Cancel puts the player back in it, out of the library too, as it was.
 * `undefined` leaves any asking to start(): no game is under way, or `bytes` needs no firmware.
 * `null` means the pick is dropped.
 */
async function firmwareBeforeLeaving(bytes: Uint8Array, name: string): Promise<Uint8Array | null | undefined> {
    if (!running || !emulator || webRomConsoleKindForName(name) !== "snes") return undefined;
    const chip = chipByKey(snes_rom_dsp_chip(bytes) ?? "");
    if (!chip) return undefined;
    // The question is already being asked; another game chosen meanwhile is not opened.
    if (askingFirmware) return null;
    if (refusedWhilePlaying() || netplayCounting || joinStarting) return null;
    const resume = !shownPaused();
    if (resume) pauseResume();
    askingFirmware = true;
    const firmware = await obtainFirmwareForChip(chip).finally(() => (askingFirmware = false));
    // Playing together that began meanwhile holds its own pause.
    if (resume && !play && running && paused) pauseResume();
    if (!firmware) {
        // The same file can be chosen again later.
        romInput.value = "";
        if (libraryOverGame) backToGame();
        else canvas.focus();
        toastOverlay.show(notStartedMessage(chip, romDisplayName(name)));
    }
    return firmware;
}

/** Loads a game file the player chose or dropped, and starts it. */
async function loadRomFile(file: File) {
    // Before anything is given up for the new file (a sending host, a recording): a file that
    // will not load costs the player nothing (nr-h9m3).
    const bytes = new Uint8Array(await file.arrayBuffer());
    // The picked name is set first: the error names the file that failed, not the game running.
    const previousPick = lastPickedName;
    lastPickedName = file.name;
    // The running game's picture is taken now: trying the file builds a console of its own, which
    // can grow the memory the last frame is read from and leave nothing to take (nr-42hg).
    captureRecentThumbnail();
    if (await refusesToLoad(bytes, file.name)) return;
    const firmware = await firmwareBeforeLeaving(bytes, file.name);
    if (firmware === null || !mayLeaveGameForNetplay() || !(await mayLeaveRecording(file.name))) {
        lastPickedName = previousPick;
        return;
    }
    requestPointerLockFromUserGesture();
    // A file that is no game never becomes the current one: "Last game" keeps naming what it did
    // (nr-j3e0). A table that fails to load is left for start() to report.
    const isGame = await ensureRomExtensionTable().then(
        () => webRomConsoleKindForName(file.name) !== null,
        () => true
    );
    if (!isGame) {
        refuseFile(file.name);
        return;
    }
    // Only now, with the new game in hand, is the one under the library left behind.
    romFromFile = true;
    leaveLibraryForNewGame();
    await handleRomSelection({
        bytes,
        name: file.name,
        running,
        stop,
        applyRomBytes,
        start: () => start(null, firmware),
        focusCanvas: () => canvas.focus()
    });
}

/**
 * Whether a game under way must be kept because `bytes` will not load (nr-h9m3): the file is
 * tried on a console of its own, thrown away after, so the running one is not touched. The error
 * is shown and nothing else changes. A game chosen with none under way, and a DSP game whose
 * firmware the console is given first, are left to start() as before.
 */
async function refusesToLoad(bytes: Uint8Array, name: string): Promise<boolean> {
    if (!running || !emulator) return false;
    const kind = webRomConsoleKindForName(name);
    if (!kind) return false;
    let err: unknown;
    try {
        if (kind === "snes" && snes_rom_dsp_chip(bytes)) return false;
        // The host tries it on a core of its own and frees that one after.
        ({ error: err } = await host.request({ type: "tryLoad", kind, rom: bytes, name }));
    } catch (thrown: unknown) {
        err = thrown;
    }
    if (err === null) return false;
    // A core refuses a file with its reason as a string; anything else is a fault of ours.
    if (typeof err === "string") sayRefused(name, err);
    else setStatus(`Failed to load ROM: ${err}`);
    return true;
}

/** Says in the library that `name` is no game NESER knows; a game under way is left, as for any pick. */
function refuseFile(name: string) {
    leaveLibraryForNewGame();
    if (running) stop();
    setStatus(unsupportedFileMessage(webRomExtensionForName(name), supportedRomExtensions()));
    updateEmulationButtons();
}

/** Plays a game from the library's "Continue playing" row again, from the bytes kept for it. */
async function loadRecentGame(game: RecentGame) {
    const bytes = await recentGames.bytesOf(game.name).catch(() => null);
    const firmware = bytes ? await firmwareBeforeLeaving(bytes, game.name) : undefined;
    if (firmware === null || !mayLeaveGameForNetplay()) return;
    if (!(await mayLeaveRecording(game.name))) return;
    lastPickedName = game.name;
    requestPointerLockFromUserGesture();
    if (!bytes) {
        setStatus("Failed to load ROM: this game is no longer kept in this browser");
        void refreshRecentGames();
        return;
    }
    romInput.value = "";
    romFromFile = game.fromFile;
    leaveLibraryForNewGame();
    await handleRomSelection({
        bytes,
        name: game.name,
        running,
        stop,
        applyRomBytes,
        start: () => start(null, firmware),
        focusCanvas: () => canvas.focus()
    });
}

/** Loads one of the bundled test ROMs, by its URL and its path (which names it), and starts it. */
async function loadBundledRom(url: string, name: string) {
    if (!mayLeaveGameForNetplay()) return;
    if (!(await mayLeaveRecording(name))) return;
    lastPickedName = name;
    requestPointerLockFromUserGesture();
    try {
        const response = await fetch(url);
        if (!response.ok) {
            throw new Error(`HTTP ${response.status}`);
        }
        const bytes = new Uint8Array(await response.arrayBuffer());
        // Only now, with the new game in hand, is the one under the library left behind.
        romInput.value = "";
        romFromFile = false;
        leaveLibraryForNewGame();
        await handleRomSelection({
            bytes,
            name,
            running,
            stop,
            applyRomBytes,
            start,
            focusCanvas: () => canvas.focus()
        });
    } catch (error) {
        console.error("Failed to load bundled ROM", error);
        setStatus("Failed to load bundled ROM");
    }
}

romInput.addEventListener("change", async () => {
    const file = romInput.files?.[0];
    if (file) await loadRomFile(file);
});

function clearCanvas() {
    gl.clearColor(0.0, 0.0, 0.0, 1.0);
    gl.clear(gl.COLOR_BUFFER_BIT);
}

async function initAudioContext(): Promise<void> {
    if (!audioContext) {
        // Create AudioContext on first user interaction (required by browsers)
        audioContext = new (window.AudioContext || (window as any).webkitAudioContext)({
            sampleRate: AUDIO_SAMPLE_RATE
        });
        nextAudioTime = audioContext.currentTime;
        // Every sample buffer plays through one gain stage: the volume slider's.
        masterGain = audioContext.createGain();
        masterGain.gain.value = volumeToGain(volumePercent);
        masterGain.connect(audioContext.destination);
        fadeGain = audioContext.createGain();
        fadeGain.connect(masterGain);
        audioFade = createAudioFade(fadeGain.gain, fadeSecondsFor(AUDIO_TARGET_LATENCY));
        console.log(`Audio initialized: ${audioContext.sampleRate} Hz`);
    }
}

async function configureActiveEmulatorAudioSampleRate() {
    if (!emulator || !audioContext) {
        return;
    }
    const configured = await host.request({ type: "setAudioSampleRate", rate: audioContext.sampleRate });
    if (!configured) {
        console.warn("Unable to configure emulator audio sample rate");
    }
}

function playAudioSamples(samples: Float32Array, channels = 1) {
    if (!audioContext || audioMuted || samples.length === 0) return;

    const channelCount = channels === 2 ? 2 : 1;
    const frameCount = channelCount === 2 ? Math.floor(samples.length / 2) : samples.length;
    if (frameCount === 0) return;

    // Create an audio buffer for the samples
    const buffer = audioContext.createBuffer(channelCount, frameCount, audioContext.sampleRate);
    const channelData = buffer.getChannelData(0);

    // Normalize and copy samples to the buffer
    if (channelCount === 2) {
        const rightChannelData = buffer.getChannelData(1);
        for (let i = 0; i < frameCount; i++) {
            channelData[i] = normalizeGbaSample(samples[i * 2]);
            rightChannelData[i] = normalizeGbaSample(samples[i * 2 + 1]);
        }
    } else {
        // NES APU output (0.0 to ~1.177) stays unipolar in 0.0 to 1.0; the other cores are bipolar in [-1.0, 1.0].
        const normalize = monoSampleNormalizer(emulator?.kind ?? "nes", NES_APU_MAX);
        for (let i = 0; i < frameCount; i++) {
            channelData[i] = normalize(samples[i]);
        }
    }

    // Create a buffer source and schedule it
    const source = audioContext.createBufferSource();
    source.buffer = buffer;
    source.connect(fadeGain ?? masterGain ?? audioContext.destination);

    // Schedule playback at the next available time
    // Ensure smooth continuous playback by scheduling samples back-to-back
    const now = audioContext.currentTime;
    if (nextAudioTime < now) {
        // Playing together, sound that ran dry starts again with the lead it always has, so it
        // stays as far behind the picture as ever and the chunks after it carry on without a dip.
        nextAudioTime = play ? now + AUDIO_TARGET_LATENCY : now;
    }
    // Cap how far ahead of real-time we schedule audio to avoid unbounded latency
    const MAX_AUDIO_LOOKAHEAD = 0.5; // seconds
    if (nextAudioTime - now > MAX_AUDIO_LOOKAHEAD) {
        nextAudioTime = now + MAX_AUDIO_LOOKAHEAD;
    }
    const latencySeconds = Math.max(0, nextAudioTime - now);
    const corrected = computePlaybackRate({
        latencySeconds,
        targetLatencySeconds: AUDIO_TARGET_LATENCY,
        maxAdjust: AUDIO_MAX_ADJUST,
        gain: AUDIO_LATENCY_GAIN
    });
    // Both games running slower together, the sound keeps its pitch: never slowed to fill the gaps.
    const playbackRate = play?.view().speed != null ? Math.max(1, corrected) : corrected;
    source.playbackRate.value = playbackRate;
    source.start(nextAudioTime);
    const start = nextAudioTime;
    nextAudioTime += buffer.duration / playbackRate;
    if (play) audioFade?.chunk(now, start, nextAudioTime);
}

/**
 * Starts the chosen game; `run` arms a recording or a replay from power-on (nr-5qo5).
 * `chosenFirmware` is what the player already gave for it: a browser that could not store it
 * must not ask twice.
 */
async function start(run: RunRequest | null = null, chosenFirmware?: Uint8Array): Promise<boolean> {
    // Prevent concurrent starts by disabling the button immediately.
    if (startBtn!.disabled) {
        return true;
    }
    startBtn!.disabled = true;
    if (!romBytes) {
        setStatus("Please choose a ROM first");
        updateEmulationButtons();
        return true;
    }
    const romName = romMetadata?.name ?? "selected-rom.nes";
    // A ROM chosen before the wasm module has loaded waits for its extension table.
    try {
        await ensureRomExtensionTable();
    } catch (err: unknown) {
        setStatus(`Failed to load ROM: ${err}`);
        updateEmulationButtons();
        return true;
    }
    const consoleKind = webRomConsoleKindForName(romName);

    // Reject unsupported file types before any emulator work.
    if (!consoleKind) {
        const ext = webRomExtensionForName(romName);
        setStatus(unsupportedFileMessage(ext, supportedRomExtensions()));
        updateEmulationButtons();
        return true;
    }

    clearStatus();
    let loading = false;
    try {
        if (!emulator) {
            await ensureWasmInitialized();

            // Initialize WebGL shaders before creating the emulator instance
            if (!initWebGL()) {
                throw new Error("Failed to initialize WebGL");
            }
        }

        if (shouldCreateFreshEmulatorForRomStart(emulator?.kind ?? null, consoleKind)) {
            await createEmulatorInstance(consoleKind);
        }

        // ── A recording starts before the game is loaded, so its first frame is power-on ──
        const hasCore = host.facts() !== null;
        if (hasCore) await host.request({ type: run?.mode === "record" ? "startRecording" : "clearRun" });

        // A DSP game needs the player's firmware for its chip before it can load.
        const firmwareChip = consoleKind === "snes" ? chipByKey(snes_rom_dsp_chip(romBytes) ?? "") : undefined;
        currentFirmware = null;
        // The firmware goes to the core with the game, just before it loads.
        let loadFirmware: { chip: string; image: Uint8Array } | null = null;
        if (firmwareChip) {
            // A game from the host of a network game brings its firmware; it is not stored here.
            const firmware = receivedGame ? (receivedGame.firmware?.image ?? null) : (chosenFirmware ?? (await obtainFirmwareForChip(firmwareChip)));
            if (!firmware) {
                const game = romDisplayName(romName);
                // As drawn: a brief note, and the game goes back to the library.
                toastOverlay.show(notStartedMessage(firmwareChip, game));
                updateEmulationButtons();
                libraryChooseBtn.focus();
                return false;
            }
            loadFirmware = { chip: firmwareChip.key, image: firmware };
            currentFirmware = loadFirmware;
        }

        const wasCaptured = superScopeSession.captured() || snesMouseSession.captured();
        loading = true;
        const loaded = await host.request({ type: "load", rom: romBytes, name: romName, firmware: loadFirmware });
        if (loaded.error !== null) {
            // The notes the core made while refusing are shown, as before.
            showToasts(loaded.toasts);
            throw loaded.error;
        }
        loading = false;
        loadedGame = receivedGame ? null : { bytes: romBytes, metadata: romMetadata };
        attachCpuDebugger(romName);
        gbaPipeline.restartHistory();
        filterUntouched = false;
        superScopeSession = createSuperScopeSession();
        snesMouseSession = createSnesMouseSession();
        if (
            consoleKind === "snes" &&
            (clickCaptureSession() !== null || wasCaptured) &&
            document.pointerLockElement === canvas
        ) {
            // Choosing the game asked for the lock; a scope or SNES Mouse is captured only by
            // a click. A game that replaces a captured one lets go of the mouse too.
            document.exitPointerLock?.();
        }
        await startGbPalette();
        updatePaletteButton();
        showToasts(loaded.toasts);

        // ── A replay is armed after loading; the core restores its checkpoint when it starts at one ──
        if (hasCore && run?.mode === "replay") {
            try {
                await host.request({ type: "loadReplay", bytes: run.bytes, checkpoint: run.checkpoint, keep: run.keep });
                // A Game Boy run plays on the console it was recorded on, which may not be the one
                // the game just loaded on: the filter's palette and the buttons follow it.
                refreshAfterGbConsoleChange();
            } catch (autorunErr) {
                // A checkpoint's state the core cannot restore: the run is not one NESER can play.
                console.error("Failed to load autorun for playback:", autorunErr);
                toastOverlay.show("Couldn’t read this file. Choose a run saved by NESER.");
                await host.request({ type: "clearRun" });
            }
        }

        // Read again: arming a replay may have moved a Game Boy game to the console it was recorded on.
        frameLimiter.setTargetFps((await host.request({ type: "facts" }))!.frameRateHz);
        // Initialize audio context on user interaction (browser requirement)
        await initAudioContext();
        await configureActiveEmulatorAudioSampleRate();
        await host.request({ type: "setMuted", muted: audioMuted });
        await refreshSaveStateController();
        await keepN64CartridgeSave();

        // Update pointer visibility and Zapper overlay after ROM is loaded
        updateMouseCursorState();
    } catch (err: unknown) {
        const noWebGl = err instanceof Error && err.message.includes("WebGL");
        if (loading && typeof err === "string") sayRefused(romName, err);
        else setStatus(noWebGl ? BROWSER_CANNOT_DRAW : `Failed to load ROM: ${err}`);
        // The file that failed is not the last game: the library keeps naming the one that loaded.
        // A network game's own failure is the join flow's to handle, as before.
        if (!receivedGame) {
            romBytes = loadedGame?.bytes ?? null;
            romMetadata = loadedGame?.metadata ?? null;
            void refreshSaveStateController();
        }
        updateEmulationButtons();
        // Only reset emulator if wasm/webgl initialization failed
        // Don't reset on simple ROM load errors so we can retry
        if (err instanceof Error && err.message.includes("WebGL")) {
            void host.request({ type: "drop" });
            emulator = null;
            nes = false;
            webglInitialized = false;
        }
        return true;
    }
    running = true;
    paused = false;
    experimentalNote.gameStarted();
    if (isTouchDevice()) document.body.classList.add("touch-running");
    if (isHandheldDevice()) updateHandheldCanvasSize();
    updateAutorunControls();
    updateEmulationButtons();
    updateSaveStateButtons();
    rememberRecentGame();
    scheduleFrameLoop();
    return true;
}

let frameLoopScheduled = false;
/**
 * Asks for the next frame unless the loop already has one coming. A pause and a resume inside one
 * frame (Settings, Help, the pause button) found the loop's request still pending; asking again
 * started a second loop, and each extra one emulated and drew a whole frame more per frame
 * (nr-oi18).
 */
function scheduleFrameLoop() {
    if (frameLoopScheduled) return;
    frameLoopScheduled = true;
    requestAnimationFrame((timestamp) => {
        frameLoopScheduled = false;
        step(timestamp);
    });
}

function resumeFrameLoop() {
    lastFrameTime = 0;
    frameLimiter.reset();
    scheduleFrameLoop();
}

/**
 * What the game controls show (nr-4k3v): one pause, whether the game's own flag or the open
 * debugger holds the game.
 */
function shownPaused(): boolean {
    return controlsPaused(paused, debuggerPanelShown(), debuggerHeld());
}

/** What the controls last drew, so a stop the game reaches by itself turns them to Resume once. */
let lastShownPaused = false;
function syncPauseDisplay() {
    if (shownPaused() !== lastShownPaused) updateEmulationButtons();
}

/**
 * The game controls' Pause, Resume and Space (nr-4k3v): with the debugger panel open they are
 * F5's Pause and Continue, so there is one pause; otherwise they toggle the game's own.
 */
function barPauseResume() {
    if (!play && running && debuggedCore()) {
        const action = barPauseAction(debuggerPanelShown(), debuggerHeld());
        if (action === "continue") return debuggerContinue();
        if (action === "pause") return debuggerPause();
    }
    pauseResume();
}

/** The game's own pause is let go: the debugger took it over, and Continue or closing runs the game. */
function releaseBarPause() {
    if (!paused) return;
    paused = false;
    updateAutorunControls();
    updateEmulationButtons();
}

/** The game's own pause, toggled; the windows that pause the game use it to put it back as found. */
function pauseResume() {
    // Playing together, Pause pauses both games and Resume resumes both; once it has ended, the
    // host's Resume plays on alone.
    if (play) {
        if (playing()) play.pause();
        else if (playRole === "host") playAlone();
        return;
    }
    if (!emulator || !running || netplayCounting) return;
    paused = !paused;
    if (!paused) {
        resumeFrameLoop();
    } else {
        clearStatus();
    }
    updateAutorunControls();
    updateEmulationButtons();
}

let debuggerHexdumpError = "";
let debuggerWatchAddError = "";
let debuggerWatchRowErrors = new Map();

function buildDisasmHtml(disasmJson: string) {
    try {
        const lines = JSON.parse(disasmJson);
        return renderDisasmLines(lines);
    } catch (_) { /* disasm not available yet */ }
    return "";
}

function formatStatusFlags(p: number) {
    const flag = (bit: number, ch: string) => (p & (1 << bit)) ? ch : "-";
    return flag(7,"N") + flag(6,"V") + flag(5,"U") + flag(4,"B") +
           flag(3,"D") + flag(2,"I") + flag(1,"Z") + flag(0,"C");
}

function buildRegsHtml(snap: Record<string, any>) {
    const h2 = (n: number) => n.toString(16).toUpperCase().padStart(2, "0");
    const h4 = (n: number) => n.toString(16).toUpperCase().padStart(4, "0");
    const intStr = snap.interrupt === null ? "-" :
                   snap.interrupt === "nmi" ? "NMI" : "IRQ";
    const lines = [
        `PC: ${h4(snap.pc)}  SP: ${h2(snap.sp)}`,
        `A:  ${h2(snap.a)}  X:  ${h2(snap.x)}  Y:  ${h2(snap.y)}`,
        `P:  ${h2(snap.p)}  ${formatStatusFlags(snap.p)}`,
        `INT: ${intStr}`,
        `VEC NMI:${h4(snap.nmi_vector)} RST:${h4(snap.reset_vector)} IRQ:${h4(snap.irq_vector)}`,
        `CYC: ${snap.cycles}`,
        `Frame:${snap.frame_count}  Scanline:${snap.scanline}  Pixel:${snap.pixel}`,
    ];
    return lines.map((l: string) => {
        const esc = l.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
        return `<span>${esc}</span>`;
    }).join("\n");
}

function formatHexdumpLines(baseAddr: number, bytes: number[]) {
    const lines = [];
    const safeBytes = Array.isArray(bytes) ? bytes : [];
    for (let row = 0; row < Math.ceil(safeBytes.length / 16); row++) {
        const addr = (baseAddr + row * 16) & 0xFFFF;
        const chunk = safeBytes.slice(row * 16, row * 16 + 16);
        const hexParts = [];
        for (let column = 0; column < 16; column++) {
            const value = chunk[column];
            hexParts.push(value === undefined ? "  " : value.toString(16).toUpperCase().padStart(2, "0"));
        }
        const ascii = chunk
            .map((value: number) => (value >= 0x20 && value <= 0x7E ? String.fromCharCode(value) : "."))
            .join("");
        lines.push(`${addr.toString(16).toUpperCase().padStart(4, "0")}: ${hexParts.join(" ")} |${ascii}|`);
    }
    return lines;
}

function buildHexdumpHtml(snap: Record<string, any>) {
    const base = Number.isInteger(snap.prg_hexdump_base) ? snap.prg_hexdump_base : 0;
    const lines = formatHexdumpLines(base, snap.prg_hexdump_bytes);
    const escLine = (line: string) => line.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    const linesHtml = lines.map((line) => `<span>${escLine(line)}</span>`).join("\n");
    const baseHex = base.toString(16).toUpperCase().padStart(4, "0");
    const errorHtml = debuggerHexdumpError
        ? `<span class="debugger-hexdump-error">${escLine(debuggerHexdumpError)}</span>`
        : "";
    return (
        `<div class="debugger-hexdump-controls">` +
        `<button class="dbg-btn" id="dbg-hexdump-prev">-16</button>` +
        `<button class="dbg-btn" id="dbg-hexdump-next">+16</button>` +
        `<input class="dbg-hexdump-input" id="dbg-hexdump-base" value="${baseHex}" />` +
        `<button class="dbg-btn" id="dbg-hexdump-go">Go</button>` +
        `</div>` +
        `${errorHtml}` +
        `<span class="debugger-hexdump-title">PRG-ROM hexdump @ ${baseHex}</span>` +
        `<span class="debugger-hexdump-block">${linesHtml}</span>`
    );
}

function buildWatchHtml(snap: Record<string, any>) {
    const watchValues = Array.isArray(snap.watch_values) ? snap.watch_values : [];
    const esc = (value: unknown) => String(value)
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;");

    const rows = watchValues.map((entry: Record<string, any>, index: number) => {
        const address = Number(entry?.address) & 0xFFFF;
        const value = Number(entry?.value) & 0xFF;
        const text = esc(formatWatchEntry(address, value));
        const addrHex = address.toString(16).toUpperCase().padStart(4, "0");
        const rowError = debuggerWatchRowErrors.get(index);
        const rowErrorHtml = rowError
            ? `<span class="debugger-watch-error">${esc(rowError)}</span>`
            : "";
        return (
            `<div class="debugger-watch-row">` +
            `<input class="dbg-watch-input" id="dbg-watch-addr-${index}" value="${addrHex}" />` +
            `<span class="debugger-watch-value">${text}</span>` +
            `<button class="dbg-btn" id="dbg-watch-rm-${index}">X</button>` +
            `</div>` +
            rowErrorHtml
        );
    }).join("");

    const addErrorHtml = debuggerWatchAddError
        ? `<span class="debugger-watch-error">${esc(debuggerWatchAddError)}</span>`
        : "";

    return (
        `<span class="debugger-watch-title">Memory Watch</span>` +
        `<div class="debugger-watch-controls">` +
        `<input class="dbg-watch-input" id="dbg-watch-add-input" placeholder="addr (hex)" />` +
        `<button class="dbg-btn" id="dbg-watch-add">Add</button>` +
        `</div>` +
        addErrorHtml +
        `<div class="debugger-watch-block">${rows}</div>`
    );
}

function buildTraceHtml(snap: Record<string, any>) {
    const traceLines = Array.isArray(snap.recent_trace) ? snap.recent_trace : [];
    const esc = (value: unknown) => String(value)
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;");

    const rows = traceLines.map((entry: Record<string, any>) => {
        const addr = (Number(entry?.addr) & 0xFFFF).toString(16).toUpperCase().padStart(4, "0");
        const bytes = Array.isArray(entry?.bytes)
            ? entry.bytes.map((value) => (Number(value) & 0xFF).toString(16).toUpperCase().padStart(2, "0")).join(" ")
            : "";
        const text = typeof entry?.text === "string" ? entry.text : "";
        return `<span class="debugger-trace-row">${esc(`${addr}: ${bytes.padEnd(8, " ")} ${text}`)}</span>`;
    }).join("");

    return (
        `<span class="debugger-trace-title">Trace (recent 32)</span>` +
        `<div class="debugger-trace-block">${rows}</div>`
    );
}

const PPU_PATTERN_CANVAS_ID = "dbg-ppu-pattern";
const PPU_NAMETABLES_CANVAS_ID = "dbg-ppu-nametables";
const PPU_SECTION_ID = "dbg-ppu-section";
const PPU_PATTERN_WIDTH = 256;
const PPU_PATTERN_HEIGHT = 128;
const PPU_NAMETABLES_WIDTH = 512;
const PPU_NAMETABLES_HEIGHT = 480;
const PPU_NAMETABLES_DISPLAY_WIDTH = computeNtscDisplayWidth(PPU_NAMETABLES_WIDTH);
const PPU_VIEWPORT_STROKE_STYLE = "rgba(255, 255, 0, 1)";
const PPU_VIEWPORT_LINE_WIDTH = 2;
let debuggerPpuViewerScrollTop = 0;

function drawRgbaToCanvas(canvasId: string, rgbaBytes: Uint8Array | null, width: number, height: number, displayWidth = width) {
    const canvasEl = document.getElementById(canvasId);
    if (!(canvasEl instanceof HTMLCanvasElement)) {
        return;
    }
    const context = canvasEl.getContext("2d");
    if (!context) {
        return;
    }

    canvasEl.width = displayWidth;
    canvasEl.height = height;
    const expectedLength = width * height * 4;
    if (!rgbaBytes || rgbaBytes.length !== expectedLength) {
        context.clearRect(0, 0, displayWidth, height);
        return;
    }

    if (displayWidth === width) {
        const imageData = context.createImageData(width, height);
        imageData.data.set(rgbaBytes);
        context.putImageData(imageData, 0, 0);
        return;
    }

    const sourceCanvas = document.createElement("canvas");
    sourceCanvas.width = width;
    sourceCanvas.height = height;
    const sourceContext = sourceCanvas.getContext("2d");
    if (!sourceContext) {
        return;
    }

    const imageData = sourceContext.createImageData(width, height);
    imageData.data.set(rgbaBytes);
    sourceContext.putImageData(imageData, 0, 0);

    context.imageSmoothingEnabled = false;
    context.clearRect(0, 0, displayWidth, height);
    context.drawImage(sourceCanvas, 0, 0, displayWidth, height);
}

/** The open NES PPU viewer's pictures and scroll, asked of the core before the panel is drawn. */
type NesPpuViewerPictures = { patterns: Uint8Array; nametables: Uint8Array; scrollJson: string };

async function readNesPpuViewerPictures(core: NesDebuggerCore): Promise<NesPpuViewerPictures | null> {
    try {
        return {
            patterns: await core.debugger_ppu_pattern_tables_rgba(),
            nametables: await core.debugger_ppu_nametables_rgba(),
            scrollJson: await core.debugger_ppu_scroll_json(),
        };
    } catch (_) {
        // PPU viewer data is best-effort while emulator/debugger initializes.
        return null;
    }
}

function renderPpuViewerCanvases(pictures: NesPpuViewerPictures | null) {
    if (!pictures) {
        return;
    }

    try {
        drawRgbaToCanvas(
            PPU_PATTERN_CANVAS_ID,
            pictures.patterns,
            PPU_PATTERN_WIDTH,
            PPU_PATTERN_HEIGHT
        );
        drawRgbaToCanvas(
            PPU_NAMETABLES_CANVAS_ID,
            pictures.nametables,
            PPU_NAMETABLES_WIDTH,
            PPU_NAMETABLES_HEIGHT,
            PPU_NAMETABLES_DISPLAY_WIDTH
        );
        drawPpuViewportRectangles(pictures.scrollJson);
    } catch (_) {
        // PPU viewer data is best-effort while emulator/debugger initializes.
    }
}

function drawPpuViewportRectangles(scrollJson: string) {
    const canvasEl = document.getElementById(PPU_NAMETABLES_CANVAS_ID);
    if (!(canvasEl instanceof HTMLCanvasElement)) {
        return;
    }
    const context = canvasEl.getContext("2d");
    if (!context) {
        return;
    }

    const scroll = JSON.parse(scrollJson);
    const scrollX = Number.isInteger(scroll.scroll_x) ? scroll.scroll_x : 0;
    const scrollY = Number.isInteger(scroll.scroll_y) ? scroll.scroll_y : 0;

    const scaleX = canvasEl.width / PPU_NAMETABLES_WIDTH;
    const scaleY = canvasEl.height / PPU_NAMETABLES_HEIGHT;
    const rects = computeScrollViewportRects(scrollX, scrollY);

    context.save();
    context.strokeStyle = PPU_VIEWPORT_STROKE_STYLE;
    context.lineWidth = PPU_VIEWPORT_LINE_WIDTH;
    for (const rect of rects) {
        context.strokeRect(
            rect.x * scaleX,
            rect.y * scaleY,
            rect.width * scaleX,
            rect.height * scaleY
        );
    }
    context.restore();
}

function buildPpuViewerHtml(isVisible: boolean) {
    if (!isVisible) {
        return "";
    }
    return (
        `<div class="debugger-ppu-overlay">` +
        `<span class="debugger-ppu-title">PPU Viewer</span>` +
        `<div class="debugger-ppu-section" id="${PPU_SECTION_ID}">` +
        `<span class="debugger-ppu-label">Pattern tables</span>` +
        `<canvas id="${PPU_PATTERN_CANVAS_ID}" class="debugger-ppu-canvas"></canvas>` +
        `<span class="debugger-ppu-label">Nametables</span>` +
        `<canvas id="${PPU_NAMETABLES_CANVAS_ID}" class="debugger-ppu-canvas debugger-ppu-canvas-large"></canvas>` +
        `</div>` +
        `</div>`
    );
}

function syncPpuViewerScrollState() {
    const section = document.getElementById(PPU_SECTION_ID);
    if (!(section instanceof HTMLElement)) {
        return;
    }

    debuggerPpuViewerScrollTop = sanitizeScrollTop(debuggerPpuViewerScrollTop);
    section.scrollTop = clampScrollTop(debuggerPpuViewerScrollTop, {
        scrollHeight: section.scrollHeight,
        clientHeight: section.clientHeight,
    });

    section.addEventListener("scroll", () => {
        debuggerPpuViewerScrollTop = sanitizeScrollTop(section.scrollTop);
    });
}

/**
 * Redraws the docked panel; `opening` when it was hidden until now, so the hexdump rows start at the
 * left. The NES and Game Boy panels are drawn afresh, so focus on the Continue/Pause button or the ×
 * is given back after (the GBA and SNES views keep their own focus).
 */
async function updateDebuggerPanel(opening = false, reveal?: () => void) {
    const view = cpuDebugger?.view;
    if (!view) return;
    const focused = document.activeElement?.id;
    const kept = focused === "dbg-continue" || focused === DEBUGGER_CLOSE_ID ? focused : null;
    await view.render(opening, reveal);
    if (kept) document.getElementById(kept)?.focus();
}

/** The NES panel's view: drawn by this page, with nothing kept in the browser or between openings. */
const nesDebuggerView: CpuPanelView = {
    render: (opening = false, reveal) => drawNesDebuggerPanel(opening, reveal),
    opened() {},
    async closed() {},
    async restore() {},
};

async function drawNesDebuggerPanel(opening: boolean, reveal?: () => void) {
    const core = nesDebug;
    if (!core || !debuggerPanel) return;
    let snap;
    let disasmJson = "";
    try {
        snap = JSON.parse(await core.debugger_snapshot_json());
    } catch (_) {
        return;
    }
    try {
        disasmJson = await core.debugger_disasm_json();
    } catch (_) { /* disasm not available yet */ }
    const ppuViewerVisible = host.facts()?.debugger.ppuViewerOpen ?? false;
    const ppuViewerPictures = ppuViewerVisible ? await readNesPpuViewerPictures(core) : null;
    // Everything is in hand, unless the game went while the core answered: from here the panel is
    // drawn in one go.
    if (core !== nesDebug) return;

    const disasmHtml = buildDisasmHtml(disasmJson);
    const traceHtml = buildTraceHtml(snap);
    const regsHtml = buildRegsHtml(snap);
    const hexdumpHtml = buildHexdumpHtml(snap);
    const oamHtml = buildOamHtml(snap.oam);
    const watchHtml = buildWatchHtml(snap);
    const ppuViewerHtml = buildPpuViewerHtml(ppuViewerVisible);
    const ppuViewerButtonText = ppuViewerVisible ? "Hide PPU Viewer" : "Show PPU Viewer";

    const hexdumpScrollLeft = hexdumpScrollLeftToKeep(debuggerPanel, opening);
    reveal?.();
    debuggerPanel.innerHTML =
        debuggerHeaderHtml() +
        `<div class="debugger-controls">` +
        `<div class="debugger-controls-upper">` +
        `<button class="dbg-btn" id="dbg-continue">Continue (F5)</button>` +
        `<button class="dbg-btn" id="dbg-step-over">Step over (F10)</button>` +
        `<button class="dbg-btn" id="dbg-step-into">Step into (F11)</button>` +
        `<span class="dbg-spacer"></span>` +
        `<button class="dbg-btn" id="dbg-toggle-ppu-viewer">${ppuViewerButtonText}</button>` +
        `</div>` +
        `<div class="debugger-controls-lower">` +
        `<button class="dbg-btn" id="dbg-run-next-frame">Run to next frame</button>` +
        `<button class="dbg-btn" id="dbg-run-next-scanline">Run to next scanline</button>` +
        `<button class="dbg-btn" id="dbg-run-to-nmi">Run to NMI</button>` +
        `<button class="dbg-btn" id="dbg-run-to-irq">Run to IRQ</button>` +
        `</div>` +
        `</div>` +
        `<div class="debugger-body">` +
        `<div class="debugger-disasm">` +
        `<span class="debugger-disasm-title">Code</span>` +
        `<span class="disasm-block">${disasmHtml}</span>` +
        `<span class="debugger-hexdump-divider"></span>` +
        `${traceHtml}` +
        `</div>` +
        `<div class="debugger-regs">` +
        `<div class="debugger-regs-scroll">` +
        `<span class="debugger-regs-title">Registers</span>` +
        `<span class="debugger-regs-block">${regsHtml}</span>` +
        `<span class="debugger-hexdump-divider"></span>` +
        `${hexdumpHtml}` +
        `<span class="debugger-hexdump-divider"></span>` +
        `${oamHtml}` +
        `<span class="debugger-hexdump-divider"></span>` +
        `${watchHtml}` +
        `</div>` +
        `</div>` +
        `${ppuViewerHtml}` +
        `</div>`;
    restoreHexdumpScrollLeft(debuggerPanel, hexdumpScrollLeft);

    // Wire up buttons (re-attached after each innerHTML update)
    wireDebuggerButtons();
    renderPpuViewerCanvases(ppuViewerPictures);
    syncPpuViewerScrollState();
    runToWait?.decorate();
}

function wireDebuggerButtons() {
    function wire(id: string, handler: () => void) {
        document.getElementById(id)?.addEventListener("click", (e) => { e.stopPropagation(); handler(); });
    }
    wire("dbg-step-over", debuggerStepOver);
    wire("dbg-step-into", debuggerStepInto);
    wire("dbg-continue", debuggerContinueOrPause);
    wire("dbg-run-next-frame", debuggerRunToNextFrame);
    wire("dbg-run-next-scanline", debuggerRunToNextScanline);
    wire("dbg-run-to-nmi", debuggerRunToNmi);
    wire("dbg-run-to-irq", debuggerRunToIrq);
    wire("dbg-toggle-ppu-viewer", debuggerTogglePpuViewer);
    wire("dbg-hexdump-prev", debuggerHexdumpPrev16);
    wire("dbg-hexdump-next", debuggerHexdumpNext16);
    wire("dbg-hexdump-go", debuggerHexdumpGoToAddress);
    document.getElementById("dbg-hexdump-base")?.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
            e.preventDefault();
            debuggerHexdumpGoToAddress();
        }
    });

    wire("dbg-watch-add", debuggerWatchAddAddress);
    document.getElementById("dbg-watch-add-input")?.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
            e.preventDefault();
            debuggerWatchAddAddress();
        }
    });

    document.querySelectorAll("[id^='dbg-watch-rm-']").forEach((el) => {
        el.addEventListener("click", (e) => {
            e.stopPropagation();
            const index = Number(el.id.replace("dbg-watch-rm-", ""));
            if (Number.isInteger(index)) {
                debuggerWatchRemoveAddress(index);
            }
        });
    });

    document.querySelectorAll("[id^='dbg-watch-addr-']").forEach((el) => {
        el.addEventListener("keydown", (e: Event) => {
            if ((e as KeyboardEvent).key !== "Enter") {
                return;
            }
            e.preventDefault();
            const index = Number(el.id.replace("dbg-watch-addr-", ""));
            if (!Number.isInteger(index)) {
                return;
            }
            debuggerWatchUpdateAddress(index, (el as HTMLInputElement).value);
        });
    });
}

async function debuggerWatchAddAddress() {
    if (!nesDebug) return;
    const input = document.getElementById("dbg-watch-add-input");
    if (!(input instanceof HTMLInputElement)) return;

    const parsed = parseWatchAddressInput(input.value);
    if (parsed === null) {
        debuggerWatchAddError = "Invalid watch address";
        await updateDebuggerPanel();
        return;
    }

    debuggerWatchAddError = "";
    await nesDebug.debugger_watch_add(parsed);
    await updateDebuggerPanel();
}

async function debuggerWatchRemoveAddress(index: number) {
    if (!nesDebug) return;
    debuggerWatchRowErrors.delete(index);
    await nesDebug.debugger_watch_remove(index);
    await updateDebuggerPanel();
}

async function debuggerWatchUpdateAddress(index: number, value: string) {
    if (!nesDebug) return;
    const parsed = parseWatchAddressInput(value);
    if (parsed === null) {
        debuggerWatchRowErrors.set(index, "Invalid watch address");
        await updateDebuggerPanel();
        return;
    }

    debuggerWatchRowErrors.delete(index);
    await nesDebug.debugger_watch_update(index, parsed);
    await updateDebuggerPanel();
}

/**
 * Shows the docked panel and draws it once the core has answered, then fits the picture and the
 * controls to it, as before.
 */
async function showDebuggerPanel() {
    if (!debuggerPanel) return;
    const panel = debuggerPanel;
    const opening = panel.classList.contains("hidden");
    // An opening panel shows in the same moment as its drawing, never a turn early with the last
    // game's content or none (nr-99pa.9.6); one whose drawing found nothing to draw shows as before.
    const reveal = () => panel.classList.remove("hidden");
    await updateDebuggerPanel(opening, opening ? reveal : undefined);
    reveal();
    // Fits the picture to the docked debugger, and lets + and - say what that leaves room for.
    updateZoomButtonState();
    // Docked under a picture already at 1x on a short window, it can open below the fold: scroll just
    // far enough for its top to show, so F5 visibly does something.
    if (opening) window.scrollBy(0, scrollToShowDockedDebugger(debuggerPanel.getBoundingClientRect().top, window.innerHeight));
    updateDebuggerButton();
    // The controls show the stop as any pause (nr-4k3v).
    syncPauseDisplay();
}

function hideDebuggerPanel() {
    if (debuggerPanel) {
        debuggerPanel.classList.add("hidden");
    }
    // The bug button or leaving the game: nothing is waited for any more.
    runToWait?.end();
    updateZoomButtonState();
    updateDebuggerButton();
    syncPauseDisplay();
}

/** Whether the docked panel is showing. It stays up through a step over or run-to. */
function debuggerPanelShown(): boolean {
    return debuggerPanel !== null && !debuggerPanel.classList.contains("hidden");
}

/** The running game's core, of whichever console, as far as pausing and continuing it goes. */
function debuggedCore(): CpuPanelCore | null {
    return cpuDebugger?.core ?? null;
}

/**
 * The game whose Continue is asked of the worker and not yet answered (nr-99pa.9.6), by its
 * `coreGeneration`: that game runs from the moment it is asked, as it did when the core answered at
 * once on this page. A Continue left waiting on a game that has gone never answers, and holds no
 * later game.
 */
let continuing: number | null = null;

/** Whether the debugger has the game stopped, as the game host's facts last said. */
function debuggerHeld(): boolean {
    return !!debuggedCore() && !!host.facts()?.debugger.open && continuing !== coreGeneration;
}

/**
 * Whether the panel shows a game the debugger is not holding: after Continue, or while a step over
 * or Run to is on its way (nr-fqll). The panel then reads Pause (F5) and greys its steps.
 */
function debuggerShowsRunning(): boolean {
    return debuggerPanelShown() && !debuggerHeld();
}

/**
 * Whether the debugger holds the game, so its keys also keep what they do in the panel: stopped, or
 * a Game Boy, GBA or SNES Run to on its way with the panel open. Running freely after Continue, the game
 * has its keys.
 */
function debuggerHoldsGame(): boolean {
    return debuggerHeld() || (!!cpuDebugger && debuggerPanelShown() && !!runToWait?.waiting);
}

/**
 * The GBA PPU viewer's choices, open or not included: one for every GBA game until the page
 * reloads, and never kept in the browser.
 */
const gbaPpuViewerUi = newGbaPpuViewerUi();
/** The SNES PPU viewer's choices, kept the same way. */
const snesPpuViewerUi = newSnesPpuViewerUi();
/** The Game Boy PPU viewer's tab, map, sprite and palette, remembered in this browser. */
const gbPpuViewerUi = readGbPpuViewerUi(browserStorage());

/**
 * A Game Boy, GBA or SNES game just loaded gets its debugger panel, with the breakpoints and watches kept for
 * it; a game shared by playing together gets none of them, so nothing stops it on one side only.
 */
function attachCpuDebugger(romName: string) {
    cpuDebugger = null;
    nesDebug = null;
    if (!emulator || !debuggerPanel) return;
    const storage = browserStorage();
    if (emulator.kind === "nes") {
        nesDebug = debuggerThroughHost<NesDebuggerCore>();
        cpuDebugger = { view: nesDebuggerView, core: nesDebug };
    } else if (emulator.kind === "gb") {
        const gb = debuggerThroughHost<GbDebuggerCore & CpuPanelCore>();
        const hooks = {
            continueRun: debuggerContinueOrPause,
            stepOver: debuggerStepOver,
            stepInto: debuggerStepInto,
            running: () => running,
            resume: () => {
                if (!paused) resumeFrameLoop();
            },
        };
        cpuDebugger = { view: new GbDebuggerView(debuggerPanel, gb, romName, storage, hooks, gbPpuViewerUi, runToWait), core: gb };
    } else if (emulator.kind === "gba") {
        const gba = debuggerThroughHost<GbaDebuggerCore & CpuPanelCore>();
        const view = new GbaDebuggerView(debuggerPanel, gba, romName, storage, debuggerContinueOrPause, gbaPpuViewerUi, runToWait);
        cpuDebugger = { view, core: gba };
    } else if (emulator.kind === "snes") {
        const snes = debuggerThroughHost<SnesDebuggerCore & CpuPanelCore>();
        // The Run to IRQ card asks as it is drawn, so it reads the host's facts.
        const irqTimerOff = () => !!host.facts()?.debugger.irqTimerOff;
        const view = new SnesDebuggerView(debuggerPanel, snes, romName, storage, debuggerContinueOrPause, runToWait, snesPpuViewerUi, irqTimerOff);
        cpuDebugger = { view, core: snes };
    }
    if (!playing()) void cpuDebugger?.view.restore();
}

/** Leaving the game, or sharing it: its debugger closes and the core lets the game run. */
function closeDebuggerForGame() {
    if (cpuDebugger) {
        void letGameRun(cpuDebugger.core);
        void cpuDebugger.view.closed();
    }
    hideDebuggerPanel();
}

async function debuggerOpen() {
    if (!cpuDebugger) return;
    await cpuDebugger.core.debugger_open();
    cpuDebugger.view.opened();
    await showDebuggerPanel();
}

/** The bug button on an open panel: the panel closes and the game runs on. */
async function debuggerClose() {
    if (!cpuDebugger) return;
    await cpuDebugger.core.debugger_continue();
    await cpuDebugger.view.closed();
    hideDebuggerPanel();
    // Closing lets the game run on, whatever stopped it (nr-4k3v).
    releaseBarPause();
    resumeFrameLoop();
}

/**
 * Continue (nr-fqll): the game runs on and the panel stays open, showing the last stop dimmed. It
 * is not drawn again: nothing refreshes until the next stop.
 */
async function debuggerContinue() {
    const core = debuggedCore();
    if (!core) return;
    const game = coreGeneration;
    continuing = game;
    runToWait?.decorate();
    syncPauseDisplay();
    try {
        await core.debugger_continue();
    } finally {
        if (continuing === game) continuing = null;
    }
    runToWait?.decorate();
    // One pause (nr-4k3v): a pause the bar made before the debugger opened is the debugger's stop
    // now, so Continue lets the game run and leaves no second pause behind.
    releaseBarPause();
    resumeFrameLoop();
    syncPauseDisplay();
}

/**
 * Pause (nr-fqll): the game stops where it is, dropping any Run to or step over on its way, and the
 * panel shows that stop at full brightness.
 */
async function debuggerPause() {
    const core = debuggedCore();
    if (!core) return;
    runToWait?.end();
    await core.debugger_open();
    await showDebuggerPanel();
}

/** The Continue/Pause button, and F5 with the panel open: never closes the panel. */
/** The debugger keys' actions of the running game, each started once the one before it is done. */
let debuggerKeys: { generation: number; done: Promise<void> } = { generation: -1, done: Promise.resolve() };

/**
 * Runs a debugger key's action after the ones pressed before it, deciding what it does only when
 * its turn comes (nr-99pa.9.6): F5 pressed twice opens the panel and then continues, as it did when
 * the core answered at once on this page. Each game starts a fresh queue, so an action still
 * waiting on a core that has gone never holds up the next game's keys.
 */
function inDebuggerKeyOrder(action: () => Promise<void> | void): void {
    if (debuggerKeys.generation !== coreGeneration) debuggerKeys = { generation: coreGeneration, done: Promise.resolve() };
    const keys = debuggerKeys;
    keys.done = keys.done.then(action).catch((error: unknown) => console.error("The debugger could not act:", error));
}

function debuggerContinueOrPause() {
    inDebuggerKeyOrder(() => {
        if (!running || !debuggedCore()) return;
        switch (debuggerF5Action(debuggerPanelShown(), debuggerHeld())) {
            case "open":
                return debuggerOpen();
            case "continue":
                return debuggerContinue();
            case "pause":
                return debuggerPause();
        }
    });
}

/** F5: opens a closed panel, stopped; on an open one, pauses or continues. */
function debuggerToggle() {
    if (refusedWhilePlaying()) return;
    debuggerContinueOrPause();
}

/**
 * The panel's own ×: closes it as the bug button does, and moves focus to the bug button, or to the
 * picture where the top bar has none, so the game's keys work at once.
 */
async function debuggerCloseButton() {
    await debuggerClose();
    const bug = document.getElementById("debugger-open");
    if (bug && !bug.classList.contains("hidden")) bug.focus();
    else canvas.focus();
}

// One listener on the panel, whose contents every redraw replaces.
debuggerPanel?.addEventListener("click", (event) => {
    if (event.target instanceof Element && event.target.closest(`#${DEBUGGER_CLOSE_ID}`)) void debuggerCloseButton();
});

/** The bug button: opens a closed panel, stopped, and closes an open one (the game runs on). */
function debuggerBugButton() {
    if (refusedWhilePlaying()) return;
    if (!running || !debuggedCore()) return;
    if (debuggerPanelShown()) {
        void debuggerClose();
    } else {
        void debuggerOpen();
    }
}

/**
 * F10 and F11: a closed panel opens first, holding the game; a Game Boy game steps only while the
 * debugger holds it.
 */
async function cpuDebuggerStep(step: (core: CpuPanelCore) => Promise<void>): Promise<void> {
    if (!cpuDebugger) return;
    const { core, view } = cpuDebugger;
    if (emulator?.kind === "gb" && !debuggerHeld()) return;
    if (!debuggerHeld() && !debuggerPanelShown()) {
        await core.debugger_open();
        view.opened();
    }
    runToWait?.end();
    await step(core);
    await showDebuggerPanel();
}

function debuggerStepOver() {
    // A game shared by playing together is never held by one side's debugger, as F5 is refused.
    if (refusedWhilePlaying()) return;
    inDebuggerKeyOrder(() => {
        // Running under the open panel, the steps are greyed and F10 and F11 wait with them (nr-fqll).
        if (!running || debuggerShowsRunning()) return;
        return cpuDebuggerStep((core) => core.debugger_step_over());
    });
}

function debuggerStepInto() {
    if (refusedWhilePlaying()) return;
    inDebuggerKeyOrder(() => {
        if (!running || debuggerShowsRunning()) return;
        return cpuDebuggerStep((core) => core.debugger_step_into());
    });
}

/**
 * F8, and the Colours list in a Game Boy Advance game: the running core decides what
 * that means and returns the corner message ("" when nothing changed). The Game Boy filter sync is a no-op
 * unless an original Game Boy game's palette changed.
 */
function cyclePaletteAction() {
    // Paused, no new frame would show the change, so F8 waits as the disabled button does.
    if (paused || !emulator) return;
    host.request({ type: "cyclePalette" }).then(
        (message) => {
            if (message !== "") {
                toastOverlay.show(message);
                void syncGbPaletteWithFilter(false);
                rememberGbPalette();
            }
            updateCgbColorButton();
            updatePaletteButton();
        },
        (error: unknown) => console.error("Could not change the palette:", error),
    );
}

/** An NES Run to button: the NES core runs to its event within the call. */
async function nesRunTo(run: (core: NesDebuggerCore) => Promise<void>) {
    const core = nesDebug;
    if (!core || !running) return;
    await holdBeforeRunTo(core);
    await run(core);
    await showDebuggerPanel();
}

function debuggerRunToNextFrame() {
    void nesRunTo((core) => core.debugger_run_to_next_frame());
}

function debuggerRunToNextScanline() {
    void nesRunTo((core) => core.debugger_run_to_next_scanline());
}

function debuggerRunToNmi() {
    void nesRunTo((core) => core.debugger_run_to_nmi());
}

function debuggerRunToIrq() {
    void nesRunTo((core) => core.debugger_run_to_irq());
}

async function debuggerTogglePpuViewer() {
    if (!nesDebug || !running) return;
    await nesDebug.debugger_toggle_ppu_viewer();
    await showDebuggerPanel();
}

async function debuggerHexdumpPrev16() {
    if (!nesDebug || !running) return;
    debuggerHexdumpError = "";
    await nesDebug.debugger_hexdump_prev_16();
    await showDebuggerPanel();
}

async function debuggerHexdumpNext16() {
    if (!nesDebug || !running) return;
    debuggerHexdumpError = "";
    await nesDebug.debugger_hexdump_next_16();
    await showDebuggerPanel();
}

function parseHexdumpAddressInput(rawInput: string) {
    const normalized = rawInput.trim().replace(/^0x/i, "");
    if (!/^[0-9a-fA-F]+$/.test(normalized)) {
        return { ok: false, error: "Invalid address" };
    }
    const parsed = Number.parseInt(normalized, 16);
    if (!Number.isInteger(parsed) || parsed < 0x8000 || parsed > 0xFFFF) {
        return { ok: false, error: "Address must be in 8000-FFFF" };
    }
    return { ok: true, value: parsed };
}

async function debuggerHexdumpGoToAddress() {
    if (!nesDebug || !running) return;
    const input = document.getElementById("dbg-hexdump-base");
    if (!(input instanceof HTMLInputElement)) return;

    const parsed = parseHexdumpAddressInput(input.value);
    if (!parsed.ok) {
        debuggerHexdumpError = parsed.error || "";
        await showDebuggerPanel();
        return;
    }

    debuggerHexdumpError = "";
    await nesDebug.debugger_hexdump_set_base(parsed.value!);
    await showDebuggerPanel();
}

function stop() {
    // A host that ejects after playing together has ended leaves it behind with the game.
    if (play?.view().phase === "ended") leavePlay();
    // The game's last frame becomes its card's picture; the next game must not inherit it.
    captureRecentThumbnail();
    lastFrame = null;
    // The docked debugger belongs to the game being left: the core lets go of it too, since the
    // same core may run the next game.
    closeDebuggerForGame();
    // ── NES and Game Boy: Eject saves a recording and stops a replay ──────
    void endRun();

    running = false;
    paused = false;
    document.body.classList.remove("touch-running");
    clearCanvas();
    lastFrameTime = 0;
    if (fpsCounterEl) (fpsCounterEl as HTMLElement).style.display = "none";
    frameLimiter.reset();
    if (document.pointerLockElement === canvas) {
        document.exitPointerLock?.();
    }
    document.body.style.cursor = "default";
    windowFocused = true;
    pointerReleasedByEscape = false;
    clearStatus();
    updateAutorunControls();
    updateEmulationButtons();
    updateSaveStateButtons();
}

/** A saved run's file name without `.autorun`: the game's file name without its folder or `.nes`, `.gb`, `.gbc`, `.gba`, `.sfc` or `.smc`. */
function autorunFileBase(romName: string | undefined): string {
    const file = romName ? romName.slice(romName.lastIndexOf("/") + 1) : "";
    return file.replace(/\.(nes|gb|gbc|gba|sfc|smc)$/i, "") || "recording";
}

/**
 * Trigger a browser download of an autorun recording.
 * @param {Uint8Array} bytes - The run's file, in the binary form the desktop also saves (nr-ybmc).
 * @param {string|undefined} romName - ROM file name (used to derive the download file name).
 */
function triggerAutorunDownload(bytes: Uint8Array, romName: string | undefined) {
    const fileName = `${autorunFileBase(romName)}.autorun`;
    const blob = new Blob([bytes as BlobPart], { type: "application/octet-stream" });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = fileName;
    document.body.appendChild(anchor);
    anchor.click();
    document.body.removeChild(anchor);
    URL.revokeObjectURL(url);
    toastOverlay.show(`Run saved: ${fileName}`);
}

function bindQuadAttributes(program: ShaderProgram) {
    if (program._aPositionLocation !== -1 && program._aPositionLocation !== null) {
        gl.bindBuffer(gl.ARRAY_BUFFER, positionBuffer);
        gl.enableVertexAttribArray(program._aPositionLocation as number);
        gl.vertexAttribPointer(program._aPositionLocation as number, 2, gl.FLOAT, false, 0, 0);
    }
    if (program._aTexCoordLocation !== -1 && program._aTexCoordLocation !== null) {
        gl.bindBuffer(gl.ARRAY_BUFFER, texCoordBuffer);
        gl.enableVertexAttribArray(program._aTexCoordLocation as number);
        gl.vertexAttribPointer(program._aTexCoordLocation as number, 2, gl.FLOAT, false, 0, 0);
    }
}

// ── GB 5-pass rendering pipeline ────────────────────────────────────────

/** Render a single-texture GB pass: bind input → run program → write to target FBO. */
function renderGbSimplePass(
    program: ShaderProgram,
    inputTex: WebGLTexture | null,
    targetFbo: WebGLFramebuffer | null,
    w: number, h: number,
    srcW: number, srcH: number,
) {
    gl.bindFramebuffer(gl.FRAMEBUFFER, targetFbo);
    gl.viewport(0, 0, w, h);
    gl.useProgram(program);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, inputTex);
    if (program._uTextureLocation != null)
        gl.uniform1i(program._uTextureLocation as WebGLUniformLocation, 0);
    if (program._uOutputSizeLocation)
        gl.uniform2f(program._uOutputSizeLocation as WebGLUniformLocation, w, h);
    if (program._uSourceSizeLocation)
        gl.uniform2f(program._uSourceSizeLocation as WebGLUniformLocation, srcW, srcH);
    bindQuadAttributes(program);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
}

function renderGbPass(frame: Uint8Array): boolean {
    if (!gbPass0Program || !gbPass1Program || !gbPass2Program || !gbPass3Program || !gbPass4Program) {
        console.error("GB programs not initialized");
        return false;
    }
    // Assets (palette + background PNGs) load asynchronously; fall back to
    // a stock render until they are available so we don't show wrong colors.
    if (!gbAssetsLoaded || !gbPaletteTex || !gbBackgroundTex) {
        return renderSinglePass(frame) ?? false;
    }
    const cw = canvas.width;
    const ch = canvas.height;
    if (!ensureGbFbos(cw, ch)) return false;

    // Initialize previous frame data if needed
    if (!gbPrevFrameData || gbPrevFrameData.length !== frame.length) {
        gbPrevFrameData = new Uint8Array(frame.length);
    }

    // Upload current frame to nesTexture
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, nesTexture);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, frame);

    // Upload previous frame to gbPrevFrameTex
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, gbPrevFrameTex);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, gbPrevFrameData);

    // ── Pass 0: Dot-matrix + response time → FBO0 ──────────────────────
    gl.bindFramebuffer(gl.FRAMEBUFFER, gbFbo[0]);
    gl.viewport(0, 0, cw, ch);
    gl.useProgram(gbPass0Program);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, nesTexture);
    if (gbPass0Program._uTextureLocation != null)
        gl.uniform1i(gbPass0Program._uTextureLocation as WebGLUniformLocation, 0);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, gbPrevFrameTex);
    if (gbPass0Program._uPrevFrameLocation != null)
        gl.uniform1i(gbPass0Program._uPrevFrameLocation as WebGLUniformLocation, 1);
    if (gbPaletteTex) {
        gl.activeTexture(gl.TEXTURE2);
        gl.bindTexture(gl.TEXTURE_2D, gbPaletteTex);
        if (gbPass0Program._uColorPaletteLocation != null)
            gl.uniform1i(gbPass0Program._uColorPaletteLocation as WebGLUniformLocation, 2);
    }
    if (gbPass0Program._uOutputSizeLocation)
        gl.uniform2f(gbPass0Program._uOutputSizeLocation as WebGLUniformLocation, cw, ch);
    if (gbPass0Program._uSourceSizeLocation)
        gl.uniform2f(gbPass0Program._uSourceSizeLocation as WebGLUniformLocation, width, height);
    bindQuadAttributes(gbPass0Program);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);

    // ── Passes 1–3: alpha-blend → H-blur → V-blur (canvas→canvas) ─────
    renderGbSimplePass(gbPass1Program, gbTex[0], gbFbo[1], cw, ch, cw, ch);
    renderGbSimplePass(gbPass2Program, gbTex[1], gbFbo[2], cw, ch, cw, ch);
    renderGbSimplePass(gbPass3Program, gbTex[2], gbFbo[3], cw, ch, cw, ch);

    // ── Pass 4: Final compositing → screen ─────────────────────────────
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, cw, ch);
    gl.useProgram(gbPass4Program);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, gbTex[3]);
    if (gbPass4Program._uTextureLocation != null)
        gl.uniform1i(gbPass4Program._uTextureLocation as WebGLUniformLocation, 0);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, gbTex[1]);
    if (gbPass4Program._uGbPass1Location != null)
        gl.uniform1i(gbPass4Program._uGbPass1Location as WebGLUniformLocation, 1);
    if (gbBackgroundTex) {
        gl.activeTexture(gl.TEXTURE2);
        gl.bindTexture(gl.TEXTURE_2D, gbBackgroundTex);
        if (gbPass4Program._uBackgroundLocation != null)
            gl.uniform1i(gbPass4Program._uBackgroundLocation as WebGLUniformLocation, 2);
    }
    if (gbPaletteTex) {
        gl.activeTexture(gl.TEXTURE3);
        gl.bindTexture(gl.TEXTURE_2D, gbPaletteTex);
        if (gbPass4Program._uColorPaletteLocation != null)
            gl.uniform1i(gbPass4Program._uColorPaletteLocation as WebGLUniformLocation, 3);
    }
    if (gbPass4Program._uOutputSizeLocation)
        gl.uniform2f(gbPass4Program._uOutputSizeLocation as WebGLUniformLocation, cw, ch);
    if (gbPass4Program._uSourceSizeLocation)
        gl.uniform2f(gbPass4Program._uSourceSizeLocation as WebGLUniformLocation, cw, ch);
    if (gbPass4Program._uGbPass1SizeLocation)
        gl.uniform2f(gbPass4Program._uGbPass1SizeLocation as WebGLUniformLocation, cw, ch);
    bindQuadAttributes(gbPass4Program);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);

    // Save current frame for next iteration's response time
    gbPrevFrameData!.set(frame);
    return true;
}

function renderSinglePass(frame: Uint8Array, sourceFormat: number = gl.RGBA) {
    if (!shaderProgram) {
        console.error("Shader program is null, cannot render");
        return false;
    }

    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, nesTexture);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, width, height, sourceFormat, gl.UNSIGNED_BYTE, frame);

    gl.useProgram(shaderProgram);
    if (shaderProgram._uTextureSizeLocation) {
        gl.uniform2f(shaderProgram._uTextureSizeLocation, width, height);
    }
    if (shaderProgram._uSourceSizeLocation) {
        gl.uniform2f(shaderProgram._uSourceSizeLocation, width, height);
    }
    if (shaderProgram._uOutputSizeLocation) {
        gl.uniform2f(shaderProgram._uOutputSizeLocation, canvas.width, canvas.height);
    }
    if (shaderProgram._uFrameCountLocation) {
        gl.uniform1f(shaderProgram._uFrameCountLocation, frameCount);
    }
    if (shaderProgram._uTextureLocation) {
        gl.uniform1i(shaderProgram._uTextureLocation, 0);
    }

    const filter = filters[currentFilter];
    if (filter && filter.params) {
        const params = filter.params;
        if (shaderProgram._uHardScanLocation) gl.uniform1f(shaderProgram._uHardScanLocation, params.hardScan);
        if (shaderProgram._uHardPixLocation) gl.uniform1f(shaderProgram._uHardPixLocation, params.hardPix);
        if (shaderProgram._uWarpXLocation) gl.uniform1f(shaderProgram._uWarpXLocation, params.warpX);
        if (shaderProgram._uWarpYLocation) gl.uniform1f(shaderProgram._uWarpYLocation, params.warpY);
        if (shaderProgram._uMaskDarkLocation) gl.uniform1f(shaderProgram._uMaskDarkLocation, params.maskDark);
        if (shaderProgram._uMaskLightLocation) gl.uniform1f(shaderProgram._uMaskLightLocation, params.maskLight);
        if (shaderProgram._uScaleInLinearGammaLocation) gl.uniform1f(shaderProgram._uScaleInLinearGammaLocation, params.scaleInLinearGamma);
        if (shaderProgram._uShadowMaskLocation) gl.uniform1f(shaderProgram._uShadowMaskLocation, params.shadowMask);
        if (shaderProgram._uBrightBoostLocation) gl.uniform1f(shaderProgram._uBrightBoostLocation, params.brightBoost);
        if (shaderProgram._uHardBloomScanLocation) gl.uniform1f(shaderProgram._uHardBloomScanLocation, params.hardBloomScan);
        if (shaderProgram._uHardBloomPixLocation) gl.uniform1f(shaderProgram._uHardBloomPixLocation, params.hardBloomPix);
        if (shaderProgram._uBloomAmountLocation) gl.uniform1f(shaderProgram._uBloomAmountLocation, params.bloomAmount);
        if (shaderProgram._uShapeLocation) gl.uniform1f(shaderProgram._uShapeLocation, params.shape);
    }

    bindQuadAttributes(shaderProgram);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    return true;
}

function renderNtscPass(frame: Uint8Array) {
    if (!ntscPass1Program || !ntscPass2Program || !ntscPass1Framebuffer || !ntscPass1Texture) {
        console.error("NTSC programs or targets are not initialized");
        return false;
    }

    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, nesTexture);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, frame);

    // Pass 1: encode/demodulate to YIQ
    gl.bindFramebuffer(gl.FRAMEBUFFER, ntscPass1Framebuffer);
    gl.viewport(0, 0, ntscPass1Width, ntscPass1Height);
    gl.useProgram(ntscPass1Program);
    if (ntscPass1Program._uOutputSizeLocation) {
        gl.uniform2f(ntscPass1Program._uOutputSizeLocation, ntscPass1Width, ntscPass1Height);
    }
    if (ntscPass1Program._uFrameCountLocation) {
        gl.uniform1f(ntscPass1Program._uFrameCountLocation, frameCount % 2);
    }
    if (ntscPass1Program._uChromaEncodeLocation) {
        gl.uniform1f(ntscPass1Program._uChromaEncodeLocation, ntscChromaEncode);
    }
    if (ntscPass1Program._uTextureLocation) {
        gl.uniform1i(ntscPass1Program._uTextureLocation, 0);
    }
    bindQuadAttributes(ntscPass1Program);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);

    // Pass 2: decode/filter to RGB
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindTexture(gl.TEXTURE_2D, ntscPass1Texture);
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.useProgram(ntscPass2Program);
    if (ntscPass2Program._uSourceSizeLocation) {
        gl.uniform2f(ntscPass2Program._uSourceSizeLocation, ntscPass1Width, ntscPass1Height);
    }
    if (ntscPass2Program._uChromaEncodeLocation) {
        gl.uniform1f(ntscPass2Program._uChromaEncodeLocation, ntscChromaEncode);
    }
    if (ntscPass2Program._uChromaSumLocation) {
        gl.uniform1f(ntscPass2Program._uChromaSumLocation, ntscChromaSum);
    }
    if (ntscPass2Program._uTextureLocation) {
        gl.uniform1i(ntscPass2Program._uTextureLocation, 0);
    }
    bindQuadAttributes(ntscPass2Program);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    return true;
}

/**
 * The frames asked of the game host: never a second while one is on its way, and none handed on
 * once the game stopped or paused meanwhile.
 */
const framePump = createFramePump();

function step(timestamp: number) {
    if (!running || paused) return;
    if (framePump.busy()) {
        scheduleFrameLoop();
        return;
    }
    void runStep(timestamp);
}

/**
 * Asks the host for a frame's worth through the pump: null when one is already on its way, or
 * when `live` (by default: running and not paused) no longer holds once it came.
 */
async function fetchFromHost<T>(ask: () => Promise<T>, live: () => boolean = () => running && !paused): Promise<T | null> {
    const arriving = framePump.fetch(ask, live);
    return arriving ? (await arriving).delivered : null;
}

async function runStep(timestamp: number) {
    lastFrameTime = timestamp;
    // Playing together, every animation frame tells how fast this computer is (nr-ayk5.7).
    play?.animationFrame(timestamp);
    const { shouldStep, shouldRender } = planFrame({
        shouldRender: frameLimiter.shouldRender(timestamp)
    });
    try {
        if (emulator) {
            pollGamepad();
        }

        if (!shouldStep) {
            scheduleFrameLoop();
            return;
        }
        // The next animation frame is asked for now, while this one's frame is on its way from the
        // worker (nr-99pa.9.6); one that comes before it arrives asks for nothing (the frame pump).
        scheduleFrameLoop();

        const wasmT0 = performance.now();
        let frame: Uint8Array;
        let audio: PlaybackAudio;
        if (play) {
            // A frame of the shared game runs only once both pads for it are known.
            if (play.tick() === 0 || !playFrame) {
                scheduleFrameLoop();
                return;
            }
            const arriving = playFrame;
            // The shared game's frame was made by playing together; its sound, every frame the
            // tick ran, comes after it. The tick may itself have paused the shared game (playing
            // together pauses both): the frame it just ran is still drawn and heard, as before,
            // unless the game stopped.
            const played = await fetchFromHost(() => Promise.all([arriving, host.request({ type: "takeAudio" })]), () => running);
            if (!played) return;
            [frame, audio] = played;
        } else {
            // The host runs the frame and hands back its picture and sound; with a debugger
            // attached it also says whether a breakpoint, step over or run-to stopped the game.
            const delivery = await fetchFromHost(() => host.request({ type: "runFrame", watchStops: cpuDebugger !== null }));
            // Stopped or paused while the frame was on its way: nothing more is drawn or played.
            if (!delivery) return;
            frame = delivery.frame;
            audio = delivery.audio;
            // A breakpoint, or the end of a step over or run-to: the panel opens or shows where it stopped.
            if (delivery.stopped && cpuDebugger) {
                runToWait?.end();
                if (!debuggerPanelShown()) cpuDebugger.view.opened();
                void showDebuggerPanel();
            }
            // A cartridge save the game just wrote is kept at once.
            if (cartridgeSave?.generation === coreGeneration) void cartridgeSave.keeper.poll();
            // A Run to IRQ's card says whether the game has its timer interrupt turned off.
            runToWait?.refresh();
            // A breakpoint, step or Run to arriving turns the controls to Resume (nr-4k3v).
            syncPauseDisplay();
        }
        const sourceFormat = frameTextureFormat();
        const wasmElapsedMs = performance.now() - wasmT0;

        // Stop when a pure replay has played every recorded frame
        const finished = runFacts();
        if (finished?.finished) {
            // Read before stop(): stopping ends the run, and its counts with it.
            const note = replayFinishedNote(finished.crcMismatches, finished.checkpointsVerified);
            stop();
            toastOverlay.show(note);
            return;
        }

        let rendered = true;
        const renderT0 = performance.now();
        if (shouldRender) {
            rendered = renderFrameWithCurrentPipeline(frame, sourceFormat);
        }
        const renderElapsedMs = performance.now() - renderT0;

        if (!rendered) {
            running = false;
            paused = false;
            setStatus("Rendering error occurred. Please restart.");
            return;
        }

        // Increment frame counter for NTSC phase animation
        // Wrap at 3600 to prevent float precision issues (60 frames/sec * 60 sec = 3600 frames/min)
        frameCount = (frameCount + 1) % 3600;

        // Play the frame's sound
        if (audio.samples.length > 0) {
            playAudioSamples(audio.samples, audio.channels);
        }

        updateAutorunControls();

        fpsFrames += 1;
        fpsWasmTimeAccMs += wasmElapsedMs;
        fpsRenderTimeAccMs += renderElapsedMs;
        if (fpsLastTime === 0) {
            fpsLastTime = timestamp;
        }
        const fpsElapsed = timestamp - fpsLastTime;
        if (fpsElapsed >= fpsLogIntervalMs) {
            const fps = (fpsFrames * 1000) / fpsElapsed;
            const avgWasm = fpsWasmTimeAccMs / fpsFrames;
            const avgRender = fpsRenderTimeAccMs / fpsFrames;
            console.log(fpsCounterTexts(fps, avgWasm, avgRender).full);
            if (fpsCounterEl) {
                // A phone's chip is small, as drawn: the whole number only.
                drawFpsCounter(fpsCounterEl, fps, avgWasm, avgRender, document.body.classList.contains("handheld"));
                fpsCounterEl.style.display = "";
                // A short or hidden chip does not resize when its text changes, so fit it on each redraw (1 Hz).
                fitFpsCounterNow();
            }
            fpsFrames = 0;
            fpsLastTime = timestamp;
            fpsWasmTimeAccMs = 0;
            fpsRenderTimeAccMs = 0;
        }
    } catch (err) {
        running = false;
        paused = false;
        updateEmulationButtons();
        romInput.disabled = false;
        setStatus(`Emulation error: ${err}`);
        if (console && typeof console.error === "function") {
            console.error("Emulation error during render_frame", err);
        }
    }
    if (running) {
        scheduleFrameLoop();
    }
}

startBtn.addEventListener("click", () => {
    requestPointerLockFromUserGesture();
    void start();
});
const muteBtn = document.getElementById("mute") as HTMLButtonElement | null;
function updateMuteButton() {
    muteBtn!.textContent = audioMuted ? "Audio: Off" : "Audio: On";
    muteBtn!.setAttribute("aria-pressed", audioMuted ? "true" : "false");
    muteBtn!.classList.toggle("volume-off", volumeIconState(audioMuted, volumePercent) === "off");
    muteBtn!.dataset.tip = audioMuted ? "Unmute" : "Mute";
}
const volumeSlider = document.getElementById("volume") as HTMLInputElement | null;
volumePercent = readStoredVolume(browserStorage());
if (volumeSlider) {
    volumeSlider.value = String(volumePercent);
    volumeSlider.addEventListener("input", () => {
        volumePercent = parseStoredVolume(volumeSlider.value);
        if (masterGain) masterGain.gain.value = volumeToGain(volumePercent);
        writeStoredVolume(browserStorage(), volumePercent);
        updateMuteButton();
    });
}
muteBtn!.addEventListener("click", async () => {
    audioMuted = !audioMuted;
    updateMuteButton();
    if (emulator) {
        await host.request({ type: "setMuted", muted: audioMuted });
    }
    if (audioContext) {
        try {
            if (audioMuted && audioContext.state === "running") {
                await audioContext.suspend();
            } else if (!audioMuted && audioContext.state === "suspended") {
                nextAudioTime = audioContext.currentTime;
                await audioContext.resume();
            }
        } catch (err) {
            console.error("Failed to toggle audio context state:", err);
        }
    }
});
updateMuteButton();
// ── Settings panel: opened from the top bar; the game pauses while it is open ──
const settingsKeysEl = document.getElementById("settings-keys") as HTMLElement;
const settingsGamepadsEl = document.getElementById("settings-gamepads") as HTMLElement;
const settingsKeySystemButtons = [...document.querySelectorAll<HTMLButtonElement>("#settings-keys-system [data-console]")];
let settingsKeysConsole: ConsoleKind = "nes";
let pausedBySettings = false;

/** The Controls tab's key list for the chosen system, one block per player. */
function renderSettingsKeys() {
    for (const button of settingsKeySystemButtons) {
        button.setAttribute("aria-pressed", button.dataset.console === settingsKeysConsole ? "true" : "false");
    }
    const players = settingsKeyTexts(settingsKeysConsole);
    settingsKeysEl.replaceChildren(
        ...players.map((bindings, index) => {
            const block = document.createElement("div");
            block.className = "settings-key-player";
            if (players.length > 1) {
                const heading = document.createElement("h4");
                heading.textContent = `Player ${index + 1}`;
                block.append(heading);
            }
            const list = document.createElement("div");
            renderKeyList(list, bindings);
            block.append(list);
            return block;
        })
    );
}

function renderSettingsGamepads() {
    settingsGamepadsEl.textContent = gamepadLines([...(navigator.getGamepads?.() ?? [])]);
}
// A pad appears once a button is pressed on it, so the open panel follows it as it comes and goes.
window.addEventListener("gamepadconnected", () => renderSettingsGamepads());
window.addEventListener("gamepaddisconnected", () => renderSettingsGamepads());

for (const button of settingsKeySystemButtons) {
    button.addEventListener("click", () => {
        settingsKeysConsole = button.dataset.console as ConsoleKind;
        renderSettingsKeys();
    });
}

// ── "Join picture halves" under General › Nintendo 64: remembered at once, applied when Settings closes ──
const n64JoinHalvesSwitch = document.getElementById("settings-n64-join-halves") as HTMLInputElement;
n64JoinHalvesSwitch.checked = readN64JoinHalves(browserStorage());
n64JoinHalvesSwitch.addEventListener("change", () => writeN64JoinHalves(browserStorage(), n64JoinHalvesSwitch.checked));

const settingsPanel = createSettingsPanel({
    dialog: document.getElementById("settings-panel") as HTMLDialogElement,
    openButton: document.getElementById("settings-open") as HTMLButtonElement,
    closeButton: document.getElementById("settings-close") as HTMLButtonElement,
    onOpen: () => {
        if (playing()) play!.windowOpened("settings");
        else {
            pausedBySettings = running && !shownPaused();
            if (pausedBySettings) pauseResume();
        }
        settingsKeysConsole = emulator?.kind ?? settingsKeysConsole;
        renderSettingsKeys();
        renderSettingsGamepads();
        // A firmware message is about the file just chosen; each opening starts clear.
        const firmwareMessage = document.getElementById("snes-firmware-message");
        if (firmwareMessage) firmwareMessage.textContent = "";
    },
    onClose: () => {
        if (emulator?.kind === "n64") {
            host.request({ type: "setN64JoinHalves", on: n64JoinHalvesSwitch.checked }).catch((error: unknown) => {
                console.error("Could not join or part the picture's halves:", error);
            });
        }
        if (playing()) play!.windowClosed("settings");
        else if (pausedBySettings && running && paused) pauseResume();
        pausedBySettings = false;
    },
});

// ── The debugger's bug button in the top bar, shown once switched on under Developer ──
const debuggerButtonSwitch = document.getElementById("settings-debugger-button") as HTMLInputElement;
debuggerButtonSwitch.checked = readDebuggerButton(browserStorage());
debuggerButtonSwitch.addEventListener("change", () => {
    writeDebuggerButton(browserStorage(), debuggerButtonSwitch.checked);
    updateDebuggerButton();
});
document.getElementById("debugger-open")!.addEventListener("click", () => debuggerBugButton());

/** The bug button shows while switched on and a game with a debugger runs, pressed while the panel is open. */
function updateDebuggerButton() {
    const button = document.getElementById("debugger-open");
    const toggle = document.getElementById("settings-debugger-button") as HTMLInputElement | null;
    if (!button || !toggle) return;
    const hasDebugger = !!cpuDebugger;
    button.classList.toggle("hidden", !(toggle.checked && hasDebugger && running));
    button.setAttribute("aria-pressed", hasDebugger && debuggerPanelShown() ? "true" : "false");
}

const emulationControls = document.getElementById("emulation-controls");
const pauseBtn = document.getElementById("pause") as HTMLButtonElement | null;
const stopBtn = document.getElementById("stop") as HTMLButtonElement | null;
const resetBtn = document.getElementById("reset") as HTMLButtonElement | null;
if (!pauseBtn || !stopBtn || !resetBtn) {
    throw new Error("Pause/Stop/Reset buttons not found in DOM");
}
pauseBtn.addEventListener("click", barPauseResume);
stopBtn.addEventListener("click", () => {
    if (mayLeaveGameForNetplay()) stop();
});
resetBtn.addEventListener("click", () => {
    void resetAction();
});

// ── The library: the bundled test ROMs, searchable and filtered by system ──
const libraryListEl = document.getElementById("library-list") as HTMLElement;
const librarySearchEl = document.getElementById("library-search") as HTMLInputElement;
const libraryCountEl = document.getElementById("library-count") as HTMLElement;
const librarySystemButtons = [...document.querySelectorAll<HTMLButtonElement>("#library-systems [data-system]")];
let libraryGroups: LibraryGroup[] = [];
let librarySystem: LibrarySystem = "all";

function renderLibraryList() {
    const groups = filterLibrary(libraryGroups, { query: librarySearchEl.value, system: librarySystem });
    renderLibrary(libraryListEl, groups, librarySearchEl.value, librarySystem, (rom) => void loadBundledRom(rom.url, rom.path));
    libraryCountEl.textContent = String(libraryGroups.reduce((total, group) => total + group.roms.length, 0));
}

librarySearchEl.addEventListener("input", renderLibraryList);
for (const button of librarySystemButtons) {
    button.addEventListener("click", () => {
        librarySystem = button.dataset.system as LibrarySystem;
        for (const other of librarySystemButtons) other.setAttribute("aria-pressed", other === button ? "true" : "false");
        renderLibraryList();
    });
}

async function populateLibrary() {
    const baseUrl = new URL("./roms/", window.location.href).toString();
    try {
        libraryGroups = groupLibrary(await fetchRomList(baseUrl), webRomConsoleKindForName);
    } catch (error) {
        console.error("Failed to load ROM list", error);
        libraryGroups = [];
    }
    renderLibraryList();
}

// Set initial button states (all disabled until a ROM is loaded)
updateEmulationButtons();

// Track connected gamepads for routing
let connectedGamepads: Gamepad[] = [];

function updateConnectedGamepads() {
    const gamepads = navigator.getGamepads ? navigator.getGamepads() : [];
    connectedGamepads = selectGamepads(gamepads);
    return connectedGamepads;
}

function showPageLoadGamepadInitToast() {
    toastOverlay.show("Press a button on any connected gamepad");
}

// Initialize connectedGamepads to detect any gamepads already connected on page load
updateConnectedGamepads();

ensureRomExtensionTable()
    .then(() => {
        // The built-in ROM list is filtered by the extension table, so it waits for it too.
        void populateLibrary();
        updateConnectedGamepads();
        showPageLoadGamepadInitToast();
    })
    .catch((error) => {
        console.error("Failed to initialize WASM at start-up", error);
    });

const webShortcutActions = {
    togglePause: barPauseResume,
    reset: resetAction,
    hardReset: hardResetAction,
    toggleFilter: toggleFilterAction,
    saveState: saveStateAction,
    loadState: loadStateAction,
    toggleFullscreen: toggleScreenFullscreen,
    toggleHelp: toggleShortcutHelp,
    debuggerToggle,
    debuggerStepOver,
    debuggerStepInto,
    cyclePalette: cyclePaletteAction,
};

// ── Keys and controls (H): the shortcuts, and a controller for the chosen system and player ──
const helpPanel = document.getElementById("help-panel") as HTMLDialogElement;
const helpPadEl = document.getElementById("help-pad") as HTMLElement;
const helpPadKeysEl = document.getElementById("help-pad-keys") as HTMLElement;
const helpChipsEl = document.getElementById("help-chips") as HTMLElement;
const helpGamepadNote = document.getElementById("help-gamepad-note") as HTMLElement;
const helpStickNote = document.getElementById("help-stick-note") as HTMLElement;
const helpOpenBtn = document.getElementById("help-open") as HTMLButtonElement;
let helpConsole: ConsoleKind = "nes";
let helpPlayer = 0;
let pausedByHelp = false;
renderHelpShortcuts(document.getElementById("help-shortcuts") as HTMLElement);

function renderHelpController() {
    // Before start-up installs the key table there are no texts yet; player 1's chip still shows.
    const playerCount = Math.max(1, playerKeyBindings(helpConsole).length);
    helpPlayer = Math.min(helpPlayer, playerCount - 1);
    helpChipsEl.replaceChildren(
        ...helpChips(helpConsole, helpPlayer, playerCount).map((chip) => {
            const button = document.createElement("button");
            button.type = "button";
            button.className = "help-chip";
            button.textContent = chip.label;
            button.dataset.console = chip.console;
            button.dataset.player = String(chip.player);
            button.toggleAttribute("data-separated", chip.separated);
            button.setAttribute("aria-pressed", chip.pressed ? "true" : "false");
            button.addEventListener("click", () => {
                helpConsole = chip.console;
                helpPlayer = chip.player;
                renderHelpController();
            });
            return button;
        })
    );
    // The first connected gamepad is player 1's, the second player 2's, as in play.
    const usesGamepad = selectGamepads([...(navigator.getGamepads?.() ?? [])]).length > helpPlayer;
    const keys = helpPadKeys(helpConsole, helpPlayer);
    if (helpConsole === "n64") {
        renderN64Pad(helpPadEl, keys, usesGamepad);
        renderN64KeyList(helpPadKeysEl, keys, usesGamepad);
    } else {
        renderPad(helpPadEl, keys, usesGamepad);
        renderPadKeyList(helpPadKeysEl, keys);
    }
    helpStickNote.hidden = helpConsole !== "n64" || usesGamepad;
    helpGamepadNote.hidden = usesGamepad;
    fitHelpPad();
}

/**
 * Scales the pad's drawing to its column, so its buttons keep their places at any width; a pad
 * that has to shrink lists its keys beneath it instead of carrying them.
 */
function fitHelpPad() {
    if (!helpPanel.open) return;
    const column = helpPadEl.parentElement!;
    const style = getComputedStyle(column);
    const available = column.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
    applyHelpPadFit(helpPadEl, helpPadKeysEl, helpPadZoom(available));
}
window.addEventListener("resize", fitHelpPad);

function openHelp() {
    if (helpPanel.open) return;
    helpConsole = emulator?.kind ?? helpConsole;
    helpPlayer = 0;
    renderHelpController();
    renderHelpPlayer();
    if (playing()) play!.windowOpened("keys");
    else {
        pausedByHelp = running && !shownPaused();
        if (pausedByHelp) pauseResume();
    }
    helpPanel.showModal();
    helpOpenBtn.setAttribute("aria-expanded", "true");
    fitHelpPad();
}

/** Playing together, the panel says which player this computer's keys and gamepads drive. */
function renderHelpPlayer() {
    const line = document.getElementById("help-netplay");
    if (!line) return;
    line.hidden = !playing();
    line.textContent = playing() ? `Playing together — your keys and gamepads control player ${playRole === "host" ? 1 : 2}.` : "";
}

function closeHelp() {
    if (helpPanel.open) helpPanel.close();
}

helpPanel.addEventListener("close", () => {
    helpOpenBtn.setAttribute("aria-expanded", "false");
    if (playing()) play!.windowClosed("keys");
    else if (pausedByHelp && running && paused) pauseResume();
    pausedByHelp = false;
});
// H closes it as it opened it; Esc closes any modal dialog by itself.
helpPanel.addEventListener("keydown", (event) => {
    if (event.code === "KeyH" && !event.ctrlKey && !event.metaKey && !event.altKey) {
        // Stopped here: once the dialog has closed, the page's H shortcut would open it again.
        event.preventDefault();
        event.stopPropagation();
        closeHelp();
    }
});
helpPanel.addEventListener("click", (event) => {
    if (event.target === helpPanel) closeHelp();
});
document.getElementById("help-close")!.addEventListener("click", closeHelp);
helpOpenBtn.addEventListener("click", openHelp);
// A pad appears once a button is pressed on it; the open panel follows it.
window.addEventListener("gamepadconnected", () => helpPanel.open && renderHelpController());
window.addEventListener("gamepaddisconnected", () => helpPanel.open && renderHelpController());

function toggleShortcutHelp() {
    if (helpPanel.open) closeHelp();
    else openHelp();
}

// ── Play together: two browsers connect for a network game (nr-ayk5.3); the game pauses while it is open ──
// The host's game is sent to the joiner and both start together (nr-ayk5.4). The two meet
// through liaison by one short room code (nr-z4nw).
const netplaySession = createNetplaySession({
    signaling: liaisonSignaling(),
    links: webRtcLinks,
    build: THIS_BUILD,
    checkGame: checkReceivedGame,
    confirmStart: (game) => running && emulator?.kind === game.kind && romBytes === game.rom,
    onStart: (start) => void startNetplayGame(start),
});
let pausedByNetplay = false;
/** The host's game was paused when Start game was pressed, and stays so while it is on its way. */
let heldForSending = false;
let cancelCountdown: (() => void) | null = null;
/** The joiner is setting the received game up, between the host's `start` and the count. */
let joinStarting = false;

/** The running game's console, if it is one a network game can be played on. */
function netplayKind(): NetplayKind | null {
    if (!running) return null;
    return NETPLAY_KINDS.find((kind) => kind === host.facts()?.kind) ?? null;
}

/**
 * Whether the running game may be stopped or replaced now: never during the count, nor while the
 * joiner sets the received game up for it. While the host
 * is sending, leaving its game is its Cancel (the other player is told), and once the whole game has
 * arrived, and the two are starting, it is refused.
 */
function mayLeaveGameForNetplay(): boolean {
    if (refusedWhilePlaying()) return false;
    if (netplayCounting || joinStarting) return false;
    const view = netplaySession.view();
    if (view.role === "host" && view.sending) return netplaySession.cancelSending();
    return true;
}

/** What Start game sends: the running NES or SNES game, its firmware, and this moment of it. */
async function netplayHostGame(): Promise<{ game: GamePackage; title: string } | null> {
    const kind = netplayKind();
    if (!kind || !romBytes || !romMetadata) return null;
    const [rom, metadata, firmware] = [romBytes, romMetadata, currentFirmware];
    const state = await host.request({ type: "saveState" });
    // Another game, or none, may be running by the time its moment is taken.
    if (netplayKind() !== kind || romBytes !== rom) return null;
    const game: GamePackage = { kind, name: metadata.name, rom, firmware, state };
    return { game, title: gameTitle(metadata.name, kind).title };
}

/**
 * Whether this browser can run what the host sent, tried on a core of its own so the joiner's own
 * game is untouched by anything that fails, a core that panics included.
 */
async function checkReceivedGame(game: GamePackage): Promise<number | null> {
    try {
        await ensureWasmInitialized();
        await ensureRomExtensionTable();
        if (webRomConsoleKindForName(game.name) !== game.kind) return null;
        const chip = game.kind === "snes" ? chipByKey(snes_rom_dsp_chip(game.rom) ?? "") : undefined;
        if (chip && game.firmware?.chip !== chip.key) return null;
        // Starting it for real later takes about as long; the host waits that much for the joiner.
        const began = performance.now();
        const firmware = chip ? { chip: chip.key, image: game.firmware!.image } : null;
        const { error } = await host.request({ type: "tryLoad", kind: game.kind, rom: game.rom, name: game.name, firmware, state: game.state });
        if (error !== null) throw error;
        return performance.now() - began;
    } catch (error) {
        console.error("The game from the host cannot run here", error);
        return null;
    }
}

/** Runs one frame from the loaded moment and draws it, so the count shows the picture both start from. */
async function showFirstFrame() {
    // That frame's sound, taken with it, would play as a blip under the count: it is not played.
    const { frame } = await host.request({ type: "runFrame", watchStops: false });
    renderFrameWithCurrentPipeline(frame, frameTextureFormat());
}

/**
 * Both browsers, together: the windows close, the joiner's own game closes and the host's is set
 * up (the host waits about as long), the host's moment shows dimmed under the count, then it runs.
 */
async function startNetplayGame({ role, game, inputDelay }: NetplayStart) {
    // Begun before anything else, so a packet from a game that starts sooner is not lost.
    beginPlaying(role, inputDelay);
    // The game the window paused is replaced (joiner) or held for the count (host): closing must not resume it.
    pausedByNetplay = false;
    heldForSending = false;
    playTogether.close();
    // The debugger belongs to one game; this one is shared.
    closeDebuggerForGame();
    if (role === "join") {
        if (running) stop();
        romInput.value = "";
        romFromFile = false;
        leaveLibraryForNewGame();
        joinStarting = true;
        try {
            await applyRomBytes(game.rom, game.name, game);
            await start();
        } finally {
            joinStarting = false;
        }
        // Playing together may have ended while the game was being set up: then it goes again.
        if (receivedGame !== game) {
            // Its bytes were let go of under it (null), unless another game was chosen meanwhile.
            if (running && (romBytes === null || romBytes === game.rom)) stop();
            leavePlay();
            updateView();
            return;
        }
        updateView();
    }
    // The host's run ends as Eject ends it (the joiner's ended with its game above): a replay's
    // buttons would drive the shared game, and the shared game is not one player's run.
    if (role === "host") {
        void endRun();
        updateAutorunControls();
    }
    if (!netplayKind()) return leavePlay();
    paused = true;
    netplayCounting = true;
    try {
        await host.request({ type: "loadState", bytes: game.state });
        await showFirstFrame();
    } catch (error) {
        console.error("Could not start from the host's moment", error);
    }
    updateEmulationButtons();
    cancelCountdown = runCountdown({
        screen: screenWrap,
        label: `You are player ${role === "host" ? 1 : 2}`,
        onDone: () => {
            cancelCountdown = null;
            netplayCounting = false;
            // Both pads start released, whatever was held before the count.
            releasePlayPorts();
            play?.begin();
            updateEmulationButtons();
        },
    });
}

const COUNT_WORDS: Record<CountLabel, string> = {
    resume: "Resuming",
    "reset-me": "You reset the game",
    "reset-them": "The other player reset the game",
    resync: "Resynced",
};

/**
 * The shared game as the play controller drives it, through the game host: both pads on ports 1
 * and 2, then one frame, hashed when the lockstep rules compare it. The hash is the whole game
 * state, less the audio this page has not played yet (nr-ayk5.6 review).
 */
const playCore: PlayCore = {
    runFrame: (pad1, pad2, hash) => {
        if (!netplayKind()) return Promise.resolve(null);
        const played = host.request({ type: "playFrame", pad1, pad2, hash });
        const frame = played.then((p) => p.frame);
        // A tick that ran two frames draws only the second: the first's picture is let go.
        frame.catch(() => {});
        playFrame = frame;
        return played.then((p) => p.hash);
    },
    reset: (soft) => {
        if (!netplayKind()) return;
        host.request({ type: "reset", soft }).catch((error: unknown) => console.error("Could not reset the shared game", error));
    },
    saveState: () => (netplayKind() ? host.request({ type: "saveState" }) : Promise.reject(new Error("no game to resync from"))),
    loadState: async (bytes) => {
        if (!netplayKind()) return false;
        try {
            await host.request({ type: "loadState", bytes });
            return true;
        } catch (error) {
            console.error("Could not set the game to the host's moment", error);
            return false;
        }
    },
};

function releasePlayPorts() {
    if (!netplayKind()) return;
    for (let button = 0; button < 12; button++) {
        hostInput.set_button(1, button, false);
        hostInput.set_button(2, button, false);
    }
}

/** Playing together begins: the lockstep rules, the shared game's controller and its screens. */
function beginPlaying(role: Role, inputDelay: number) {
    leavePlay();
    // The shared game runs on both sides alike: no kept breakpoint, run-to or step over may stop it
    // here only. Kept breakpoints come back when playing together ends.
    if (cpuDebugger) void setAsideForSharedGame(cpuDebugger.core);
    playRole = role;
    endingHere = false;
    play = createPlay({
        player: role === "host" ? 1 : 2,
        lockstep: new WasmLockstep(role === "host" ? 1 : 2, inputDelay),
        hashEvery: WasmLockstep.hash_interval(),
        link: {
            sendPacket: (bytes) => netplaySession.sendPacket(bytes),
            sendPlay: (message) => netplaySession.sendPlay(message),
            sendState: (at, bytes) => netplaySession.sendState(at, bytes),
            giveUp: () => netplaySession.endUnsynced(),
        },
        core: playCore,
        fullSpeed: gameFrameRate,
        count: (label, onDone) => {
            netplayCounting = true;
            updateEmulationButtons();
            const cancel = runCountdown({
                screen: screenWrap,
                label: COUNT_WORDS[label],
                onDone: () => {
                    netplayCounting = false;
                    onDone();
                },
            });
            return () => {
                cancel();
                netplayCounting = false;
            };
        },
    });
    playScreen = createPlayScreen({
        screen: screenWrap,
        role,
        onResume: () => (play?.view().phase === "ended" ? playAlone() : play?.resume()),
        onEnd: endPlaying,
        onBackToLibrary: backToLibraryAfterPlaying,
    });
    play.subscribe(playViewChanged);
    updatePlayLocks();
}

/** The game's own frames a second; before a game is set up, a typical one. */
function gameFrameRate(): number {
    return host.facts()?.frameRateHz ?? 60;
}

/** The note that says why both games run slower, once each time players play together. */
const slowNote = createSlowNote((message, ms) => toastOverlay.show(message, ms));

/** Both games run at the speed the slower computer keeps; the first time, a note says why, once (nr-ayk5.7). */
function showPlaySpeed(view: PlayView) {
    frameLimiter.setTargetFps(view.speed ?? gameFrameRate());
    slowNote.draw(view);
}

/** The shared game runs only while it is played; paused, counting or ended, its loop rests. */
function playViewChanged(view: PlayView) {
    playScreen?.draw(view);
    showPlaySpeed(view);
    if (running) {
        if (view.phase === "playing" && paused) {
            paused = false;
            resumeFrameLoop();
        } else if (view.phase !== "playing" && view.phase !== "starting" && !paused) {
            paused = true;
            clearStatus();
        }
    }
    playTogether.refresh();
    updatePlayLocks();
    updateEmulationButtons();
}

/** Playing together is over for this page: its screens go and every control works again. */
function leavePlay() {
    if (!play) return;
    playScreen?.remove();
    playScreen = null;
    play = null;
    playRole = null;
    playFrame = null;
    releasePlayPorts();
    void cpuDebugger?.view.restore();
    // Playing alone, the sound is never faded, and the game runs at its own speed.
    if (audioContext) audioFade?.reset(audioContext.currentTime);
    slowNote.end();
    if (emulator) frameLimiter.setTargetFps(gameFrameRate());
    updatePlayLocks();
    updateSaveStateButtons();
}

/** The host's Resume once playing together has ended: the game carries on from that moment, alone. */
function playAlone() {
    leavePlay();
    if (running && paused) pauseResume();
    else updateEmulationButtons();
}

/** End playing together, asked and confirmed: both games stop, and the other side is told. */
function endPlaying() {
    endingHere = true;
    // Ended before the window closes: closing it while still playing would resume both games.
    netplaySession.end();
    playTogether.close();
    playTogether.markEnded();
}

/** The joiner's Back to library: the host's game goes, and the joiner's own settings come back. */
function backToLibraryAfterPlaying() {
    leavePlay();
    endReceivedGame();
}

/** The controls playing together greys out in place, each saying why when hovered or reached by Tab. */
const PLAY_LOCKED_BUTTONS = ["library-open", "stop", "debugger-open", "hh-eject"];
const PLAY_LOCKED_GROUPS = ["snes-firmware-rows", "settings-debugger-button"];

function updatePlayLocks() {
    const locked = playLocked();
    for (const id of PLAY_LOCKED_BUTTONS) {
        const button = document.getElementById(id);
        if (button) lockForPlay(button, locked);
    }
    // The Settings choices that would change the game: their whole group greys, with the reason.
    for (const id of PLAY_LOCKED_GROUPS) {
        const group = document.getElementById(id)?.closest<HTMLElement>(".settings-group");
        if (!group) continue;
        group.toggleAttribute("data-play-locked", locked);
        if (locked) group.dataset.tip = PLAY_LOCKED;
        else delete group.dataset.tip;
    }
    updateSaveStateButtons();
}

function lockForPlay(button: HTMLElement, locked: boolean) {
    const kept = button.dataset.playTip !== undefined;
    if (locked && !kept) {
        button.dataset.playTip = button.dataset.tip ?? "";
        button.dataset.playKeys = button.dataset.keys ?? "";
        button.setAttribute("aria-disabled", "true");
        button.dataset.tip = PLAY_LOCKED;
        delete button.dataset.keys;
    } else if (!locked && kept) {
        button.removeAttribute("aria-disabled");
        if (button.dataset.playTip) button.dataset.tip = button.dataset.playTip;
        else delete button.dataset.tip;
        if (button.dataset.playKeys) button.dataset.keys = button.dataset.playKeys;
        delete button.dataset.playTip;
        delete button.dataset.playKeys;
    }
}

// A greyed-out Settings choice takes no click, change or key while playing together.
for (const type of ["click", "change", "keydown"] as const) {
    document.getElementById("settings-panel")?.addEventListener(
        type,
        (event) => {
            const target = event.target as HTMLElement | null;
            if (!target?.closest("[data-play-locked]")) return;
            if (type === "keydown" && !["Enter", " "].includes((event as KeyboardEvent).key)) return;
            event.preventDefault();
            event.stopPropagation();
        },
        true
    );
}

/** The count stops when playing together ends under it; the host's own game stays, paused. */
function cancelNetplayCount() {
    cancelCountdown?.();
    cancelCountdown = null;
    if (!netplayCounting) return;
    netplayCounting = false;
    updateEmulationButtons();
}

/** Playing together ended: a game received from the host goes with it. */
function endReceivedGame() {
    if (!receivedGame) return;
    if (running) stop();
    receivedGame = null;
    romBytes = null;
    romMetadata = null;
    currentFirmware = null;
    void refreshSaveStateController();
    updateEmulationButtons();
    updateView();
}

netplaySession.onPlay((data) => play?.hear(data));
netplaySession.subscribe((view) => {
    // Recording is greyed while playing together.
    updateAutorunControls();
    if (view.phase !== "connected") {
        cancelNetplayCount();
        // Once both are playing, an end stops both games on their last picture; before then, the
        // start is called off as it always was.
        if (play && play.view().phase !== "starting") {
            const how: EndedHow = endingHere ? "me" : view.leaving === "ended" ? "them" : view.leaving === "unsynced" ? "unsynced" : "left";
            play.ended(how);
        } else {
            leavePlay();
            endReceivedGame();
        }
    }
    // A send that ended without starting gives back the game it held, unless the window still pauses it.
    if (heldForSending && !view.sending && !playTogether.isOpen()) {
        heldForSending = false;
        if (running && paused) pauseResume();
    }
});

const playTogether = createPlayTogether({
    dialog: document.getElementById("netplay-panel") as HTMLDialogElement,
    title: document.getElementById("netplay-title") as HTMLElement,
    body: document.getElementById("netplay-body") as HTMLElement,
    closeButton: document.getElementById("netplay-close") as HTMLButtonElement,
    openButton: document.getElementById("netplay-open") as HTMLButtonElement,
    session: netplaySession,
    build: THIS_BUILD,
    // A stopped game is not one to play together, nor one that joining would close.
    currentGame: () =>
        running && emulator && romMetadata ? { kind: emulator.kind, title: gameTitle(romMetadata.name, emulator.kind).title } : null,
    hostGame: netplayHostGame,
    playing,
    waiting: () => play?.view().waiting ?? false,
    resyncing: () => play?.view().phase === "resyncing",
    // Mid-game, Disconnect ends playing together for both, so it asks first.
    onDisconnect: () => (playing() ? playScreen?.askToEnd() : netplaySession.disconnect()),
    onOpen: () => {
        if (playing()) return play!.windowOpened("together");
        pausedByNetplay = running && !shownPaused();
        if (pausedByNetplay) pauseResume();
    },
    onClose: () => {
        if (playing()) return play!.windowClosed("together");
        // The host's game waits, paused, while it is on its way to the other player; reopening the
        // window meanwhile finds it paused already, so the hold carries over to this close.
        const view = netplaySession.view();
        const held = pausedByNetplay || heldForSending;
        pausedByNetplay = false;
        heldForSending = held && view.role === "host" && view.sending !== null;
        if (held && !heldForSending && running && paused) pauseResume();
    },
});
// Leaving the page tells the other browser at once, rather than leaving it to notice the silence.
window.addEventListener("pagehide", () => netplaySession.disconnect());

recordRun = createRecordRun({
    dialog: document.getElementById("record-panel") as HTMLDialogElement,
    title: document.getElementById("record-title") as HTMLElement,
    body: document.getElementById("record-body") as HTMLElement,
    closeButton: document.getElementById("record-close") as HTMLButtonElement,
    openButton: document.getElementById("record-open") as HTMLButtonElement,
    badge: document.getElementById("rec-overlay") as HTMLElement,
    status: recordStatus,
    unavailable: () =>
        (running && host.facts()?.kind === "n64" ? "Recording runs is not available for Nintendo 64 games yet" : null) ??
        recordUnavailable({
            game: running && host.facts() !== null,
            fromFile: romFromFile,
            together: playing() || netplaySession.view().phase === "connected",
        }),
    game: () => {
        const facts = running ? host.facts() : null;
        if (!facts || facts.kind === "n64" || !romMetadata) return null;
        const romName = romMetadata.name.slice(romMetadata.name.lastIndexOf("/") + 1);
        // A Game Boy game is a Game Boy Color one when it is shown in colour, as its GBC badge says.
        const system = facts.kind === "gb" ? (facts.isColor ? "cgb" : "gb") : facts.kind;
        const title = gameTitle(romMetadata.name, facts.kind).title;
        return { title, romName, fileBase: autorunFileBase(romMetadata.name), fps: facts.frameRateHz, system };
    },
    startRecording: () => void restartForRun({ mode: "record" }),
    replay: (bytes, checkpoint, keep) => void restartForRun({ mode: "replay", bytes, checkpoint, keep }),
    stopAndSave: () => {
        if (!running || !host.facts()) return updateAutorunControls();
        const romName = romMetadata?.name;
        void host
            .request({ type: "stopRun" })
            .then((bytes) => {
                if (bytes.length > 0) triggerAutorunDownload(bytes, romName);
            })
            .catch((error: unknown) => console.error("Could not stop the run:", error))
            .finally(updateAutorunControls);
    },
    throwAway: () => void cancelActiveRecording().catch((error: unknown) => console.error("Could not throw the run away:", error)),
    stopReplay: () => {
        if (!running || !host.facts()) return updateAutorunControls();
        void host
            .request({ type: "clearRun" })
            .catch((error: unknown) => console.error("Could not stop the replay:", error))
            .finally(updateAutorunControls);
    },
    onOpen: () => {
        pausedByRecord = running && !shownPaused();
        if (pausedByRecord) pauseResume();
    },
    onClose: () => {
        const held = pausedByRecord;
        pausedByRecord = false;
        if (held && running && paused) pauseResume();
    },
});

function updateFilterToggleButtonLabel() {
    filterToggleBtn.textContent = `Filter: ${filters[buttonFilterKey(filterSelection)].name}`;
}

function toggleFilterAction() {
    filterUntouched = false;
    cycleFilter();
    updateFilterToggleButtonLabel();
}

let keyBindingTable: KeyBindingRow[] | null = null;

/**
 * The web rows of the key table both shells read (Rust `platform::key_bindings`). Read on the
 * first key event with an emulator, by which time the wasm module is initialised.
 */
function keyBindings(): KeyBindingRow[] {
    keyBindingTable ??= parseKeyBindingTable(key_binding_table());
    return keyBindingTable;
}

/**
 * What a key-binding row does while playing together: a pad key drives the shared game's pad,
 * an SNES pad in an NES port and the coin slot take nothing, and a plugged Super Scope's keys
 * reach neither the scope nor a pad.
 */
function playKeySink(kind: ConsoleKind): KeyBindingSink {
    return {
        pad: (port, button, pressed) => void playPress(port, button, pressed),
        snesPad: () => false,
        vsCoin: () => {},
        ...(kind === "snes" ? { scope: () => superScopePort() !== null } : {}),
    };
}

/**
 * Which rows a key's event stops at, for whether the browser's default is prevented; the host
 * applies them. An SNES pad in an NES port is taken to refuse here: the event is claimed either
 * way, since its row reached a port. A Super Scope's keys are its own wherever one is plugged in.
 */
function claimKeySink(kind: ConsoleKind): KeyBindingSink {
    return {
        pad: () => {},
        snesPad: () => false,
        vsCoin: () => {},
        ...(kind === "snes" ? { scope: () => superScopePort() !== null } : {}),
    };
}

/**
 * Apply the key table to a key event. With `claim`, the browser's default is prevented for a
 * console key; without it the key also keeps what it does in the page.
 */
function applyKeyboardBindings(event: KeyboardEvent, active: ActiveEmulator, pressed: boolean, claim: boolean) {
    const ports = keyboardPorts(active.kind, connectedGamepads.length, nes ? hostInput.is_four_score_enabled() : false);
    const rows = keyBindingsFor(keyBindings(), active.kind, event.key);
    if (playing()) {
        if (applyKeyBindings(rows, playKeySink(active.kind), ports, event, pressed) && claim) event.preventDefault();
        return;
    }
    if (applyKeyBindings(rows, claimKeySink(active.kind), ports, event, pressed) && claim) {
        event.preventDefault();
    }
    if (rows.length === 0) return;
    // The host applies the rows to the core: an SNES pad before the NES joypad, a Super Scope
    // before Select/Start. A coin's pulse made while the debugger holds the game would be seen later.
    void host
        .request({ type: "keys", rows, ports, pressed, repeat: event.repeat, debuggerHeld: debuggerHeld() })
        .then(({ turbo }) => {
            // The scope's Turbo switch was flipped.
            if (turbo !== null) toastOverlay.show(superScopeTurboMessage(turbo));
        });
}

/** The 1-based port the Super Scope is plugged into, or null when none is. */
function superScopePort(): number | null {
    if (emulator?.kind !== "snes") {
        return null;
    }
    return [1, 2].find((port) => hostInput.has_superscope_on_port(port)) ?? null;
}

/** The 1-based ports an SNES Mouse is plugged into. */
function snesMousePorts(): number[] {
    if (emulator?.kind !== "snes") {
        return [];
    }
    return [1, 2].filter((port) => hostInput.has_mouse_on_port(port));
}

/**
 * The capture session of the SNES device the mouse drives, or null when none is plugged
 * in: both are captured only by a click on the game.
 */
function clickCaptureSession(): ClickCaptureSession | null {
    return activeCaptureSession(
        superScopePort() !== null,
        snesMousePorts().length > 0,
        superScopeSession,
        snesMouseSession,
    );
}

/** Let go of the SNES Mouse's buttons, so a release mid-press never leaves them held. */
function releaseSnesMouseButtons() {
    if (emulator?.kind !== "snes") {
        return;
    }
    for (const port of snesMousePorts()) {
        applySnesMouseButton(hostInput, port, 0, false);
        applySnesMouseButton(hostInput, port, 2, false);
    }
}

/** Let go of the scope's Fire and Cursor, so a release mid-press never leaves them held. */
function releaseSuperScopeButtons() {
    const port = superScopePort();
    if (emulator?.kind === "snes" && port !== null) {
        applySnesSuperScopeButton(hostInput, port, 0, false);
        applySnesSuperScopeButton(hostInput, port, 2, false);
    }
}

async function handleKeyDown(event: KeyboardEvent) {
    if (isEditableKeyboardTarget(event.target) || belongsToOpenDialog(event.target) || isPressOfDebuggerClose(event)) {
        return;
    }
    // The count before playing together cannot be skipped or interrupted, and adds no shortcut.
    if (netplayCounting) {
        event.preventDefault();
        return;
    }

    // The library over a waiting game: Esc goes back to it, and no key reaches the game meanwhile.
    if (libraryOverGame) {
        if (event.key === "Escape") backToGame();
        else libraryKey(event);
        return;
    }

    // The library on its own: the game's keys and shortcuts wait for a game to show.
    if (appMain.dataset.view !== "game") {
        libraryKey(event);
        return;
    }

    if (event.key === "Escape") {
        pointerReleasedByEscape = true;
        if (document.pointerLockElement === canvas) {
            document.exitPointerLock?.();
        }
        updateMouseCursorState();
        return;
    }

    if (!emulator && event.code !== "KeyH") {
        return;
    }

    const handledShortcut = await dispatchWebShortcutAction(event, webShortcutActions);
    // A shortcut changes what an open list shows, so any open list closes.
    if (handledShortcut) closeOpenChoiceMenus();
    if (handledShortcut) {
        return;
    }

    if (!emulator) {
        return;
    }

    // While the debugger holds the game the key still reaches its controller, which the game
    // sees when it next runs, and keeps what it does in the panel (nr-s1it).
    applyKeyboardBindings(event, emulator, true, !debuggerHoldsGame());
}

function handleKeyUp(event: KeyboardEvent) {
    if (!emulator) {
        return;
    }

    // A release presses nothing, so it reaches the game from anywhere, a text box included:
    // no key is left held by the game (nr-s1it).
    const claim = !debuggerHoldsGame() && !isEditableKeyboardTarget(event.target);
    applyKeyboardBindings(event, emulator, false, claim);
}

document.addEventListener('keydown', handleKeyDown);
document.addEventListener('keyup', handleKeyUp);

// ── Touch controls ──────────────────────────────────────────────────────────
if (isTouchDevice()) {
    document.body.classList.add("touch-device");
}
if (isHandheldDevice()) {
    document.body.classList.add("handheld");
}

const touchControlsContainer = document.getElementById("touch-controls");

function handleTouchButton(button: number, pressed: boolean) {
    if (!emulator) return;
    if (playPress(1, button, pressed)) return;
    if (nes) {
        applyJoypadButtonIfAllowed(hostInput, 1, button, pressed);
    } else if (emulator.kind === "snes") {
        if (!shouldSuppressSnesJoypadInput(hostInput, 1)) {
            hostInput.set_button(1, button, pressed);
        }
    } else {
        hostInput.set_button(1, button, pressed);
    }
}

if (touchControlsContainer) {
    initTouchControls(touchControlsContainer, handleTouchButton);
}

function handleMouseMotion(event: MouseEvent) {
    // Playing together, only pads are shared; a light gun, mouse or scope would move one game alone.
    if (playing()) return;
    // SNES peripherals: handle mouse and superscope for the standalone SNES emulator.
    if (emulator?.kind === "snes") {
        const snesInst = hostInput;
        const rect = canvas.getBoundingClientRect();
        if (rect.width <= 1 || rect.height <= 1) return;

        if (isSnesMouseActive(snesInst) && clickCaptureSession()?.captured()) {
            // Crossing the picture crosses the game screen, whatever its size. (With a
            // Super Scope plugged in as well, the scope's session holds the capture.)
            snesInst.add_mouse_motion(event.movementX, event.movementY, rect.width, rect.height);
        }
        const scopePort = superScopePort();
        if (scopePort !== null && superScopeSession.captured()) {
            // Aim by the locked pointer's movement: under pointer lock clientX/Y stay put.
            const { x, y } = superScopeSession.move(
                event.movementX,
                event.movementY,
                rect.width,
                rect.height,
            );
            applySnesSuperScopePosition(snesInst, scopePort, x, y, rect.width, rect.height);
            if (crosshair && crosshair.visible) {
                crosshair.updatePosition(x, y);
            }
        }
        return;
    }

    if (!nes) return;

    const mouseControllerActive = isMouseControllerActive(nes && hostInput);
    const pointerLocked = document.pointerLockElement === canvas;
    if (mouseControllerActive && !shouldForwardArkanoidMouseInput({ pointerLocked })) {
        return;
    }

    const rect = canvas.getBoundingClientRect();
    if (rect.width <= 1 || rect.height <= 1) {
        return;
    }

    let x = event.clientX - rect.left;
    let y = event.clientY - rect.top;

    if (pointerLocked) {
        const maxX = Math.max(0, rect.width - 1);
        const maxY = Math.max(0, rect.height - 1);
        lockedPointerX = Math.min(maxX, Math.max(0, lockedPointerX + event.movementX));
        lockedPointerY = Math.min(maxY, Math.max(0, lockedPointerY + event.movementY));
        x = lockedPointerX;
        y = lockedPointerY;
    } else {
        lockedPointerX = x;
        lockedPointerY = y;
    }

    applyMouseMotion(hostInput, x, y, rect.width, rect.height);
    
    // Update crosshair position if visible
    if (crosshair && crosshair.visible) {
        crosshair.updatePosition(x, y);
    }
}

function isArkanoidControllerActive(nesInstance: InputCore | null) {
    if (!nesInstance) {
        return false;
    }

    const mouseOnAnyPort =
        nesInstance.is_mouse_emulated_controller(1) ||
        nesInstance.is_mouse_emulated_controller(2) ||
        nesInstance.has_expansion_mouse_controller();
    return mouseOnAnyPort && !isZapperActive(nesInstance);
}

function isMouseControllerActive(nesInstance: InputCore | null) {
    if (!nesInstance) {
        return false;
    }

    return (
        nesInstance.is_mouse_emulated_controller(1) ||
        nesInstance.is_mouse_emulated_controller(2) ||
        nesInstance.has_expansion_mouse_controller()
    );
}

function setCrosshairVisible(visible: boolean, pictureWidth = 256) {
    if (visible) {
        if (crosshair && crosshairPictureWidth !== pictureWidth) {
            crosshair.destroy();
            crosshair = null;
        }
        if (!crosshair) {
            crosshair = createCrosshair(canvas, { pictureWidth });
            crosshairPictureWidth = pictureWidth;
        }
        crosshair.show();
        return;
    }

    if (crosshair) {
        crosshair.destroy();
        crosshair = null;
    }
}

function updateMouseCursorState() {
    // SNES emulator: show crosshair for superscope; hide cursor for SNES mouse.
    if (emulator?.kind === "snes") {
        const snesInst = hostInput;
        if (isSnesSuperScopeActive(snesInst)) {
            // The sight and the hidden pointer belong to a captured mouse only.
            const captured = superScopeSession.captured();
            setCrosshairVisible(captured);
            if (captured && crosshair) {
                const { x, y } = superScopeSession.position();
                crosshair.updatePosition(x, y);
            }
            document.body.style.cursor = captured ? "none" : "";
        } else if (isSnesMouseActive(snesInst)) {
            // The game draws its own pointer; the desktop one hides only while captured.
            setCrosshairVisible(false);
            document.body.style.cursor = snesMouseSession.captured() ? "none" : "";
        } else {
            setCrosshairVisible(false);
            document.body.style.cursor = "";
        }
        return;
    }

    if (!nes) {
        // No NES active (GB or no emulator): ensure any NES-specific cursor state is cleared.
        setCrosshairVisible(false);
        if (document.pointerLockElement === canvas) {
            document.exitPointerLock?.();
        }
        document.body.style.cursor = "";
        return;
    }

    const zapperActive = isZapperActive(hostInput);
    const pointerLocked = document.pointerLockElement === canvas;
    setCrosshairVisible(zapperActive && pointerLocked, width);

    if (zapperActive && pointerLocked) {
        document.body.style.cursor = "none";
        return;
    }

    const arkanoidActive = isArkanoidControllerActive(nes && hostInput);

    const keepPointerLocked = shouldKeepPointerLocked({
        arkanoidActive,
        windowFocused,
        releasedByEscape: pointerReleasedByEscape,
    });

    if (!keepPointerLocked && document.pointerLockElement === canvas) {
        document.exitPointerLock?.();
    }

    document.body.style.cursor = computeMouseCursorStyle({
        arkanoidActive,
        windowFocused,
        releasedByEscape: pointerReleasedByEscape,
    });
}

function handleMouseButton(event: MouseEvent, pressed: boolean) {
    if (playing()) return;
    // SNES peripherals: handle mouse and superscope buttons.
    if (emulator?.kind === "snes") {
        const snesInst = hostInput;
        // Presses reach the SNES Mouse only while captured; a release always does, so a
        // press forwarded with a capturing click never stays held when the lock arrives late
        // or is refused.
        if (isSnesMouseActive(snesInst) && (!pressed || clickCaptureSession()?.captured())) {
            for (const port of snesMousePorts()) {
                applySnesMouseButton(snesInst, port, event.button, pressed);
            }
        }
        if (isSnesSuperScopeActive(snesInst)) {
            for (const port of [1, 2]) {
                if (snesInst.has_superscope_on_port(port)) {
                    applySnesSuperScopeButton(snesInst, port, event.button, pressed);
                }
            }
        }
        return;
    }

    if (!nes) return;

    const mouseControllerActive = isMouseControllerActive(nes && hostInput);
    const pointerLocked = document.pointerLockElement === canvas;
    if (mouseControllerActive && !shouldForwardArkanoidMouseInput({ pointerLocked })) {
        return;
    }

    applyMouseButton(hostInput, event.button, pressed);
}

window.addEventListener("mousemove", handleMouseMotion);
canvas.addEventListener("mousedown", (event) => {
    if (playing()) return;
    const scopePort = superScopePort();
    if (emulator?.kind === "snes" && scopePort !== null) {
        const rect = canvas.getBoundingClientRect();
        const locked = document.pointerLockElement === canvas;
        const x = event.clientX - rect.left;
        const y = event.clientY - rect.top;
        const { requestLock, forward } = superScopeSession.mouseDown(event.button, locked, x, y);
        if (requestLock) {
            requestPointerLockFromUserGesture();
        }
        if (forward) {
            const aim = superScopeSession.position();
            applySnesSuperScopePosition(hostInput, scopePort, aim.x, aim.y, rect.width, rect.height);
            applySnesSuperScopeButton(hostInput, scopePort, event.button, true);
            // A mouse chosen for the other port follows the scope's capture.
            for (const port of snesMousePorts()) {
                applySnesMouseButton(hostInput, port, event.button, true);
            }
        }
        return;
    }
    const mousePorts = snesMousePorts();
    if (emulator?.kind === "snes" && mousePorts.length > 0) {
        const locked = document.pointerLockElement === canvas;
        // The capturing click never reaches the game: it would paint or select something.
        const { requestLock, forward } = snesMouseSession.mouseDown(event.button, locked, 0, 0);
        if (requestLock) {
            requestPointerLockFromUserGesture();
        }
        if (forward) {
            for (const port of mousePorts) {
                applySnesMouseButton(hostInput, port, event.button, true);
            }
        }
        return;
    }
    pointerReleasedByEscape = false;
    requestPointerLockFromUserGesture();
    updateMouseCursorState();
    handleMouseButton(event, true);
});
window.addEventListener("mouseup", (event) => handleMouseButton(event, false));
window.addEventListener("focus", () => {
    windowFocused = true;
    updateMouseCursorState();
});
window.addEventListener("blur", () => {
    windowFocused = false;
    pointerReleasedByEscape = true;
    if (clickCaptureSession() !== null) {
        // No mouseup arrives once focus has gone.
        releaseSuperScopeButtons();
        releaseSnesMouseButtons();
        if (document.pointerLockElement === canvas) {
            // Losing focus is treated like Escape; the lock change says so.
            document.exitPointerLock?.();
        }
    }
    updateMouseCursorState();
});
document.addEventListener("pointerlockchange", () => {
    const session = clickCaptureSession();
    if (session !== null) {
        const locked = document.pointerLockElement === canvas;
        if (!locked) {
            releaseSuperScopeButtons();
            releaseSnesMouseButtons();
        }
        const { toast, release } = session.lockChanged(locked);
        if (release) {
            document.exitPointerLock?.();
        }
        if (toast) {
            toastOverlay.show(toast);
        }
        updateMouseCursorState();
        return;
    }
    if (document.pointerLockElement === canvas) {
        const rect = canvas.getBoundingClientRect();
        lockedPointerX = rect.width * 0.5;
        lockedPointerY = rect.height * 0.5;
    } else {
        pointerReleasedByEscape = true;
    }
    updateMouseCursorState();
});

document.addEventListener("pointerlockerror", () => {
    clickCaptureSession()?.lockRefused();
});
canvas.addEventListener("contextmenu", (event) => {
    // Right click is the Super Scope's Cursor button or the SNES Mouse's right button, not
    // the browser's menu.
    if (clickCaptureSession() !== null) {
        event.preventDefault();
    }
});

// Screen size controls
const screenMinusBtn = document.getElementById("screen-minus") as HTMLButtonElement;
const screenPlusBtn = document.getElementById("screen-plus") as HTMLButtonElement;
const fullscreenBtn = document.getElementById("fullscreen") as HTMLButtonElement;
const filterToggleBtn = document.getElementById("filter-toggle") as HTMLButtonElement;
const saveStateBtn = document.getElementById("save-state") as HTMLButtonElement | null;
const loadStateBtn = document.getElementById("load-state") as HTMLButtonElement | null;
const saveStateSection = document.getElementById("save-state-section");

// NES native resolution is 256x240 pixels; aspect ratio updated after NES init.
let NES_ASPECT_RATIO = width / height;
const SCALE_STEP = 120; // Change height by 120px each step
// The starting height fits the window with the control bar beneath it, up to 720.
const INITIAL_HEIGHT = initialWindowedHeight(window.innerHeight);
let currentHeight = INITIAL_HEIGHT;

function applyCanvasSize(size: { cssWidth: string; cssHeight: string; pixelWidth: number; pixelHeight: number }) {
    canvas.style.width = size.cssWidth;
    canvas.style.height = size.cssHeight;
    assignBackingStoreSize(canvas, size.pixelWidth, size.pixelHeight);
}

function updateCanvasSize(newHeight: number) {
    const dpr = window.devicePixelRatio || 1;
    const size = computeWindowedCanvasSize(newHeight, NES_ASPECT_RATIO, dpr);
    currentHeight = size.pixelHeight / dpr; // track the clamped height
    applyCanvasSize(size);
    fitDockedPicture();
    if (crosshair) {
        crosshair.updateCanvasSize();
    }
}

/** At 900px or narrower the debugger docks under the picture; main.css switches at the same width. */
const debuggerDocksUnder = window.matchMedia("(max-width: 900px)");

/**
 * Caps the picture while the debugger is docked under it, so the debugger's top stays in the window
 * and the picture keeps about the size it had beside it (nr-i5pl). The cap is the custom property
 * main.css reads; it is measured again from the page on every resize, zoom and opening or closing.
 */
function fitDockedPicture() {
    const view = document.getElementById("game-view");
    if (!view || !debuggerPanel) return;
    const docked = debuggerDocksUnder.matches && !debuggerPanel.classList.contains("hidden") && debuggerPanel.getClientRects().length > 0;
    if (!docked) {
        view.style.removeProperty("--docked-picture-max-width");
        return;
    }
    // 1x is the console's own lines, and never under the smallest picture a window shows.
    const oneTimesHeight = Math.max(MIN_CANVAS_HEIGHT, nominalLines());
    // A second pass: at its new width the control bar under the picture may wrap, moving the debugger.
    for (let pass = 0; pass < 2; pass++) {
        const picture = canvas.getBoundingClientRect();
        const gap = debuggerPanel.getBoundingClientRect().top - picture.bottom;
        const cap = dockedPictureMaxWidth(window.innerHeight, picture.top + window.scrollY, gap, oneTimesHeight, NES_ASPECT_RATIO);
        view.style.setProperty("--docked-picture-max-width", `${cap}px`);
    }
    updateZoomLevel();
}

function updateCanvasSizeForFullscreenViewport() {
    const dpr = window.devicePixelRatio || 1;
    const size = computeFullscreenCanvasSize(window.innerWidth, window.innerHeight, NES_ASPECT_RATIO, dpr);
    applyCanvasSize(size);
    if (crosshair) {
        crosshair.updateCanvasSize();
    }
}

function updateHandheldOrientation() {
    const isPortrait = window.matchMedia("(orientation: portrait)").matches;
    document.body.classList.toggle("handheld-portrait", isPortrait);
}

function updateHandheldCanvasSize() {
    const dpr = window.devicePixelRatio || 1;
    const isPortrait = window.matchMedia("(orientation: portrait)").matches;
    const size = computeHandheldCanvasSize(isPortrait, window.innerWidth, window.innerHeight, NES_ASPECT_RATIO, dpr);
    applyCanvasSize(size);
    if (crosshair) {
        crosshair.updateCanvasSize();
    }
}

function resizeCanvasForCurrentDisplayMode() {
    if (isInFullscreen() && !isHandheldDevice()) {
        updateCanvasSizeForFullscreenViewport();
    } else if (isHandheldDevice()) {
        updateHandheldCanvasSize();
    } else {
        updateCanvasSize(currentHeight);
    }
}

/** Runs a zoom measurement on a hidden replica of the picture's layout (nr-mafw), leaving the page as it is. */
function measureZoom<T>(run: (probe: ZoomProbeCanvas) => T): T {
    const root = document.getElementById("game-view") as HTMLElement;
    return withZoomProbe(canvas, root, debuggerPanel, run);
}

/** The windowed CSS width a zoom height would get; probes set only this, never the backing store. */
function windowedCssWidthFor(height: number) {
    return computeWindowedCanvasSize(height, NES_ASPECT_RATIO, window.devicePixelRatio || 1).cssWidth;
}

/** Returns the element currently used as the fullscreen root (may be screenWrap or documentElement on handheld). */
function fullscreenRoot(): HTMLElement {
    return isHandheldDevice() ? document.documentElement : screenWrap;
}

function isInFullscreen(): boolean {
    return document.fullscreenElement === fullscreenRoot();
}

/**
 * Names the shown picture's height in the running console's own lines; empty with no game.
 * Looks the element up on each call: `updateEmulationButtons` calls this before the module
 * reaches this point, where a module-level const would not yet be initialised.
 */
function updateZoomLevel() {
    const zoomLevelEl = document.getElementById("zoom-level");
    if (zoomLevelEl) zoomLevelEl.textContent = running ? zoomLevelLabel(canvas.clientHeight, nominalLines()) : "";
}
window.addEventListener("resize", () => updateZoomLevel());

function updateZoomButtonState() {
    const inScreenFullscreen = isInFullscreen();
    if (inScreenFullscreen) {
        screenMinusBtn.disabled = true;
        screenPlusBtn.disabled = true;
        return;
    }

    // The windowed size at the current height, which also fits the picture to a docked debugger.
    // It costs no reallocation when the canvas already has it, the usual case.
    updateCanvasSize(currentHeight);
    // The steps are measured on a hidden replica of the page's layout, never on the live picture.
    const { canZoomIn, canZoomOut } = measureZoom((probe) => probeZoomAvailability({
        canvas: probe,
        currentHeight,
        step: SCALE_STEP,
        cssWidthFor: windowedCssWidthFor,
    }));

    screenMinusBtn.disabled = !canZoomOut;
    screenPlusBtn.disabled = !canZoomIn;
    updateZoomLevel();
}

function applyZoom(direction: "in" | "out") {
    if (isInFullscreen()) {
        updateZoomButtonState();
        return;
    }

    const nextHeight = measureZoom((probe) => probeNextZoomHeight({
        canvas: probe,
        direction,
        currentHeight,
        step: SCALE_STEP,
        cssWidthFor: windowedCssWidthFor,
    }));
    if (nextHeight === null) {
        updateZoomButtonState();
        return;
    }

    updateCanvasSize(nextHeight);

    updateZoomButtonState();
}

// Update fullscreen button text based on state
function updateFullscreenButton() {
    fullscreenBtn.textContent = isInFullscreen() ? "Exit Fullscreen" : "Fullscreen";
}

async function toggleScreenFullscreen() {
    if (!isInFullscreen()) {
        try {
            await fullscreenRoot().requestFullscreen();
        } catch (err) {
            console.error("Failed to enter fullscreen:", err);
            setStatus("Failed to enter fullscreen mode");
        }
    } else {
        try {
            await document.exitFullscreen();
        } catch (err) {
            console.error("Failed to exit fullscreen:", err);
            setStatus("Failed to exit fullscreen mode");
        }
    }
}

async function resetAction() {
    if (netplayCounting) return;
    if (!emulator) return;
    if (playing()) return play!.reset(true);
    // The joiner's game has stopped for good once playing together ends, as its greyed Reset says.
    if (playEndedForJoiner()) return;
    await cancelActiveRecording();
    if (emulator.kind === "gba") {
        await restartGbaSession();
        return;
    }
    await host.request({ type: "reset", soft: true });
    refreshAfterGbConsoleChange();
    showSnesDebuggerAfterReset();
    clearStatus();
}

async function hardResetAction() {
    if (netplayCounting) return;
    if (!emulator) return;
    if (playing()) return play!.reset(false);
    // The joiner's game has stopped for good once playing together ends, as its greyed Reset says.
    if (playEndedForJoiner()) return;
    await cancelActiveRecording();
    if (emulator.kind === "gba") {
        await restartGbaSession();
        return;
    }
    await host.request({ type: "reset", soft: false });
    refreshAfterGbConsoleChange();
    showSnesDebuggerAfterReset();
    clearStatus();
}

/**
 * A SNES panel up over a reset: a core that was stopped, or on its way to a stop, holds the
 * restarted game (nr-famo), so nothing is waited for any more and the panel is drawn again. A game
 * running freely under the panel runs on, and the panel keeps its last stop (nr-fqll).
 */
function showSnesDebuggerAfterReset() {
    if (emulator?.kind !== "snes" || !debuggerPanelShown() || !debuggerHeld()) return;
    runToWait?.end();
    void updateDebuggerPanel();
}

async function restartGbaSession() {
    if (!romBytes || !romMetadata) return;
    const shouldScheduleFrameLoop = !running || paused;
    try {
        await createEmulatorInstance("gba");
        const loaded = await host.request({ type: "load", rom: romBytes, name: romMetadata.name, firmware: null });
        // The notes the core made while loading, or while refusing, are shown.
        showToasts(loaded.toasts);
        if (loaded.error !== null) throw loaded.error;
        // Reset makes a new core: its debugger starts closed, with the game's kept breakpoints.
        attachCpuDebugger(romMetadata.name);
        gbaPipeline.restartHistory();
        frameLimiter.setTargetFps(loaded.facts!.frameRateHz);
        await initAudioContext();
        if (audioContext) nextAudioTime = audioContext.currentTime;
        await configureActiveEmulatorAudioSampleRate();
        await host.request({ type: "setMuted", muted: audioMuted });
        await refreshSaveStateController();
        running = true;
        paused = false;
        lastFrameTime = 0;
        fpsFrames = 0;
        fpsLastTime = 0;
        fpsWasmTimeAccMs = 0;
        fpsRenderTimeAccMs = 0;
        frameLimiter.reset();
        if (isTouchDevice()) document.body.classList.add("touch-running");
        if (isHandheldDevice()) updateHandheldCanvasSize();
        clearStatus();
        updateMouseCursorState();
        updateAutorunControls();
        updateEmulationButtons();
        updateSaveStateButtons();
        if (shouldScheduleFrameLoop) {
            scheduleFrameLoop();
        }
    } catch (err) {
        running = false;
        paused = false;
        setStatus(`Failed to reset GBA: ${err}`);
        updateEmulationButtons();
    }
}

/** Reset throws away a run that records or will record (`resetDiscards`); a pure replay plays on. */
async function cancelActiveRecording(): Promise<void> {
    if (!resetDiscards(runFacts())) return;
    await host.request({ type: "clearRun" });
    updateAutorunControls();
    updateEmulationButtons();
    toastOverlay.show("Recording cancelled");
}

async function saveStateAction() {
    if (refusedWhilePlaying()) return;
    if (!saveStateController) return;
    const ok = await saveStateController.save();
    if (ok) {
        saveSlot = "saved";
        updateSaveStateButtons();
        void rememberSavePreview();
    }
}

// ── The Load button's preview: the saved moment's picture and when it was saved ──
const savePreviews = createSavePreviewStore();
const loadPreviewEl = document.getElementById("load-preview") as HTMLElement | null;
let loadPreview: SavePreview | null = null;

/** Keeps a picture of the frame just saved, for the game's Load preview. */
async function rememberSavePreview() {
    if (!savePreviewKey) return;
    const key = savePreviewKey;
    const savedAt = Date.now();
    // The saved frame is copied now; the picture is drawn after "State saved" has had its turn to
    // show, so taking it never holds up the click.
    const saved = lastFrame && { frame: lastFrame.frame.slice(), channels: lastFrame.format === gl.RGB ? 3 : 4, width, height } as const;
    await new Promise((resolve) => setTimeout(resolve, 0));
    const thumbnail = saved ? frameThumbnail(saved.frame, saved.channels, saved.width, saved.height) : null;
    if (key !== savePreviewKey) return;
    loadPreview = { thumbnail, savedAt };
    await savePreviews.put(key, loadPreview).catch((err) => console.error("Failed to keep the save's picture", err));
    renderLoadPreview();
}

/** Reads the running game's preview, kept from this or an earlier visit. */
async function refreshLoadPreview() {
    loadPreview = savePreviewKey ? await savePreviews.get(savePreviewKey).catch(() => null) : null;
    renderLoadPreview();
}

function renderLoadPreview() {
    if (!loadPreviewEl) return;
    const ready = loadPreview !== null && saveSlot !== "empty";
    loadPreviewEl.toggleAttribute("data-ready", ready);
    loadStateBtn?.toggleAttribute("data-has-preview", ready);
    // Only a preview that shows describes the button, so another game's never lingers.
    if (ready) loadStateBtn?.setAttribute("aria-describedby", "load-preview");
    else loadStateBtn?.removeAttribute("aria-describedby");
    if (!ready) {
        loadPreviewEl.querySelector("img")!.removeAttribute("src");
        loadPreviewEl.querySelector(".load-preview-ago")!.textContent = "";
        loadPreviewEl.querySelector(".load-preview-at")!.textContent = "";
        return;
    }
    const img = loadPreviewEl.querySelector("img")!;
    img.hidden = !loadPreview!.thumbnail;
    if (loadPreview!.thumbnail) img.src = loadPreview!.thumbnail;
    loadPreviewEl.querySelector(".load-preview-ago")!.textContent = savedAgo(Date.now(), loadPreview!.savedAt);
    const at = loadPreviewEl.querySelector(".load-preview-at")!;
    const key = document.createElement("kbd");
    key.className = "kbd kbd-sm";
    key.textContent = "F7";
    at.replaceChildren(`${savedAtLine(new Date(), loadPreview!.savedAt)} · `, key, " to load");
}
// "Saved 2 minutes ago" is worked out again whenever the preview is about to show. It shows on hover,
// and on focus that came from the keyboard: a click's focus does not count, nor a key pressed after it.
let loadPointerDown = false;
loadStateBtn?.addEventListener("pointerenter", renderLoadPreview);
loadStateBtn?.addEventListener("pointerdown", () => {
    loadPointerDown = true;
    loadStateBtn.removeAttribute("data-key-focus");
});
loadStateBtn?.addEventListener("focus", () => {
    loadStateBtn.toggleAttribute("data-key-focus", !loadPointerDown);
    loadPointerDown = false;
    renderLoadPreview();
});
// Pressing Load (Enter or Space too) puts the card away; the loaded game is what matters now.
loadStateBtn?.addEventListener("click", () => loadStateBtn.removeAttribute("data-key-focus"));
loadStateBtn?.addEventListener("blur", () => {
    loadPointerDown = false;
    loadStateBtn.removeAttribute("data-key-focus");
});

async function loadStateAction() {
    if (refusedWhilePlaying()) return;
    if (!saveStateController) return;
    const ok = await saveStateController.load();
    if (ok) {
        refreshAfterGbConsoleChange();
        saveSlot = "loaded";
        updateSaveStateButtons();
    }
}

function updateSaveStateButtons() {
    renderLoadPreview();
    const { saveEnabled, loadEnabled } = computeSaveStateButtons({
        controllerReady: Boolean(saveStateController),
        running,
        slot: saveSlot,
    });
    // Unavailable for the running game, the buttons stay hoverable (aria-disabled) so their tip can
    // say why; a disabled button gets no pointer events. Their actions do nothing without a controller.
    const note = running ? (playLocked() ? PLAY_LOCKED : saveStateUnavailableReason) : null;
    const buttons = [
        [saveStateBtn, saveEnabled, "Save state", "F6"],
        [loadStateBtn, loadEnabled, "Load state", "F7"],
    ] as const;
    for (const [button, enabled, tip, keys] of buttons) {
        if (!button) continue;
        button.disabled = !enabled && !note;
        if (note) button.setAttribute("aria-disabled", "true");
        else button.removeAttribute("aria-disabled");
        button.dataset.tip = note ?? tip;
        if (note) delete button.dataset.keys;
        else button.dataset.keys = keys;
    }
    const hhSave = document.getElementById("hh-save") as HTMLButtonElement | null;
    const hhLoad = document.getElementById("hh-load") as HTMLButtonElement | null;
    // As on the desktop, a console without save states keeps the buttons tappable to say why.
    for (const [button, enabled] of [[hhSave, saveEnabled], [hhLoad, loadEnabled]] as const) {
        if (!button) continue;
        button.disabled = !enabled && !note;
        if (note) button.setAttribute("aria-disabled", "true");
        else button.removeAttribute("aria-disabled");
    }
    if (saveStateSection) saveStateSection.dataset.saveState = saveSlot;
}

// Set initial canvas size and button text
if (isHandheldDevice()) {
    updateHandheldOrientation();
    updateHandheldCanvasSize();
} else {
    updateCanvasSize(INITIAL_HEIGHT);
}
updateFullscreenButton();
updateZoomButtonState();
updateFilterToggleButtonLabel();
updateSaveStateButtons();
// Picked once per page: hundreds of bobbing letters stall a browser that draws in software (nr-rznu).
renderNews(document.getElementById("library-news") as HTMLElement, SCROLLER_TEXT, drawsWithGraphicsCard() ? "wave" : "glide");
// WebGL starts with the page, so a browser without it says so before any game is picked.
if (!webglInitialized && !initWebGL()) {
    setStatus(BROWSER_CANNOT_DRAW);
}

screenMinusBtn.addEventListener("click", () => {
    applyZoom("out");
});

screenPlusBtn.addEventListener("click", () => {
    applyZoom("in");
});

// ── On a phone: the quick bar under the picture and the ⋯ sheet ──
const handheldSheet = document.getElementById("handheld-sheet") as HTMLDialogElement;
const hhMoreBtn = document.getElementById("hh-more") as HTMLButtonElement;
let pausedBySheet = false;

function renderHandheldSheet() {
    const kind = emulator?.kind ?? "nes";
    const filterRow = document.getElementById("hh-filter")!;
    filterRow.replaceChildren(
        ...filterKeysForConsole(filterKeys, filters, kind).map((key) => {
            const button = document.createElement("button");
            button.type = "button";
            button.textContent = filters[key].name;
            button.setAttribute("aria-pressed", key === buttonFilterKey(filterSelection) ? "true" : "false");
            button.addEventListener("click", () => {
                filterUntouched = false;
                chooseFilter(key);
                updateFilterToggleButtonLabel();
                renderHandheldSheet();
            });
            return button;
        })
    );
    const paletteRow = document.getElementById("hh-palette") as HTMLButtonElement;
    paletteRow.hidden = !hasPalettes();
    document.getElementById("hh-palette-name")!.textContent = hasPalettes() ? paletteInUse().replace(/^Palette: /, "") : "";
    (document.getElementById("hh-volume") as HTMLInputElement).value = String(volumePercent);
}

function openHandheldSheet() {
    renderHandheldSheet();
    pausedBySheet = running && !shownPaused();
    if (pausedBySheet) pauseResume();
    handheldSheet.showModal();
    hhMoreBtn.setAttribute("aria-expanded", "true");
}

/**
 * Leaves the sheet for a panel that keeps the game paused (Settings, Keys and controls): the
 * sheet's pause is handed over, since the sheet's own close comes later and would resume.
 */
function leaveSheetKeepingPause(): boolean {
    const handover = pausedBySheet;
    pausedBySheet = false;
    closeHandheldSheet();
    return handover;
}

/** Leaves the sheet resuming at once, before an action that restarts or changes the game. */
function leaveSheetResuming() {
    const resume = pausedBySheet && running && paused;
    pausedBySheet = false;
    closeHandheldSheet();
    if (resume) pauseResume();
}

function closeHandheldSheet() {
    if (handheldSheet.open) handheldSheet.close();
}

handheldSheet.addEventListener("close", () => {
    hhMoreBtn.setAttribute("aria-expanded", "false");
    handheldSheet.style.transform = "";
    if (pausedBySheet && running && paused) pauseResume();
    pausedBySheet = false;
});
// As drawn, the sheet is dragged down by its handle to close; a short drag springs back.
const sheetGrab = handheldSheet.querySelector(".hh-grab") as HTMLElement;
let sheetDragFrom: number | null = null;
sheetGrab.addEventListener("pointerdown", (event) => {
    sheetDragFrom = event.clientY;
    sheetGrab.setPointerCapture(event.pointerId);
});
sheetGrab.addEventListener("pointermove", (event) => {
    if (sheetDragFrom === null) return;
    handheldSheet.style.transform = `translateY(${Math.max(0, event.clientY - sheetDragFrom)}px)`;
});
const endSheetDrag = (event: PointerEvent) => {
    if (sheetDragFrom === null) return;
    const dy = event.clientY - sheetDragFrom;
    sheetDragFrom = null;
    if (sheetDragCloses(dy)) closeHandheldSheet();
    else handheldSheet.style.transform = "";
};
sheetGrab.addEventListener("pointerup", endSheetDrag);
sheetGrab.addEventListener("pointercancel", endSheetDrag);
// A tap on the dimmed picture closes the sheet. The backdrop and the sheet's own padding both
// report the sheet as their target, so only a tap outside its box counts.
handheldSheet.addEventListener("click", (event) => {
    if (event.target !== handheldSheet) return;
    const box = handheldSheet.getBoundingClientRect();
    const inside = event.clientX >= box.left && event.clientX <= box.right && event.clientY >= box.top && event.clientY <= box.bottom;
    if (!inside) closeHandheldSheet();
});
document.getElementById("hh-pause")!.addEventListener("click", barPauseResume);
for (const [id, action] of [["hh-save", saveStateAction], ["hh-load", loadStateAction]] as const) {
    const button = document.getElementById(id)!;
    button.addEventListener("click", () => {
        // Not offered for this console: the tap says why instead.
        if (button.getAttribute("aria-disabled") === "true") {
            toastOverlay.show(playLocked() ? PLAY_LOCKED : (saveStateUnavailableReason ?? ""));
            return;
        }
        void action();
    });
}
hhMoreBtn.addEventListener("click", openHandheldSheet);
document.getElementById("hh-reset")!.addEventListener("click", () => {
    leaveSheetResuming();
    void resetAction();
});
document.getElementById("hh-hard-reset")!.addEventListener("click", () => {
    leaveSheetResuming();
    void hardResetAction();
});
document.getElementById("hh-fullscreen")!.addEventListener("click", () => {
    leaveSheetResuming();
    void toggleScreenFullscreen();
});
document.getElementById("hh-eject")!.addEventListener("click", () => {
    if (!mayLeaveGameForNetplay()) return;
    pausedBySheet = false;
    closeHandheldSheet();
    stop();
});
// As on the desktop, Palette opens the short list; in the sheet the game is paused, and the chosen
// palette shows when it resumes.
{
    let sheetPaletteNames: string[] = [];
    let sheetPaletteOrder: string[] | null = null;
    createChoiceMenu({
        anchor: document.getElementById("hh-palette") as HTMLButtonElement,
        title: "Palette",
        choices: async () => {
            const listed = hasPalettes() ? await host.request({ type: "palettes" }) : [];
            const current = paletteInUse();
            sheetPaletteNames = listed.length ? stablePaletteOrder(sheetPaletteOrder, listed) : [];
            sheetPaletteOrder = sheetPaletteNames.length ? sheetPaletteNames : sheetPaletteOrder;
            return sheetPaletteNames.map((name) => ({ label: name.replace(/^Palette: /, ""), selected: name === current }));
        },
        onPick: (index) => {
            const name = sheetPaletteNames[index];
            if (!hasPalettes() || name === paletteInUse()) return;
            void host.request({ type: "paletteTo", name }).then(
                () => {
                    toastOverlay.show(paletteInUse());
                    void syncGbPaletteWithFilter(false);
                    rememberGbPalette();
                    updatePaletteButton();
                    renderHandheldSheet();
                },
                (error: unknown) => console.error("Could not change the palette:", error),
            );
        },
    });
}
document.getElementById("hh-volume")!.addEventListener("input", (event) => {
    if (!volumeSlider) return;
    volumeSlider.value = (event.target as HTMLInputElement).value;
    volumeSlider.dispatchEvent(new Event("input"));
});
document.getElementById("hh-settings")!.addEventListener("click", () => {
    const handover = leaveSheetKeepingPause();
    settingsPanel.open();
    if (handover) pausedBySettings = true;
});
document.getElementById("hh-help")!.addEventListener("click", () => {
    const handover = leaveSheetKeepingPause();
    openHelp();
    if (handover) pausedByHelp = true;
});

fullscreenBtn.addEventListener("click", async () => {
    await toggleScreenFullscreen();
});

// The Filter button opens the list of the running system's looks; F4 still steps through them.
createChoiceMenu({
    anchor: filterToggleBtn,
    title: () => `Filter · ${gameTitle(romMetadata?.name ?? "", emulator?.kind ?? "nes").system}`,
    footer: "Cycle with",
    footerKeys: ["F4"],
    choices: () => {
        const kind = emulator?.kind ?? "nes";
        return filterKeysForConsole(filterKeys, filters, kind).map((key) => ({
            label: filters[key].name,
            selected: key === buttonFilterKey(filterSelection),
            note: key === defaultFilterForConsole(kind) ? "default" : undefined,
        }));
    },
    onPick: (index) => {
        const key = filterKeysForConsole(filterKeys, filters, emulator?.kind ?? "nes")[index];
        if (!key || key === buttonFilterKey(filterSelection)) return;
        filterUntouched = false;
        chooseFilter(key);
        updateFilterToggleButtonLabel();
    },
});

// Reset is a split button: the button soft-resets, its arrow lists soft and hard reset.
createChoiceMenu({
    anchor: document.getElementById("reset-menu") as HTMLButtonElement,
    kind: "actions",
    footer: "Hard reset is the same as power off and on.",
    choices: () => [
        { label: "Soft reset", selected: false, keys: ["Ctrl", "R"] },
        { label: "Hard reset", selected: false, keys: ["⇧", "Ctrl", "R"] },
    ],
    // Picked from the list, the reset says which it was, since both leave the game running.
    onPick: (index) => {
        toastOverlay.show(index === 0 ? "Soft reset" : "Hard reset");
        void (index === 0 ? resetAction() : hardResetAction());
    },
});

saveStateBtn?.addEventListener("click", async () => {
    await saveStateAction();
});

loadStateBtn?.addEventListener("click", async () => {
    await loadStateAction();
});

function pollGamepad() {
    const gamepads = navigator.getGamepads ? navigator.getGamepads() : [];
    connectedGamepads = selectGamepads(gamepads);

    // The Nintendo 64 has one controller, with an analog stick: the first pad drives it whole.
    if (emulator?.kind === "n64") {
        const state = mapN64Gamepad(connectedGamepads[0] ?? null);
        applyN64Gamepad(hostInput, state, lastN64GamepadState);
        lastN64GamepadState = state;
        return;
    }

    // Apply first gamepad to controller 1
    if (connectedGamepads.length >= 1) {
        const state1 = mapStandardGamepadState(connectedGamepads[0]);
        applyGamepadState(state1, 1, lastGamepadState1);
        lastGamepadState1 = state1;
    }
    
    // Apply second gamepad to controller 2
    if (connectedGamepads.length >= 2) {
        const state2 = mapStandardGamepadState(connectedGamepads[1]);
        applyGamepadState(state2, 2, lastGamepadState2);
        lastGamepadState2 = state2;
    }
}

interface GamepadButtonState {
    a: boolean;
    b: boolean;
    x: boolean;
    y: boolean;
    select: boolean;
    start: boolean;
    up: boolean;
    down: boolean;
    left: boolean;
    right: boolean;
    l: boolean;
    r: boolean;
}

function applyGamepadState(state: GamepadButtonState, controller: number, lastState: GamepadButtonState) {
    if (!emulator) return;
    if (emulator.kind === "gba" && controller !== 1) return;
    const applyButton = (button: number, pressed: boolean) => {
        if (playPress(controller, button, pressed)) return;
        if (nes) {
            applyJoypadButtonIfAllowed(hostInput, controller, button, pressed);
        } else {
            hostInput.set_button(controller, button, pressed);
        }
    };
    const applySnesButton = (
        changed: boolean,
        pressed: boolean,
        snesButtonId: number,
        fallbackNesButton?: number
    ) => {
        if (!changed) return;

        // Playing together, a pad is a standard pad of the console being played.
        if (playing()) {
            if (emulator!.kind === "snes") playPress(controller, remapLegacySnesButtonId(snesButtonId), pressed);
            else if (fallbackNesButton !== undefined) playPress(controller, fallbackNesButton, pressed);
            return;
        }

        // The host tries an SNES pad in an NES port first, remaps the id for the SNES core (and
        // holds it back on a port a scope or mouse takes), else presses the NES fallback.
        host.post({ type: "snesPadButton", port: controller, legacyButton: snesButtonId, pressed, nesFallback: fallbackNesButton ?? null });
    };

    // Button mappings: [state key, SNES button ID, fallback NES button].
    // NES fallbacks follow the native frontend's positional convention:
    // south/west/north act as NES B and east as NES A. North-as-B also
    // covers NES replica pads that share the SNES replica's ids, whose B
    // button arrives as north through the shared SDL layout.
    const buttonMappings: Array<[keyof GamepadButtonState, number, number | undefined]> = [
        ["a", SNES_LEGACY_BUTTON.B, 1],        // South -> SNES B, NES B
        ["b", SNES_LEGACY_BUTTON.A, 0],        // East -> SNES A, NES A
        ["y", SNES_LEGACY_BUTTON.Y, 1],        // West -> SNES Y, NES B
        ["x", SNES_LEGACY_BUTTON.X, 1],        // North -> SNES X, NES B
        ["select", SNES_LEGACY_BUTTON.SELECT, 2],
        ["start", SNES_LEGACY_BUTTON.START, 3],
        ["up", SNES_LEGACY_BUTTON.UP, 4],
        ["down", SNES_LEGACY_BUTTON.DOWN, 5],
        ["left", SNES_LEGACY_BUTTON.LEFT, 6],
        ["right", SNES_LEGACY_BUTTON.RIGHT, 7],
    ];

    for (const [key, snesId, nesFallback] of buttonMappings) {
        applySnesButton(state[key] !== lastState[key], state[key], snesId, nesFallback);
    }

    if (emulator.kind === "gba") {
        if (state.l !== lastState.l) applyButton(8, state.l);
        if (state.r !== lastState.r) applyButton(9, state.r);
    } else {
        applySnesButton(state.l !== lastState.l, state.l, SNES_LEGACY_BUTTON.L);
        applySnesButton(state.r !== lastState.r, state.r, SNES_LEGACY_BUTTON.R);
    }
}

function resetGamepadState() {
    if (emulator?.kind === "n64") {
        applyN64Gamepad(hostInput, emptyN64GamepadState(), lastN64GamepadState);
    }
    lastN64GamepadState = emptyN64GamepadState();
    const emptyState = createEmptyGamepadState();
    applyGamepadState(emptyState, 1, lastGamepadState1);
    applyGamepadState(emptyState, 2, lastGamepadState2);
    lastGamepadState1 = createEmptyGamepadState();
    lastGamepadState2 = createEmptyGamepadState();
}

function onGamepadConnectionChanged() {
    updateConnectedGamepads();
    ensureWasmInitialized()
        .then(() => toastOverlay.show(gamepad_init_toast_message(true, connectedGamepads.length)))
        .catch(() => {});
}

window.addEventListener("gamepadconnected", () => {
    onGamepadConnectionChanged();
    if (running && !paused) {
        pollGamepad();
    }
});

window.addEventListener("gamepaddisconnected", () => {
    onGamepadConnectionChanged();
    resetGamepadState();
});

// Handle canvas resizing when entering/exiting fullscreen
document.addEventListener("fullscreenchange", () => {
    updateFullscreenButton();
    if (isInFullscreen()) {
        if (!isHandheldDevice()) {
            updateCanvasSizeForFullscreenViewport();
        }
        // Handheld fullscreen keeps the normal handheld layout; no canvas resize needed here.
    } else {
        if (isHandheldDevice()) {
            updateHandheldCanvasSize();
        } else {
            // Exited fullscreen - restore previous size
            updateCanvasSize(currentHeight);
        }
    }
    updateZoomButtonState();
});

// Re-fit canvas when viewport resizes while in fullscreen (e.g. orientation change)
window.addEventListener("resize", () => {
    if (isInFullscreen() && !isHandheldDevice()) {
        updateCanvasSizeForFullscreenViewport();
        updateZoomButtonState();
        return;
    }

    if (isHandheldDevice()) {
        updateHandheldOrientation();
        updateHandheldCanvasSize();
    }

    updateZoomButtonState();
});

window.addEventListener("orientationchange", () => {
    if (isHandheldDevice()) {
        updateHandheldOrientation();
        updateHandheldCanvasSize();
    }
});
