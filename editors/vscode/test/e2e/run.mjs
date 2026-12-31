// FLUX-026 — extension-host end-to-end test runner.
//
// Boots a real VS Code (downloaded by `@vscode/test-electron`) with this
// extension loaded against a scratch copy of `examples/counter`, while a real
// `flux dev` serves that project. The suite (`suite.js`) drives the real
// `vscode` API: saves a document, watches the status bar through the
// `flux.showHotReloadStatus` command, and runs `flux.runOnDevice`.
//
// Needs the Rust binaries (`cargo build -p flux-cli -p flux-lsp`); override
// with FLUX_BIN / FLUX_LSP. VS Code itself is downloaded unless
// VSCODE_EXECUTABLE_PATH points at an existing install (CI cache). On Linux
// without a display run under `xvfb-run`.
//
// Usage: `node test/e2e/run.mjs` (or `npm run test:e2e`).

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as sleep } from "node:timers/promises";

import { runTests } from "@vscode/test-electron";

const here = dirname(fileURLToPath(import.meta.url));
const extensionRoot = resolve(here, "..", "..");
const repoRoot = resolve(extensionRoot, "..", "..");
const fluxBin = process.env.FLUX_BIN ?? resolve(repoRoot, "target", "debug", "flux");
const fluxLsp = process.env.FLUX_LSP ?? resolve(repoRoot, "target", "debug", "flux-lsp");

/** Private patch/HTTP ports for the test's dev server; the DevTools bridge
 * stays on the server default (7333), which the extension setting mirrors. */
const WS_PORT = 17351;
const HTTP_PORT = 17352;

for (const bin of [fluxBin, fluxLsp]) {
  assert.ok(existsSync(bin), `missing ${bin} — run \`cargo build -p flux-cli -p flux-lsp\` first`);
}

const scratch = mkdtempSync(resolve(tmpdir(), "flux-e2e-"));
const project = resolve(scratch, "counter");
cpSync(resolve(repoRoot, "examples", "counter"), project, { recursive: true });
writeFileSync(
  resolve(project, "flux.toml"),
  `[project]\nname = "counter"\nentry = "main.flux"\n\n[dev]\nws_port = ${WS_PORT}\nhttp_port = ${HTTP_PORT}\n`,
);
// Workspace settings the extension reads at activation.
mkdirSync(resolve(project, ".vscode"));
writeFileSync(
  resolve(project, ".vscode", "settings.json"),
  JSON.stringify({ "flux.lspServerPath": fluxLsp, "flux.devServerTelemetryPort": 7333 }, null, 2),
);

try {
  await runTests({
    vscodeExecutablePath: process.env.VSCODE_EXECUTABLE_PATH,
    extensionDevelopmentPath: extensionRoot,
    extensionTestsPath: resolve(here, "suite.js"),
    // A short --user-data-dir keeps VS Code's IPC socket under the 108-byte
    // Unix-socket limit on deep checkout paths.
    launchArgs: [
      project,
      `--user-data-dir=${resolve(scratch, "user-data")}`,
      "--disable-gpu",
      "--disable-workspace-trust",
      "--skip-welcome",
      "--skip-release-notes",
    ],
    extensionTestsEnv: { FLUX_BIN: fluxBin, FLUX_WS_PORT: String(WS_PORT), FLUX_HTTP_PORT: String(HTTP_PORT) },
  });
} finally {
  // `flux.runOnDevice` leaves a dev server running in the integrated terminal.
  if (process.platform !== "win32") {
    spawnSync("pkill", ["-f", `${fluxBin} dev --ws-host`]);
    await sleep(200);
  }
}
