// Runs the gates or the release build on another machine over ssh, for a PC whose own builds must stay small (a game
// holding its memory): `bun scripts/remote.ts gates|release`, the machine named by DRIFT_REMOTE (an ssh host with
// git, rustup and bun). The committed tree goes as a git bundle of what it lacks; a release copies drift.exe back
// into target/release.
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";

const root = resolve(import.meta.dir, "..");
const host = process.env.DRIFT_REMOTE;
const job = process.argv[2];
// Where everything lives on the remote machine.
const remote = "C:/drift";
const ref = "refs/drift-remote/head";

function run(cmd: string[], quiet = false) {
    const proc = Bun.spawnSync(cmd, { cwd: root, stdout: quiet ? "pipe" : "inherit", stderr: "inherit" });
    if (proc.exitCode !== 0) throw new Error(`${cmd.join(" ")} exited with ${proc.exitCode}`);
    return proc.stdout?.toString().trim() ?? "";
}

function git(...args: string[]) {
    return run(["git", ...args], true);
}

/** Runs a PowerShell script on the remote machine, its output shown here; encoded, as that machine's shell would
 * otherwise read its `;` as its own. */
function onRemote(script: string, quiet = false) {
    const encoded = Buffer.from(script, "utf16le").toString("base64");
    const ssh = ["ssh", "-o", "BatchMode=yes", host!, "powershell", "-NoProfile", "-NonInteractive"];
    return run([...ssh, "-EncodedCommand", encoded], quiet);
}

/** The shell's bundled programs, built here and not in git, sent to a remote that lacks them. */
function sendBinaries() {
    const local = join(root, "src-tauri", "binaries");
    const there = `${remote}/src/src-tauri/binaries`;
    for (const name of readdirSync(local)) {
        if (onRemote(`Test-Path ${there}/${name}`, true).endsWith("True")) continue;
        onRemote(`New-Item -ItemType Directory -Force ${there} | Out-Null`);
        run(["scp", "-q", join(local, name), `${host}:${there}/${name}`]);
    }
}

/** Sends HEAD as a bundle of the commits the remote does not have yet, and checks it out there. */
function send(commit: string) {
    const marker = join(resolve(root, git("rev-parse", "--git-dir")), `drift-remote-${host}`);
    const sent = existsSync(marker) ? readFileSync(marker, "utf8").trim() : "";
    const known =
        sent && Bun.spawnSync(["git", "merge-base", "--is-ancestor", sent, commit], { cwd: root }).exitCode === 0;
    git("update-ref", ref, commit);
    const dir = join(tmpdir(), "drift-remote");
    mkdirSync(dir, { recursive: true });
    const bundle = join(dir, "send.bundle");
    run(["git", "bundle", "create", "-q", bundle, ref, ...(known && sent !== commit ? [`^${sent}`] : [])], true);

    onRemote(`New-Item -ItemType Directory -Force ${remote} | Out-Null`);
    run(["scp", "-q", bundle, `${host}:${remote}/in.bundle`]);
    onRemote(
        [
            "$ErrorActionPreference = 'Stop'",
            `if (!(Test-Path ${remote}/src/.git)) { git init -q ${remote}/src }`,
            `git -C ${remote}/src fetch -q ${remote}/in.bundle ${ref}:${ref}`,
            `git -C ${remote}/src checkout -q -f ${commit}`,
            `git -C ${remote}/src clean -fdq -e node_modules`,
        ].join("; "),
    );
    writeFileSync(marker, commit);
    sendBinaries();
    sendTools();
}

/** node, which the guard plugin's test runs, from this machine to a remote that lacks it. */
function sendTools() {
    if (onRemote(`Test-Path ${remote}/tools/node.exe`, true).endsWith("True")) return;
    const node = Bun.which("node");
    if (!node) return;
    onRemote(`New-Item -ItemType Directory -Force ${remote}/tools | Out-Null`);
    run(["scp", "-q", node, `${host}:${remote}/tools/node.exe`]);
}

if (!host || (job !== "gates" && job !== "release")) {
    console.error("usage: DRIFT_REMOTE=<ssh host> bun scripts/remote.ts gates|release");
    process.exit(2);
}
if (git("status", "--porcelain", "--untracked-files=no")) {
    console.error("commit first: the remote builds what is committed");
    process.exit(2);
}

const commit = git("rev-parse", "HEAD");
send(commit);
const bun = "$env:USERPROFILE/.bun/bin/bun.exe";
const steps = [
    `Set-Location ${remote}/src`,
    // Inside the checkout, where the conformance tests look for drift-engined; git leaves it alone.
    `$env:CARGO_TARGET_DIR = '${remote}/src/target'`,
    // Programs the gates run: bun itself, and any the machine lacks (node), copied there by sendTools.
    `$env:PATH = '${remote}/tools;' + "$env:USERPROFILE/.bun/bin;" + $env:PATH`,
    // An ssh logon has no Windows credential vault or DPAPI user key, which these need.
    `$env:DRIFT_TEST_SKIP = 'credential_file::tests::dpapi,legacy_plaintext_is_removed_only_after,keyring_tests::,acp::tests::,settings::tests::credentials::'`,
    `& ${bun} install --frozen-lockfile --silent`,
    // The shell's build script embeds the frontend, which a fresh checkout has not built yet.
    `if (!(Test-Path dist)) { & ${bun} run build:tauri }`,
    job === "gates" ? `& ${bun} run gates` : `& ${bun} x tauri build --no-bundle`,
    "exit $LASTEXITCODE",
];
onRemote(steps.join("; "));
if (job === "release") {
    const out = join(process.env.CARGO_TARGET_DIR ?? join(root, "target"), "release", "drift.exe");
    run(["scp", "-q", `${host}:${remote}/src/target/release/drift.exe`, out]);
    console.log(`release built on ${host} at ${commit.slice(0, 10)}, copied to ${out}`);
}
