// Builds the window for a browser and the phone app, into crates/drift-gpui/web/dist (docs/gpui-prototype.md).
// `--quick` builds in a fraction of the time, for trying a change: the page is several times larger and slower.
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { brotliCompressSync, constants } from "node:zlib";
import { spawnSync } from "node:child_process";
import path from "node:path";

const root = path.resolve(import.meta.dir, "..");
const app = path.join(root, "crates/drift-gpui");
const dist = path.join(app, "web/dist");
const target = process.env.CARGO_TARGET_DIR ?? path.join(app, "target");
/** The lock file's wasm-bindgen: its command must be the same version to read what it wrote. */
const bindgen = lockedVersion("wasm-bindgen");

function lockedVersion(name: string) {
    const lock = readFileSync(path.join(app, "Cargo.lock"), "utf8");
    const version = lock.replaceAll("\r", "").match(new RegExp(`name = "${name}"\nversion = "([^"]+)"`))?.[1];
    if (!version) throw new Error(`${name} is not in the lock file`);
    return version;
}

function run(command: string, args: string[], env: Record<string, string> = {}) {
    const ran = spawnSync(command, args, { cwd: app, stdio: "inherit", env: { ...process.env, ...env } });
    if (ran.status !== 0) throw new Error(`${command} failed`);
}

/** A tool from `DRIFT_WEB_TOOLS`, where they are kept beside each other, or from the path. */
function tool(name: string) {
    const kept = process.env.DRIFT_WEB_TOOLS && path.join(process.env.DRIFT_WEB_TOOLS, `${name}.exe`);
    return kept && existsSync(kept) ? kept : name;
}

const quick = process.argv.includes("--quick");
const cheap = {
    CARGO_PROFILE_WEB_LTO: "off",
    CARGO_PROFILE_WEB_OPT_LEVEL: "1",
    CARGO_PROFILE_WEB_CODEGEN_UNITS: "64",
    CARGO_PROFILE_WEB_INCREMENTAL: "true",
};
// GPUI's browser half turns on compiler features still being tried out, which only this lets a stable compiler do.
run("cargo", ["build", "--profile", "web", "--target", "wasm32-unknown-unknown"], {
    RUSTC_BOOTSTRAP: "1",
    ...(quick ? cheap : {}),
});
rmSync(dist, { recursive: true, force: true });
mkdirSync(dist, { recursive: true });
const built = path.join(target, "wasm32-unknown-unknown/web/drift.wasm");
const said = spawnSync(tool("wasm-bindgen"), ["--version"], { encoding: "utf8" }).stdout?.trim();
if (!said?.endsWith(bindgen)) throw new Error(`wasm-bindgen ${bindgen} is needed, not ${said || "none"}`);
run(tool("wasm-bindgen"), ["--target", "web", "--no-typescript", "--out-dir", dist, "--out-name", "drift", built]);
const wasm = path.join(dist, "drift_bg.wasm");
// Named one by one: with all of them on, it writes some no browser reads.
const features = [
    "bulk-memory",
    "nontrapping-float-to-int",
    "sign-ext",
    "mutable-globals",
    "reference-types",
    "multivalue",
    "simd",
].map((feature) => `--enable-${feature}`);
if (!quick) run(tool("wasm-opt"), ["-Os", ...features, "-o", wasm, wasm]);
copyFileSync(path.join(app, "web/index.html"), path.join(dist, "index.html"));
const packed = brotliCompressSync(readFileSync(wasm), { params: { [constants.BROTLI_PARAM_QUALITY]: quick ? 1 : 9 } });
await Bun.write(`${wasm}.br`, packed);
console.log(`drift.wasm ${mb(statSync(wasm).size)}, ${mb(packed.length)} sent`);

function mb(bytes: number) {
    return `${(bytes / 1e6).toFixed(1)} MB`;
}
