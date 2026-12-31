// FLUX-026 — the extension inside a real VS Code extension host.
//
// The row's acceptance: the status bar "renders `saved ✔ / compiling /
// reloaded`" off the dev server's telemetry, and "Run on device" launches
// `flux dev --ws-host 0.0.0.0` and prints the LAN URL. Everything here is the
// real seam: the real `vscode` API, the real `flux-lsp` over stdio (its
// diagnostics drive the `error` state), and a real `flux dev` process.
"use strict";

const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { readFileSync, writeFileSync } = require("node:fs");
const path = require("node:path");
const vscode = require("vscode");

const PROJECT = vscode.workspace.workspaceFolders[0].uri.fsPath;
const MAIN = path.join(PROJECT, "main.flux");
const ORIGINAL = readFileSync(MAIN, "utf8");
const WS_PORT = Number(process.env.FLUX_WS_PORT);
const HTTP_PORT = Number(process.env.FLUX_HTTP_PORT);

let server;

/** The status bar's current snapshot, via the command that mirrors it. */
const status = () => vscode.commands.executeCommand("flux.showHotReloadStatus");

/** Polls `status()` until `predicate` holds; fails with the last snapshot otherwise. */
async function waitFor(predicate, ms = 15_000) {
  const deadline = Date.now() + ms;
  let last;
  while (Date.now() < deadline) {
    last = await status();
    if (predicate(last)) {
      return last;
    }
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert.fail(`status never satisfied; last: ${JSON.stringify(last)}`);
}

/** Types `text` into the document's editor and saves it like a user (Ctrl/Cmd+S). */
async function saveSource(text) {
  const document = await vscode.workspace.openTextDocument(MAIN);
  const editor = await vscode.window.showTextDocument(document);
  const full = new vscode.Range(document.positionAt(0), document.positionAt(document.getText().length));
  assert.ok(await editor.edit((builder) => builder.replace(full, text)), "the edit applies");
  assert.ok(document.isDirty, "typing leaves the document dirty");
  await vscode.commands.executeCommand("workbench.action.files.save");
  assert.ok(!document.isDirty, "the save lands");
}

suite("Flux extension (FLUX-026)", () => {
  suiteSetup(async function () {
    this.timeout(30_000);
    server = spawn(
      process.env.FLUX_BIN,
      ["dev", "--root", PROJECT, "--ws-port", String(WS_PORT), "--http-port", String(HTTP_PORT)],
      { stdio: ["ignore", "pipe", "pipe"] },
    );
    server.stderr.on("data", (chunk) => console.log(`[flux-dev] ${String(chunk).trim()}`));
    server.stdout.on("data", (chunk) => console.log(`[flux-dev] ${String(chunk).trim()}`));
    const extension = vscode.extensions.getExtension("flux-lang.flux");
    assert.ok(extension, "the Flux extension must be present in the extension host");
    await extension.activate();
  });

  suiteTeardown(() => {
    server?.kill("SIGTERM");
    writeFileSync(MAIN, ORIGINAL);
  });

  test("the status bar follows save → compile → reload on the real dev server", async () => {
    const connected = await waitFor((s) => s.state === "connected");
    assert.equal(connected.text, "watching");

    await saveSource(ORIGINAL.replace("tapped {count} times", "tapped {count} times!"));
    const reloaded = await waitFor((s) => s.state === "reloaded");
    assert.equal(reloaded.text, "reloaded ✔");
    assert.match(reloaded.tooltip, /Compiled in [\d.]+ ms/u);
  });

  test("a type error ends in error ✖ via the real language server, then reloads once fixed", async () => {
    await waitFor((s) => s.state === "connected" || s.state === "reloaded");
    await new Promise((resolve) => setTimeout(resolve, 150)); // drain the connect replay

    await saveSource(ORIGINAL.replace("$count: Int = 0", '$count: Int = "oops"'));
    const failed = await waitFor((s) => s.state === "error");
    assert.equal(failed.text, "error ✖");
    assert.match(failed.tooltip, /problem(s)? in main\.flux/u);
    await new Promise((resolve) => setTimeout(resolve, 700));
    assert.equal((await status()).state, "error", "a failed compile must never read as reloaded");

    await saveSource(ORIGINAL);
    await waitFor((s) => s.state === "reloaded");
  });

  test("Run on device prints the LAN URL for the project's ws_port and opens the dev terminal", async () => {
    const result = await vscode.commands.executeCommand("flux.runOnDevice");
    assert.ok(Array.isArray(result.urls) && result.urls.length > 0, "a LAN URL is printed");
    for (const url of result.urls) {
      assert.match(url, new RegExp(`^ws://\\d+\\.\\d+\\.\\d+\\.\\d+:${WS_PORT}$`, "u"));
      assert.ok(!url.includes("127.0.0.1"), "a loopback address is not a device URL");
    }
    assert.match(result.command, /'[^']*flux' dev --ws-host 0\.0\.0\.0$/u);
    assert.ok(
      vscode.window.terminals.some((terminal) => terminal.name === "Flux dev (device)"),
      "the dev server runs in a dedicated terminal",
    );
  });
});
