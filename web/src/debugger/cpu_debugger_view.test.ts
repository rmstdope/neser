import { describe, expect, it } from "vitest";
import { letGameRun, setAsideForSharedGame, type CpuPanelCore } from "./cpu_debugger_view";

/** A core whose debugger is closed with a run-to still on its way, as after Run to IRQ. */
class RunningToCore implements CpuPanelCore {
    calls: string[] = [];
    is_debugger_open() { return false; }
    debugger_open() { this.calls.push("open"); }
    debugger_continue() { this.calls.push("continue"); }
    debugger_step_over() {}
    debugger_step_into() {}
    debugger_take_stop() { return false; }
    debugger_restore_text(text: string) { this.calls.push(`restore "${text}"`); }
}

describe("letting a game go from its CPU debugger", () => {
    it("gives up a run-to or step over on its way even though the panel is closed", () => {
        const core = new RunningToCore();
        letGameRun(core);
        expect(core.calls).toEqual(["continue"]);
    });

    it("for a game shared by playing together, also sets every kept breakpoint aside", () => {
        const core = new RunningToCore();
        setAsideForSharedGame(core);
        expect(core.calls).toEqual(["continue", 'restore ""']);
    });
});
