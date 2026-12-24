// Conformance tests need the engine binary before the Rust and frontend checks run in parallel.
import { resolve } from "node:path";

type Step = { name: string; cmd: string[]; cwd?: string; env?: Record<string, string> };
type Proc = ReturnType<typeof Bun.spawn>;

const root = resolve(import.meta.dir, "..");
const shownLines = 150;
// Conformance tests drive target/debug/drift-engined, so it is built before anything runs against it.
const build: Step = { name: "build drift-engined", cmd: ["cargo", "build", "-q", "-p", "drift-engined"] };
// The app is a workspace of its own, with its own toolchain and target.
const app = resolve(root, "crates/drift-gpui");
const target = { CARGO_TARGET_DIR: resolve(app, "target") };
const inApp = (name: string, args: string[], env = {}): Step => ({
    name: `app ${name}`,
    cmd: ["cargo", ...args],
    cwd: app,
    env: { ...target, ...env },
});
const lints = ["--", "-D", "warnings"];
/** Each chain's stages run in order, and a stage's steps side by side. */
const chains: (Step | Step[])[][] = [
    [
        { name: "engine client", cmd: ["bun", "scripts/gen-engine-client.ts", "--check"] },
        { name: "clippy", cmd: ["cargo", "clippy", "-q", "--workspace", "--all-targets", ...lints] },
        { name: "build tests", cmd: ["cargo", "test", "-q", "--workspace", "--no-run"] },
        // Threads of one test process hold each other up past 8, so three processes share the tests: 35 s, not 100 s.
        [
            tests("turns", "session::turn::"),
            tests("sessions", "session::", "--skip", "session::turn::"),
            tests("the rest", "--skip", "session::"),
        ],
    ],
    [
        inApp("format", ["fmt", "--check"]),
        inApp("clippy", ["clippy", "-q", "--all-targets", "--features", "snapshot", ...lints]),
        // GPUI's browser half uses compiler features still being tried out, which only this lets a stable compiler do.
        inApp("clippy for browsers", ["clippy", "-q", "--target", "wasm32-unknown-unknown", ...lints], {
            RUSTC_BOOTSTRAP: "1",
        }),
        inApp("tests", ["test", "-q"]),
    ],
    [
        { name: "format", cmd: ["bun", "run", "format:check"] },
        { name: "lint", cmd: ["bun", "run", "lint"] },
        { name: "unused exports", cmd: ["bun", "run", "knip"] },
        { name: "typecheck", cmd: ["bun", "run", "typecheck"] },
        { name: "bun test", cmd: ["bun", "run", "test"] },
    ],
];

function tests(name: string, ...filter: string[]): Step {
    const cmd = ["cargo", "test", "-q", "--workspace", "--", "--test-threads=8", ...filter, ...skipped()];
    return { name: `test ${name}`, cmd };
}

/** Tests a machine cannot run (a remote one's keychain, say), named in DRIFT_TEST_SKIP, comma separated. */
function skipped() {
    const names = (process.env.DRIFT_TEST_SKIP ?? "").split(",").filter(Boolean);
    return names.flatMap((name) => ["--skip", name.trim()]);
}

// Antivirus can briefly lock newly linked binaries or debug symbols, so these errors permit one retry.
const fileLocked = /LNK1104|LNK1201|os error 32/;

const running = new Set<Proc>();
let failed = false;

async function attempt(step: Step) {
    const env = { ...process.env, ...step.env };
    const proc = Bun.spawn(step.cmd, { cwd: step.cwd ?? root, env, stdout: "pipe", stderr: "pipe" });
    running.add(proc);

    const [out, err, code] = await Promise.all([
        new Response(proc.stdout).text(),
        new Response(proc.stderr).text(),
        proc.exited,
    ]);
    running.delete(proc);

    return { code, output: (out + err).trimEnd() };
}

async function run(step: Step) {
    if (failed) return false;

    const started = performance.now();
    let result = await attempt(step);
    if (result.code !== 0 && !failed && fileLocked.test(result.output)) {
        console.log(`retry ${step.name}: a build file was locked`);
        result = await attempt(step);
    }
    if (failed) return false;

    const took = `${((performance.now() - started) / 1000).toFixed(1)}s`;
    if (result.code === 0) {
        console.log(`ok    ${step.name} (${took})`);
        return true;
    }

    failed = true;
    for (const other of running) stop(other);
    const failureTail = result.output.split("\n").slice(-shownLines).join("\n");
    console.log(`FAIL  ${step.name} (${took})\n${failureTail}`);

    return false;
}

async function chain(stages: (Step | Step[])[]) {
    for (const stage of stages) {
        const passed = await Promise.all([stage].flat().map(run));
        if (!passed.every(Boolean)) return false;
    }
    return true;
}

/** Stops the whole process tree because cargo can leave compiler and test processes running. */
function stop(proc: Proc) {
    if (process.platform === "win32")
        Bun.spawnSync(["taskkill", "/T", "/F", "/PID", String(proc.pid)], { stdout: "ignore", stderr: "ignore" });
    else proc.kill();
}

const started = performance.now();
const passed = (await run(build)) && (await Promise.all(chains.map(chain))).every(Boolean);
console.log(`${passed ? "all gates passed" : "gates failed"} in ${((performance.now() - started) / 1000).toFixed(1)}s`);
process.exit(passed ? 0 : 1);
