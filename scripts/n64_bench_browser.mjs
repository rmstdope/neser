// The browser half of `n64_bench` (nr-99pa.1). `n64_bench` runs it; it is not meant to be run
// by hand, and it does no arithmetic: the Rust side turns its times and samples into the report.
//
//   node scripts/n64_bench_browser.mjs build
//       Builds the web build into target/n64-bench/pkg as `pnpm run build:wasm` does, except that
//       wasm-opt keeps the function names (-g), so the profile can say which part of the console
//       each sample was in, and keeps the bus's run_rsp out of line, as the native build does.
//
//   node scripts/n64_bench_browser.mjs run --chrome <path> --rom <file> --scene <name>
//       Opens a hidden Chrome, boots the cartridge in the page, then plays the scene a console
//       second at a time with the profiler sampling every millisecond. Prints one JSON line per
//       console second, {"second": n}, then {"times": [host seconds per console second],
//       "samples": [[function, samples], ...]}, or {"error": "..."} if it could not.
//
// Nothing is served over the network: the page, the build and the cartridge are answered from
// disk through Playwright's routing, so no port is taken.

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const PKG = join(ROOT, "target", "n64-bench", "pkg");
const ORIGIN = "http://n64-bench.invalid";

const PAGE = `<!DOCTYPE html>
<html><head><meta charset="utf-8"><title>n64_bench</title></head><body>
<script type="module">
import init, { WasmN64Scene } from "/pkg/neser.js";
await init({ module_or_path: "/pkg/neser_bg.wasm" });
let scene = null;
window.n64Bench = {
    async load(name) {
        const rom = new Uint8Array(await (await fetch("/rom")).arrayBuffer());
        scene = new WasmN64Scene(rom, name);
        return scene.console_seconds();
    },
    runSecond() {
        const began = performance.now();
        scene.run_second();
        return (performance.now() - began) / 1000;
    },
};
window.n64BenchReady = true;
</script></body></html>`;

function build() {
    const run = (file, args, env = process.env) =>
        execFileSync(file, args, { cwd: ROOT, stdio: ["ignore", "ignore", "inherit"], env });
    const env = { ...process.env };
    delete env.RUSTUP_TOOLCHAIN;
    run(
        "cargo",
        [
            "build",
            "--profile",
            "wasm-release",
            "--target",
            "wasm32-unknown-unknown",
            "--no-default-features",
            "--features",
            "wasm",
        ],
        env,
    );
    const bindgen = execFileSync("sh", ["scripts/find_wasm_bindgen.sh"], { cwd: ROOT })
        .toString()
        .trim();
    run(bindgen, [
        "target/wasm32-unknown-unknown/wasm-release/neser.wasm",
        "--out-dir",
        PKG,
        "--target",
        "web",
        "--omit-default-module-path",
    ]);
    const wasmOpt = join(ROOT, "node_modules", ".bin", "wasm-opt");
    const wasm = join(PKG, "neser_bg.wasm");
    // -g keeps the names. Binaryen does not honour Rust's #[inline(never)], and inlined the bus's
    // run_rsp into the run tick, hiding the RSP's time in the glue; kept out of line, as the
    // native build keeps it, the RSP has its own frame (one call per RSP slice).
    run(wasmOpt, ["--no-inline=*run_rsp*", "-O3", "-g", wasm, "-o", wasm]);
}

function option(args, name) {
    const at = args.indexOf(name);
    if (at < 0 || at + 1 >= args.length) throw new Error(`${name} is needed`);
    return args[at + 1];
}

function say(message) {
    process.stdout.write(`${JSON.stringify(message)}\n`);
}

/** Self samples per function, leaving out the time the page was idle. */
function samplesByFunction(profile) {
    const nameOf = new Map(profile.nodes.map((node) => [node.id, node.callFrame.functionName]));
    const counts = new Map();
    for (const id of profile.samples) {
        const name = nameOf.get(id) || "(anonymous)";
        if (name === "(idle)" || name === "(program)") continue;
        counts.set(name, (counts.get(name) || 0) + 1);
    }
    return [...counts.entries()];
}

async function play(args) {
    const chrome = option(args, "--chrome");
    const rom = readFileSync(option(args, "--rom"));
    const scene = option(args, "--scene");
    const browser = await chromium.launch({ executablePath: chrome, headless: true });
    try {
        const page = await browser.newPage();
        await page.route(`${ORIGIN}/**`, (route) => {
            const path = new URL(route.request().url()).pathname;
            if (path === "/") {
                return route.fulfill({ contentType: "text/html", body: PAGE });
            }
            if (path === "/rom") {
                return route.fulfill({ contentType: "application/octet-stream", body: rom });
            }
            if (path.startsWith("/pkg/")) {
                const file = path.slice("/pkg/".length);
                const contentType = file.endsWith(".wasm")
                    ? "application/wasm"
                    : "text/javascript";
                return route.fulfill({ contentType, body: readFileSync(join(PKG, file)) });
            }
            return route.fulfill({ status: 404, body: "" });
        });
        let crashed = null;
        page.on("pageerror", (error) => {
            crashed = error.message;
        });
        await page.goto(`${ORIGIN}/`);
        await page.waitForFunction(() => window.n64BenchReady === true || null, null, {
            timeout: 60_000,
        });
        const seconds = await page.evaluate((name) => window.n64Bench.load(name), scene);
        const cdp = await page.context().newCDPSession(page);
        await cdp.send("Profiler.enable");
        await cdp.send("Profiler.setSamplingInterval", { interval: 1000 });
        await cdp.send("Profiler.start");
        const times = [];
        for (let second = 1; second <= seconds; second++) {
            times.push(await page.evaluate(() => window.n64Bench.runSecond()));
            say({ second });
        }
        const { profile } = await cdp.send("Profiler.stop");
        if (crashed) throw new Error(crashed);
        say({ times, samples: samplesByFunction(profile) });
    } finally {
        await browser.close();
    }
}

const [command, ...args] = process.argv.slice(2);
try {
    if (command === "build") {
        build();
    } else if (command === "run") {
        await play(args);
    } else {
        throw new Error("usage: n64_bench_browser.mjs build | run --chrome <path> --rom <file> --scene <name>");
    }
} catch (error) {
    const message = String(error?.message ?? error).split("\n")[0];
    if (command === "run") say({ error: message });
    else console.error(message);
    process.exit(1);
}
