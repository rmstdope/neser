import { expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const app = readFileSync(join(__dirname, "app.ts"), "utf8");

// nr-nbhp: the debugger's hold is read from the controls (top bar Resume/Pause, the debugger's
// Continue/Pause), never from a message line under the game. setStatus drops every non-error
// message, so calls that write these words only pretend to say them.
it("the app writes neither 'Debugger paused' nor 'Running...' to the status line", () => {
    expect(app).not.toMatch(/setStatus\(\s*["'`]Debugger paused["'`]/);
    expect(app).not.toMatch(/setStatus\(\s*["'`]Running\.\.\.["'`]/);
});
