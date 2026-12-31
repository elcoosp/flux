// FLUX-026 — the hot-reload status bar against a REAL `flux dev` process.
//
// The row: "subscribes to the dev server's `:7333` telemetry … and renders
// `saved ✔ / compiling / reloaded` in the status bar". This drives the real
// DevTools bridge (binary `0x13`/`0x14` frames from `crates/flux-devserver`)
// through a real spawned dev server: a save must move the bar to
// `compiling…`, the server's own perf records must move it to `reloaded ✔`,
// and a save that fails to compile must NOT (the server stays silent then —
// pinned server-side by `crates/flux-devserver/tests/devtools_compile_report.rs`).
//
// Needs the `flux` binary: `FLUX_BIN` or `<repo>/target/debug/flux`
// (`cargo build -p flux-cli`). The DevTools port is the server default (7333).
//
// Run: `node --test test/` (after `npm run compile`).

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { after, before, test } from "node:test";

const require = createRequire(import.meta.url);
const { HotReloadStatus } = require("../dist/hotReloadStatus.js");

const repoRoot = resolve(dirname(require.resolve("../dist/hotReloadStatus.js")), "..", "..", "..");
const fluxBin = process.env.FLUX_BIN ?? resolve(repoRoot, "target", "debug", "flux");
const WS_PORT = 17341;
const HTTP_PORT = 17342;
const DEVTOOLS_URL = "ws://127.0.0.1:7333/devtools";

const ORIGINAL_SOURCE = readFileSync(resolve(repoRoot, "examples", "counter", "main.flux"), "utf8");
const MAIN_URI = "file:///scratch/main.flux";

function scratchProject(name) {
  const dir = mkdtempSync(resolve(tmpdir(), `flux-status-${name}-`));
  cpSync(resolve(repoRoot, "examples", "counter"), dir, { recursive: true });
  writeFileSync(
    resolve(dir, "flux.toml"),
    `[project]\nname = "counter"\nentry = "main.flux"\n\n[dev]\nws_port = ${WS_PORT}\nhttp_port = ${HTTP_PORT}\n`,
  );
  return dir;
}

/** A recording status-bar sink; `waitFor` resolves once `predicate` holds. */
function recorder() {
  const snapshots = [];
  const sink = { set: (snapshot) => snapshots.push(snapshot) };
  return {
    sink,
    last: () => snapshots.at(-1),
    async waitFor(predicate, ms = 5000) {
      const deadline = Date.now() + ms;
      while (Date.now() < deadline) {
        const snapshot = snapshots.at(-1);
        if (snapshot && predicate(snapshot)) return snapshot;
        await sleep(25);
      }
      assert.fail(`timed out waiting; last snapshot: ${JSON.stringify(snapshots.at(-1))}`);
    },
  };
}

let server;
let project;

before(async () => {
  project = scratchProject("main");
  server = spawn(
    fluxBin,
    ["dev", "--root", project, "--ws-port", String(WS_PORT), "--http-port", String(HTTP_PORT)],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  server.stderr.on("data", () => {});
  // The server is up once its DevTools bridge accepts a handshake.
  const deadline = Date.now() + 10_000;
  for (;;) {
    try {
      const probe = new WebSocket(DEVTOOLS_URL);
      await new Promise((ok, err) => {
        probe.onopen = ok;
        probe.onerror = err;
      });
      probe.close();
      break;
    } catch {
      if (Date.now() > deadline) throw new Error(`flux dev did not start (${fluxBin})`);
      await sleep(100);
    }
  }
});

after(() => {
  server?.kill("SIGTERM");
});

test("a good save moves the bar compiling → reloaded on the server's own perf records", async () => {
  const bar = recorder();
  const status = new HotReloadStatus({ url: DEVTOOLS_URL, sink: bar.sink });
  status.start();
  try {
    await bar.waitFor((s) => s.state === "connected");
    // The snapshot-on-connect replay must not read as a reload.
    assert.equal(bar.last().state, "connected");

    writeFileSync(resolve(project, "main.flux"), ORIGINAL_SOURCE.replace("tapped {count} times", "tapped {count} times!"));
    status.noteSave(MAIN_URI);
    assert.equal(bar.last().state, "compiling");
    assert.match(bar.last().tooltip, /main\.flux/);

    const reloaded = await bar.waitFor((s) => s.state === "reloaded");
    assert.match(reloaded.tooltip, /compiled in [\d.]+ ms/iu);
    assert.match(reloaded.tooltip, /no device attached/u);
  } finally {
    status.dispose();
  }
});

test("a save that fails to compile ends in error, never reloaded", async () => {
  const bar = recorder();
  const status = new HotReloadStatus({ url: DEVTOOLS_URL, sink: bar.sink });
  status.start();
  try {
    await bar.waitFor((s) => s.state === "connected");
    await sleep(150); // let the snapshot-on-connect replay drain
    writeFileSync(resolve(project, "main.flux"), ORIGINAL_SOURCE.replace("$count: Int = 0", '$count: Int = "oops"'));
    // The language server publishes on edit, i.e. BEFORE the save.
    status.noteDiagnostics(MAIN_URI, 1);
    status.noteSave(MAIN_URI);
    assert.equal(bar.last().state, "error");
    const failed = bar.last();
    assert.match(failed.tooltip, /1 problem/u);
    // The server compiles within ~100 ms; give it ample time to (wrongly) report.
    await sleep(700);
    assert.equal(bar.last().state, "error");

    // Fixing the file and saving again closes the cycle on the server's report
    // (and leaves the server idle for the next test).
    writeFileSync(resolve(project, "main.flux"), ORIGINAL_SOURCE);
    status.noteDiagnostics(MAIN_URI, 0);
    status.noteSave(MAIN_URI);
    await bar.waitFor((s) => s.state === "reloaded");
  } finally {
    status.dispose();
  }
});

test("a save the dev server never reports ends in no-report after the compile timeout", async () => {
  const bar = recorder();
  const status = new HotReloadStatus({ url: DEVTOOLS_URL, sink: bar.sink, compileTimeoutMs: 400 });
  status.start();
  try {
    await bar.waitFor((s) => s.state === "connected");
    status.noteSave("file:///elsewhere/other.flux");
    assert.equal(bar.last().state, "compiling");
    const timedOut = await bar.waitFor((s) => s.state === "no-report");
    assert.match(timedOut.tooltip, /did not report/u);
  } finally {
    status.dispose();
  }
});

test("saving with no dev server reachable shows saved, not compiling", async () => {
  const bar = recorder();
  // Port 1 is reserved and never listens: the connection is refused outright.
  const status = new HotReloadStatus({ url: "ws://127.0.0.1:1/devtools", sink: bar.sink, reconnectMs: 50 });
  status.start();
  try {
    await sleep(150);
    status.noteSave(MAIN_URI);
    assert.equal(bar.last().state, "saved");
    assert.match(bar.last().tooltip, /no dev server/u);
  } finally {
    status.dispose();
  }
});
