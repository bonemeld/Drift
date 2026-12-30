// Builds on another machine over ssh, as this PC's own builds must stay small: `bun scripts/remote.ts <job>` on the
// machine named by DRIFT_REMOTE (an ssh host with git, rustup and bun). `run "<command>"` sends the working tree,
// uncommitted changes and all, and runs the command in its checkout; `gates` runs the gates; `release` builds the
// committed native app and copies drift.exe and its installer back into crates/drift-gpui/target/release. Builds there run below normal priority through
// sccache, so the machine's own work keeps its cores.
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";

const root = resolve(import.meta.dir, "..");
const host = process.env.DRIFT_REMOTE;
const job = process.argv[2];
// Where everything lives on the remote machine; the 2.6 line keeps `C:/drift` and `refs/drift-remote`.
const remote = "C:/drift3";
const ref = "refs/drift3-remote/head";
const sccache = "v0.21.0";
const scratch = join(tmpdir(), "drift3-remote");

function run(cmd: string[], quiet = false, env?: Record<string, string>) {
    const proc = Bun.spawnSync(cmd, {
        cwd: root,
        stdout: quiet ? "pipe" : "inherit",
        stderr: "inherit",
        env: { ...process.env, ...env },
    });
    if (proc.exitCode !== 0) throw new Error(`${cmd.join(" ")} exited with ${proc.exitCode}`);
    return proc.stdout?.toString().trim() ?? "";
}

function git(...args: string[]) {
    return run(["git", ...args], true);
}

/** Runs a PowerShell script on the remote machine, its output shown here; encoded, as that machine's shell would
 * otherwise read its `;` as its own. */
function onRemote(script: string, quiet = false) {
    const quietly = `$ProgressPreference = 'SilentlyContinue'; ${script}`;
    const encoded = Buffer.from(quietly, "utf16le").toString("base64");
    const ssh = ["ssh", "-o", "BatchMode=yes", host!, "powershell", "-NoProfile", "-NonInteractive"];
    return run([...ssh, "-EncodedCommand", encoded], quiet);
}

/** The working tree as a commit: HEAD when nothing changed, else a commit of every change on top of it, made through
 * a copy of the index so neither the index nor the branch moves. */
function snapshot(head: string) {
    if (!git("status", "--porcelain")) return head;
    const index = join(scratch, "index");
    copyFileSync(join(resolve(root, git("rev-parse", "--git-dir")), "index"), index);
    const env = { GIT_INDEX_FILE: index };
    run(["git", "add", "-A"], true, env);
    const tree = run(["git", "write-tree"], true, env);
    return git("commit-tree", tree, "-p", head, "-m", "working tree");
}

/** Sends `commit` as a bundle of what the remote lacks since the last `head` it was sent, and checks it out there. */
function send(commit: string, head: string) {
    const marker = join(resolve(root, git("rev-parse", "--git-dir")), `drift3-remote-${host}`);
    const sent = existsSync(marker) ? readFileSync(marker, "utf8").trim() : "";
    const known =
        sent && Bun.spawnSync(["git", "merge-base", "--is-ancestor", sent, head], { cwd: root }).exitCode === 0;
    onRemote(`New-Item -ItemType Directory -Force ${remote}/tools | Out-Null`);
    if (!known || sent !== commit) {
        git("update-ref", ref, commit);
        const bundle = join(scratch, "send.bundle");
        run(["git", "bundle", "create", "-q", bundle, ref, ...(known ? [`^${sent}`] : [])], true);
        run(["scp", "-q", bundle, `${host}:${remote}/in.bundle`]);
    }
    onRemote(
        [
            "$ErrorActionPreference = 'Stop'",
            `if (!(Test-Path ${remote}/src/.git)) { git init -q ${remote}/src }`,
            `if (Test-Path ${remote}/in.bundle) { git -C ${remote}/src fetch -q ${remote}/in.bundle +${ref}:${ref}; Remove-Item ${remote}/in.bundle }`,
            `git -C ${remote}/src checkout -q -f ${commit}`,
            `git -C ${remote}/src clean -fdq -e node_modules`,
        ].join("; "),
    );
    writeFileSync(marker, head);
}

/** The shell's bundled programs, built here and not in git, sent to a remote that lacks them. */
function sendBinaries() {
    const local = join(root, "src-tauri", "binaries");
    const there = `${remote}/src/src-tauri/binaries`;
    for (const name of existsSync(local) ? readdirSync(local) : []) {
        if (onRemote(`Test-Path ${there}/${name}`, true).endsWith("True")) continue;
        onRemote(`New-Item -ItemType Directory -Force ${there} | Out-Null`);
        run(["scp", "-q", join(local, name), `${host}:${there}/${name}`]);
    }
}

/** node, which the guard plugin's test runs, from this machine to a remote that lacks it. */
function sendNode() {
    if (onRemote(`Test-Path ${remote}/tools/node.exe`, true).endsWith("True")) return;
    const node = Bun.which("node");
    if (node) run(["scp", "-q", node, `${host}:${remote}/tools/node.exe`]);
}

/** sccache's release build, fetched once by the remote and checked against the hash published beside it. */
function fetchSccache() {
    const name = `sccache-${sccache}-x86_64-pc-windows-msvc`;
    const url = `https://github.com/mozilla/sccache/releases/download/${sccache}/${name}.zip`;
    onRemote(
        [
            "$ErrorActionPreference = 'Stop'",
            `if (Test-Path ${remote}/tools/sccache.exe) { exit 0 }`,
            "[Net.ServicePointManager]::SecurityProtocol = 'Tls12'",
            `Invoke-WebRequest ${url} -UseBasicParsing -OutFile ${remote}/sccache.zip`,
            `Invoke-WebRequest ${url}.sha256 -UseBasicParsing -OutFile ${remote}/sccache.sha256`,
            `$want = (Get-Content ${remote}/sccache.sha256 -Raw).Trim().Split(' ')[0]`,
            `$got = (Get-FileHash ${remote}/sccache.zip -Algorithm SHA256).Hash`,
            `if ($got -ne $want) { throw "sccache.zip is $got, published as $want" }`,
            `tar -xf ${remote}/sccache.zip -C ${remote}/tools --strip-components 1 ${name}/sccache.exe`,
            `Remove-Item ${remote}/sccache.zip, ${remote}/sccache.sha256`,
        ].join("; "),
    );
}

/** What every build on the remote starts with: its own cache and target, and a priority the machine's own work beats. */
const environment = [
    // GPUI compiles its shaders with the Windows SDK's compiler.
    "$env:GPUI_FXC_PATH = (Get-ChildItem 'C:/Program Files (x86)/Windows Kits/10/bin/*/x64/fxc.exe' | Select-Object -Last 1).FullName",
    "(Get-Process -Id $PID).PriorityClass = 'BelowNormal'",
    `Set-Location ${remote}/src`,
    // Inside the checkout, where the conformance tests look for drift-engined; git leaves it alone.
    `$env:CARGO_TARGET_DIR = '${remote}/src/target'`,
    `$env:RUSTC_WRAPPER = '${remote}/tools/sccache.exe'`,
    `$env:SCCACHE_DIR = '${remote}/sccache'`,
    "$env:SCCACHE_CACHE_SIZE = '40G'",
    // Its own server: one shared on the default port dies with whichever other build's session started it.
    "$env:SCCACHE_SERVER_PORT = '4236'",
    // A build gives the cache ten seconds to start, too few while the machine's own work has every core, and fails.
    "$cached = { [bool](Get-NetTCPConnection -State Listen -LocalPort 4236 -ErrorAction SilentlyContinue) }",
    "$until = (Get-Date).AddMinutes(3)",
    `while (!(& $cached) -and (Get-Date) -lt $until) { cmd /c '${remote.replaceAll("/", "\\")}\\tools\\sccache.exe --start-server >nul 2>&1' }`,
    "if (!(& $cached)) { $env:RUSTC_WRAPPER = ''; 'building without the compile cache, which did not start' }",
    // Programs the gates run: bun itself, and any the machine lacks (node), copied there by sendNode.
    `$env:PATH = '${remote}/tools;' + "$env:USERPROFILE/.bun/bin;" + $env:PATH`,
    // An ssh logon has no Windows credential vault or DPAPI user key, which these need.
    `$env:DRIFT_TEST_SKIP = 'credential_file::tests::dpapi,legacy_plaintext_is_removed_only_after,keyring_tests::,acp::tests::,settings::tests::credentials::'`,
];

/** The steps of a job that builds the app: its frontend packages, and the frontend the shell's build script embeds. */
function appSteps(command: string) {
    const bun = "$env:USERPROFILE/.bun/bin/bun.exe";
    return [
        `& ${bun} install --frozen-lockfile --silent`,
        `if (!(Test-Path dist)) { & ${bun} run build:tauri }`,
        `& ${bun} ${command}`,
    ];
}

const command = process.argv.slice(3).join(" ");
if (!host || !["gates", "release", "run"].includes(job ?? "") || (job === "run" && !command)) {
    console.error('usage: DRIFT_REMOTE=<ssh host> bun scripts/remote.ts gates | release | run "<command>"');
    process.exit(2);
}
if (job === "release" && git("status", "--porcelain", "--untracked-files=no")) {
    console.error("commit first: a release is built from what is committed");
    process.exit(2);
}

mkdirSync(scratch, { recursive: true });
const head = git("rev-parse", "HEAD");
const commit = snapshot(head);
send(commit, head);
fetchSccache();
if (job !== "run") {
    sendBinaries();
    sendNode();
}
const native = "crates/drift-gpui";
/** The native app has a target of its own. */
const releaseSteps = [
    "& $env:USERPROFILE/.bun/bin/bun.exe install --frozen-lockfile --silent",
    `Set-Location ${native}`,
    `$env:CARGO_TARGET_DIR = '${remote}/src/${native}/target'`,
    "cmd /c 'cargo build --release --locked 2>&1'",
    "if ($LASTEXITCODE -eq 0) { cmd /c '%USERPROFILE%\\.bun\\bin\\bun.exe x tauri bundle 2>&1' }",
];
const jobs = { run: [command], gates: appSteps("run gates"), release: releaseSteps };
const steps = jobs[job];
const timed = [
    "$watch = [Diagnostics.Stopwatch]::StartNew()",
    ...steps,
    "$code = $LASTEXITCODE",
    `Write-Output ('${host}: {0:N1} s' -f $watch.Elapsed.TotalSeconds)`,
    "exit $code",
];
try {
    onRemote([...environment, ...timed].join("; "));
} catch {
    // The job's own output said why; a stack trace of this script adds nothing.
    process.exit(1);
}
if (job === "release") {
    const out = join(root, native, "target", "release");
    mkdirSync(out, { recursive: true });
    for (const built of ["drift.exe", "bundle/nsis/*-setup.exe"]) {
        run(["scp", "-q", `${host}:${remote}/src/${native}/target/release/${built}`, out]);
    }
    console.log(`release built on ${host} at ${commit.slice(0, 10)}, copied to ${out}`);
}
