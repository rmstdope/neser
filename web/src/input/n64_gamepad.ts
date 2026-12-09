/**
 * The Nintendo 64 controller on a browser gamepad (nr-yjxh.3), laid out as the desktop does
 * (`frontends::native::gamepad`): the left stick is the analog stick by any amount, the right
 * stick presses the C buttons, the bottom face button is A, the left one B, the left trigger Z,
 * the bumpers L and R. The top and right face buttons and the right trigger do nothing.
 */
import { rawButtonLayoutFor } from "./gamepad";

/** A left stick inside this is at rest; smaller pushes are noise. */
const STICK_DEAD_ZONE = 0.1;
/** The right stick presses a C button past this. */
const C_THRESHOLD = 0.5;
/** Standard mapping: the left trigger. */
const LEFT_TRIGGER = 6;

/** The controller ids of `n64::console::button_id`. */
const ID = { A: 0, B: 1, Z: 2, START: 3, D_UP: 4, D_DOWN: 5, D_LEFT: 6, D_RIGHT: 7, L: 8, R: 9, C_UP: 10, C_DOWN: 11, C_LEFT: 12, C_RIGHT: 13 } as const;

export interface N64Buttons {
    a: boolean;
    b: boolean;
    z: boolean;
    l: boolean;
    r: boolean;
    start: boolean;
    dUp: boolean;
    dDown: boolean;
    dLeft: boolean;
    dRight: boolean;
    cUp: boolean;
    cDown: boolean;
    cLeft: boolean;
    cRight: boolean;
}

export interface N64GamepadState {
    buttons: N64Buttons;
    /** The analog stick, each axis from -1 to 1, up and right positive. */
    stick: { x: number; y: number };
}

/** What `WasmN64` takes. */
export interface N64Controller {
    set_button(controller: number, button: number, pressed: boolean): void;
    set_stick(x: number, y: number): void;
}

export function emptyN64GamepadState(): N64GamepadState {
    return {
        buttons: { a: false, b: false, z: false, l: false, r: false, start: false, dUp: false, dDown: false, dLeft: false, dRight: false, cUp: false, cDown: false, cLeft: false, cRight: false },
        stick: { x: 0, y: 0 },
    };
}

const rest = (value: number | undefined): number => (value === undefined || Math.abs(value) < STICK_DEAD_ZONE ? 0 : value);

export function mapN64Gamepad(gamepad: Gamepad | null): N64GamepadState {
    if (!gamepad) return emptyN64GamepadState();
    const layout = rawButtonLayoutFor(gamepad);
    const down = (index: number) => Boolean(gamepad.buttons[index]?.pressed);
    const axes = gamepad.axes;
    // The browser's y axes grow downward; the controller's grow upward.
    const rightX = axes[2] ?? 0;
    const rightY = -(axes[3] ?? 0);
    return {
        buttons: {
            a: down(layout.a),
            b: down(layout.y),
            z: gamepad.mapping === "standard" && down(LEFT_TRIGGER),
            l: down(layout.l),
            r: down(layout.r),
            start: down(layout.start),
            dUp: down(12),
            dDown: down(13),
            dLeft: down(14),
            dRight: down(15),
            cUp: rightY > C_THRESHOLD,
            cDown: rightY < -C_THRESHOLD,
            cLeft: rightX < -C_THRESHOLD,
            cRight: rightX > C_THRESHOLD,
        },
        stick: { x: rest(axes[0]) || 0, y: -rest(axes[1]) || 0 },
    };
}

const BUTTON_IDS: readonly [keyof N64Buttons, number][] = [
    ["a", ID.A], ["b", ID.B], ["z", ID.Z], ["start", ID.START],
    ["dUp", ID.D_UP], ["dDown", ID.D_DOWN], ["dLeft", ID.D_LEFT], ["dRight", ID.D_RIGHT],
    ["l", ID.L], ["r", ID.R],
    ["cUp", ID.C_UP], ["cDown", ID.C_DOWN], ["cLeft", ID.C_LEFT], ["cRight", ID.C_RIGHT],
];

/** Sends the controller `state` differs from `last` in: the buttons that changed, then the stick if it moved. */
export function applyN64Gamepad(inst: N64Controller, state: N64GamepadState, last: N64GamepadState): void {
    for (const [name, id] of BUTTON_IDS) {
        if (state.buttons[name] !== last.buttons[name]) inst.set_button(1, id, state.buttons[name]);
    }
    if (state.stick.x !== last.stick.x || state.stick.y !== last.stick.y) inst.set_stick(state.stick.x, state.stick.y);
}
