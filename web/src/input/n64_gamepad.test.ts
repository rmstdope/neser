import { describe, expect, it } from "vitest";

import { applyN64Gamepad, emptyN64GamepadState, mapN64Gamepad, type N64Controller } from "./n64_gamepad";

/** A standard-mapped pad with `pressed` buttons down and `axes` as given. */
function pad(pressed: number[] = [], axes: number[] = [0, 0, 0, 0]): Gamepad {
    const buttons = Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i), touched: false, value: 0 }));
    return { buttons, axes, mapping: "standard", id: "test pad", connected: true } as unknown as Gamepad;
}

const held = (state: ReturnType<typeof mapN64Gamepad>) =>
    Object.entries(state.buttons).filter(([, on]) => on).map(([name]) => name);

describe("mapN64Gamepad", () => {
    it("presses A on the bottom button, B on the left, Z on the left trigger, L and R on the bumpers, Start on Start, the D-pad on the D-pad", () => {
        const only = (index: number) => held(mapN64Gamepad(pad([index])));
        expect(only(0)).toEqual(["a"]);
        expect(only(2)).toEqual(["b"]);
        expect(only(6)).toEqual(["z"]);
        expect(only(4)).toEqual(["l"]);
        expect(only(5)).toEqual(["r"]);
        expect(only(9)).toEqual(["start"]);
        expect(only(12)).toEqual(["dUp"]);
        expect(only(13)).toEqual(["dDown"]);
        expect(only(14)).toEqual(["dLeft"]);
        expect(only(15)).toEqual(["dRight"]);
    });

    it("does nothing on the top and right face buttons and the right trigger", () => {
        for (const index of [1, 3, 7]) expect(held(mapN64Gamepad(pad([index])))).toEqual([]);
    });

    it("moves the analog stick by the amount the left stick is pushed, up positive, and not inside the dead zone", () => {
        expect(mapN64Gamepad(pad([], [0.5, -0.25, 0, 0])).stick).toEqual({ x: 0.5, y: 0.25 });
        expect(mapN64Gamepad(pad([], [0.05, -0.09, 0, 0])).stick).toEqual({ x: 0, y: 0 });
        expect(held(mapN64Gamepad(pad([], [1, 1, 0, 0])))).toEqual([]);
    });

    it("presses the C buttons with the right stick past half way", () => {
        const c = (x: number, y: number) => held(mapN64Gamepad(pad([], [0, 0, x, y])));
        expect(c(0, -0.8)).toEqual(["cUp"]);
        expect(c(0, 0.8)).toEqual(["cDown"]);
        expect(c(-0.8, 0)).toEqual(["cLeft"]);
        expect(c(0.8, 0)).toEqual(["cRight"]);
        expect(c(0.3, 0.3)).toEqual([]);
    });

    it("reads no pad as everything released", () => {
        expect(mapN64Gamepad(null)).toEqual(emptyN64GamepadState());
    });
});

describe("applyN64Gamepad", () => {
    it("sends only what changed, to the one controller", () => {
        const calls: string[] = [];
        const inst: N64Controller = {
            set_button: (controller, button, pressed) => calls.push(`button ${controller} ${button} ${pressed}`),
            set_stick: (x, y) => calls.push(`stick ${x} ${y}`),
        };
        const first = mapN64Gamepad(pad([0], [0.5, 0, 0, -0.9]));
        applyN64Gamepad(inst, first, emptyN64GamepadState());
        expect(calls).toEqual(["button 1 0 true", "button 1 10 true", "stick 0.5 0"]);
        calls.length = 0;
        applyN64Gamepad(inst, first, first);
        expect(calls).toEqual([]);
        applyN64Gamepad(inst, emptyN64GamepadState(), first);
        expect(calls).toEqual(["button 1 0 false", "button 1 10 false", "stick 0 0"]);
    });
});
