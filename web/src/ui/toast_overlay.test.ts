/**
 * @vitest-environment jsdom
 */
import { expect, it } from "vitest";
import { createToastOverlay, createToastContainer, drainNesToasts } from "./toast_overlay";

function createMockContainer() {
    const children: any[] = [];
    return {
        children,
        appendChild(node: any) {
            children.push(node);
        },
        removeChild(node: any) {
            const index = children.indexOf(node);
            if (index >= 0) {
                children.splice(index, 1);
            }
        }
    };
}

it("createToastContainer mounts toast host in provided element", () => {
    const host = {
        children: [] as any[],
        appendChild(node: any) {
            this.children.push(node);
        }
    };
    const originalDocument = globalThis.document;
    globalThis.document = {
        createElement() {
            return { className: "", children: [] };
        }
    } as any;

    const container = createToastContainer(host as any);

    globalThis.document = originalDocument;
    expect(container.className).toBe("neser-toast-container");
    expect(host.children.length).toBe(1);
    expect(host.children[0]).toBe(container);
});

it("createToastOverlay show appends and auto-removes toast", () => {
    const container = createMockContainer();
    let scheduledCallback: (() => void) | null = null;
    let scheduledDelay = 0;

    const overlay = createToastOverlay({
        container,
        createNode: (message: string) => ({ textContent: message }),
        schedule: (callback: () => void, delayMs: number) => {
            scheduledCallback = callback;
            scheduledDelay = delayMs;
            return 1;
        },
        durationMs: 1200
    } as any);

    overlay.show("Cartridge loaded: mario.nes");

    expect(container.children.length).toBe(1);
    expect(container.children[0].textContent).toBe("Cartridge loaded: mario.nes");
    expect(scheduledDelay).toBe(1200);

    scheduledCallback!();
    expect(container.children.length).toBe(0);
});

it("createToastOverlay showMany preserves order", () => {
    const container = createMockContainer();

    const overlay = createToastOverlay({
        container,
        createNode: (message: string) => ({ textContent: message }),
        schedule: () => 1,
        durationMs: 1
    } as any);

    overlay.showMany([
        "Gamepad found: using 1 gamepad",
        "Cartridge loaded: mario.nes",
        "Emulator timing: PAL"
    ]);

    expect(
        container.children.map((node: any) => node.textContent)
    ).toEqual([
        "Gamepad found: using 1 gamepad",
        "Cartridge loaded: mario.nes",
        "Emulator timing: PAL"
    ]);
});

it("drainNesToasts forwards drained messages to overlay", () => {
    const seen: string[] = [];
    const overlay = {
        showMany(messages: string[]) {
            seen.push(...messages);
        }
    };
    const nes = {
        drain_toasts() {
            return ["Cartridge load failed: bad.nes", { toString: () => "Emulator timing: PAL" }];
        }
    };

    drainNesToasts(nes as any, overlay as any);

    expect(seen).toEqual(["Cartridge load failed: bad.nes", "Emulator timing: PAL"]);
});

it("drainNesToasts is a no-op when nes is null", () => {
    let called = false;
    const overlay = {
        showMany(_messages: string[]) {
            called = true;
        }
    };

    drainNesToasts(null, overlay as any);

    expect(called).toBe(false);
});

it("drainNesToasts is a no-op when nes is undefined", () => {
    let called = false;
    const overlay = {
        showMany(_messages: string[]) {
            called = true;
        }
    };

    // Intentionally pass undefined NES instance
    drainNesToasts(undefined as any, overlay as any);

    expect(called).toBe(false);
});

it("shows a toast for the time it is given, and dismisses it at once when asked (nr-ayk5.7)", () => {
    const container = createMockContainer();
    const scheduled: { callback: () => void; delayMs: number }[] = [];
    const overlay = createToastOverlay({
        container,
        createNode: (message: string) => ({ textContent: message }),
        schedule: (callback: () => void, delayMs: number) => {
            scheduled.push({ callback, delayMs });
            return scheduled.length;
        },
        durationMs: 3000
    } as any);

    const dismiss = overlay.show("Both games run a little slower.", 5000);
    expect(scheduled[0].delayMs).toBe(5000);
    expect(container.children.length).toBe(1);
    dismiss();
    expect(container.children.length).toBe(0);
    // Its own timer coming later, or a second dismiss, finds nothing to remove.
    scheduled[0].callback();
    dismiss();
    expect(container.children.length).toBe(0);
});

it("shows a heading as a bold first line over the message (nr-tszf)", () => {
    const container = document.createElement("div");
    const overlay = createToastOverlay({ container, schedule: () => 0 });
    overlay.show("The reason.", undefined, "Game can't start.");
    const node = container.firstElementChild!;
    expect(node.querySelector("b")!.textContent).toBe("Game can't start.");
    expect(node.textContent).toBe("Game can't start.The reason.");
});
