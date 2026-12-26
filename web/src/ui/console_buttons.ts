import { CONSOLES, type ConsoleKind } from "../console/consoles";

/**
 * Appends one button per console to a group, named by the console table: `data-system` in the
 * library's filter, `data-console` in Settings' keyboard list.
 */
export function appendConsoleButtons(group: HTMLElement, key: "system" | "console", kinds: readonly ConsoleKind[]): void {
    group.append(
        ...kinds.map((kind) => {
            const button = document.createElement("button");
            button.type = "button";
            button.dataset[key] = kind;
            button.setAttribute("aria-pressed", "false");
            button.textContent = CONSOLES[kind].label;
            return button;
        })
    );
}
