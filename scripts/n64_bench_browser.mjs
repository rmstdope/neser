// The browser half of `n64_bench` (nr-99pa.1). `n64_bench` runs it; it is not meant to be run
// by hand, and it does no arithmetic: the Rust side turns its times and samples into the report.
// `n64_bench` carries this file in its binary and feeds it to `node --input-type=module -` from
// the repository root, so a saved build keeps its own (nr-yt7b). Every command takes
// `--pkg <dir>`, the folder of the web build to make or play.
//
//   build --framed <name,...>
//       Builds the web build into the folder as `pnpm run build:wasm` does, except that
//       wasm-opt keeps the function names (-g), so the profile can say which part of the console
//       each sample was in, and keeps the named functions out of line. Then prints the built
//       wasm's function map, in which `n64_bench` checks that each has a frame.
//
//   run --chrome <path> --rom <file> --scene <name>
//       Opens a hidden Chrome, boots the cartridge in the page, then plays the scene a console
//       second at a time with the profiler sampling every millisecond. Prints one JSON line per
//       console second, {"second": n}, then {"times": [host seconds per console second],
//       "samples": [[function, samples], ...]}, or {"error": "..."} if it could not.
//
//   rsp --chrome <path> --tasks <file> --chunks <n>
//       Replays a scene's recorded RSP tasks (nr-99pa.3) in the page, in <n> chunks, each checked
//       and timed by the same Rust as natively. Prints {"task": n} as each chunk starts, then
//       {"total": host seconds, "vector": [[name, count, host seconds each], ...]}, or
//       {"mismatch": index} if a task did not end as it did in the scene, or {"error": "..."}.
//
// Nothing is served over the network: the page, the build and the cartridge are answered from
// disk through Playwright's routing, so no port is taken.

import { execFileSync } from "node:child_process";
import { closeSync, openSync, readFileSync, readSync, statSync } from "node:fs";
import { join } from "node:path";
import { chromium } from "@playwright/test";

// Read from standard input, the script has no file of its own to find the repository by.
const ROOT = process.cwd();
const ORIGIN = "http://n64-bench.invalid";

const PAGE = `<!DOCTYPE html>
<html><head><meta charset="utf-8"><title>n64_bench</title></head><body>
<script type="module">
import init, { WasmN64RspReplay, WasmN64Scene } from "/pkg/neser.js";
await init({ module_or_path: "/pkg/neser_bg.wasm" });
let scene = null;
let replay = null;
window.n64Bench = {
    async loadTasks(size, pieces) {
        const bytes = new Uint8Array(size);
        let at = 0;
        for (let piece = 0; piece < pieces; piece++) {
            const part = new Uint8Array(await (await fetch("/tasks/" + piece)).arrayBuffer());
            bytes.set(part, at);
            at += part.length;
        }
        replay = new WasmN64RspReplay(bytes);
        return replay.tasks();
    },
    timeTasks(from, to) {
        const seconds = replay.time_tasks(from, to);
        return Number.isNaN(seconds) ? { mismatch: replay.mismatch() } : { seconds };
    },
    timeVectorInstructions() {
        return JSON.parse(replay.time_vector_instructions());
    },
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

function build(args) {
    const pkg = option(args, "--pkg");
    const framed = option(args, "--framed").split(",");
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
        pkg,
        "--target",
        "web",
        "--omit-default-module-path",
    ]);
    const wasmOpt = join(ROOT, "node_modules", ".bin", "wasm-opt");
    const wasm = join(pkg, "neser_bg.wasm");
    // -g keeps the names. Binaryen does not honour Rust's #[inline(never)], and a function it
    // inlines has no frame for the profile to find: its time is counted as its caller's. Which
    // functions those are is `bench::FRAMED`'s to say.
    const keep = framed.map((name) => `--no-inline=*${name}*`);
    run(wasmOpt, [...keep, "-O3", "-g", wasm, "-o", wasm]);
    execFileSync(wasmOpt, ["--print-function-map", wasm, "-o", "/dev/null"], {
        stdio: ["ignore", "inherit", "inherit"],
    });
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

/** A recording is answered in pieces this large: one response of 100 MB or more closes Chrome. */
const PIECE = 16 * 1024 * 1024;

/**
 * Opens the page in a hidden Chrome, with `files` (path -> file on disk) answered beside the
 * build, and runs `use(page)`; a page error is thrown once `use` returns. `/tasks/<n>` answers
 * the n-th piece of the `/tasks` file.
 */
async function withPage(chrome, pkg, files, use) {
    const browser = await chromium.launch({ executablePath: chrome, headless: true });
    try {
        const page = await browser.newPage();
        await page.route(`${ORIGIN}/**`, (route) => {
            const path = new URL(route.request().url()).pathname;
            if (path === "/") {
                return route.fulfill({ contentType: "text/html", body: PAGE });
            }
            if (files[path]) {
                return route.fulfill({ contentType: "application/octet-stream", path: files[path] });
            }
            const piece = /^\/tasks\/(\d+)$/.exec(path);
            if (piece && files["/tasks"]) {
                const at = Number(piece[1]) * PIECE;
                const body = readPiece(files["/tasks"], at, PIECE);
                return route.fulfill({ contentType: "application/octet-stream", body });
            }
            if (path.startsWith("/pkg/")) {
                const file = path.slice("/pkg/".length);
                const contentType = file.endsWith(".wasm")
                    ? "application/wasm"
                    : "text/javascript";
                return route.fulfill({ contentType, body: readFileSync(join(pkg, file)) });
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
        await use(page);
        if (crashed) throw new Error(crashed);
    } finally {
        await browser.close();
    }
}

async function play(args) {
    const chrome = option(args, "--chrome");
    const files = { "/rom": option(args, "--rom") };
    const scene = option(args, "--scene");
    await withPage(chrome, option(args, "--pkg"), files, async (page) => {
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
        say({ times, samples: samplesByFunction(profile) });
    });
}

/** `length` bytes of `file` from `at`, or fewer at its end. */
function readPiece(file, at, length) {
    const fd = openSync(file, "r");
    try {
        const buffer = Buffer.alloc(length);
        const read = readSync(fd, buffer, 0, length, at);
        return buffer.subarray(0, read);
    } finally {
        closeSync(fd);
    }
}

async function replayTasks(args) {
    const chrome = option(args, "--chrome");
    const file = option(args, "--tasks");
    const chunks = Number(option(args, "--chunks"));
    const bytes = statSync(file).size;
    // The page asks for it in pieces (see PIECE).
    await withPage(chrome, option(args, "--pkg"), { "/tasks": file }, async (page) => {
        const tasks = await page.evaluate(
            ([s, p]) => window.n64Bench.loadTasks(s, p),
            [bytes, Math.ceil(bytes / PIECE)],
        );
        const size = Math.max(1, Math.ceil(tasks / chunks));
        let total = 0;
        for (let from = 0; from < tasks; from += size) {
            say({ task: from + 1 });
            const to = Math.min(from + size, tasks);
            const timed = await page.evaluate(([f, t]) => window.n64Bench.timeTasks(f, t), [
                from,
                to,
            ]);
            if (timed.mismatch !== undefined) {
                say({ mismatch: timed.mismatch });
                return;
            }
            total += timed.seconds;
        }
        const vector = await page.evaluate(() => window.n64Bench.timeVectorInstructions());
        say({ total, vector });
    });
}

const [command, ...args] = process.argv.slice(2);
try {
    if (command === "build") {
        build(args);
    } else if (command === "run") {
        await play(args);
    } else if (command === "rsp") {
        await replayTasks(args);
    } else {
        throw new Error(
            "usage: n64_bench_browser.mjs (build --framed <name,...> | run --chrome <path> --rom <file> --scene <name> | rsp --chrome <path> --tasks <file> --chunks <n>) --pkg <dir>",
        );
    }
} catch (error) {
    const message = String(error?.message ?? error).split("\n")[0];
    if (command === "run" || command === "rsp") say({ error: message });
    else console.error(message);
    process.exit(1);
}
