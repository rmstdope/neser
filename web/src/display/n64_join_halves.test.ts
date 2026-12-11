/**
 * @vitest-environment jsdom
 */
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

import { N64_JOIN_HALVES_STORAGE_KEY, readN64JoinHalves, writeN64JoinHalves } from "./n64_join_halves";

const webDir = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const page = () => new DOMParser().parseFromString(readFileSync(resolve(webDir, "index.html"), "utf8"), "text/html");

function memoryStorage(): Storage {
    const items = new Map<string, string>();
    return {
        get length() {
            return items.size;
        },
        clear: () => items.clear(),
        getItem: (key) => items.get(key) ?? null,
        key: (i) => [...items.keys()][i] ?? null,
        removeItem: (key) => void items.delete(key),
        setItem: (key, value) => void items.set(key, value),
    };
}

describe("Join picture halves", () => {
    it("Given a first visit, When reading the switch, Then the halves are joined", () => {
        expect(readN64JoinHalves(memoryStorage())).toBe(true);
        expect(readN64JoinHalves(null)).toBe(true);
    });

    it("Given the switch turned off, When reading it back, Then it stays off in this browser", () => {
        const storage = memoryStorage();
        writeN64JoinHalves(storage, false);
        expect(storage.getItem(N64_JOIN_HALVES_STORAGE_KEY)).toBe("off");
        expect(readN64JoinHalves(storage)).toBe(false);
        writeN64JoinHalves(storage, true);
        expect(readN64JoinHalves(storage)).toBe(true);
    });

    it("Given storage that throws, When reading and writing, Then the halves are joined and nothing breaks", () => {
        const refusing = {
            getItem: () => {
                throw new Error("denied");
            },
            setItem: () => {
                throw new Error("denied");
            },
        };
        expect(readN64JoinHalves(refusing)).toBe(true);
        expect(() => writeN64JoinHalves(refusing, false)).not.toThrow();
    });

    it("Given Settings › General, When reading it, Then the Nintendo 64 group comes first with the switch and the words as agreed", () => {
        const doc = page();
        const general = doc.getElementById("settings-tab-general")!;
        const first = general.querySelector(".settings-group")!;
        expect(first.querySelector(".settings-group-title")!.textContent).toBe("Nintendo 64");
        const toggle = first.querySelector("#settings-n64-join-halves") as HTMLInputElement;
        expect(toggle.type).toBe("checkbox");
        expect(doc.querySelector('label[for="settings-n64-join-halves"]')!.textContent).toBe("Join picture halves");
        expect(first.querySelector(".settings-hint")!.textContent).toBe(
            "Some games draw a sharp picture in two halves. Joined, it is steady and every detail shows, but moving things can show fine teeth at their edges. Off, each half shows as it comes, and the picture can flicker.",
        );
    });
});
