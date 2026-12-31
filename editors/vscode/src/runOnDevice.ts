/**
 * "Flux: Run on device" (FLUX-026): launches `flux dev --ws-host 0.0.0.0` in a
 * terminal so devices on the LAN can attach, and prints the LAN URL(s) a
 * physical device actually dials — the server itself only echoes the address
 * it bound (`ws://0.0.0.0:7331`), which is not routable from a phone.
 */

import * as vscode from "vscode";

import { DEFAULT_WS_PORT, devWsPort, localDeviceUrls } from "./lanUrl";

/** The terminal the dev server runs in. */
export const DEVICE_TERMINAL_NAME = "Flux dev (device)";

/** The bind-everywhere host that exposes the patch channel to the LAN. */
const LAN_BIND_HOST = "0.0.0.0";

/** The project manifest's name, read for `[dev] ws_port`. */
const MANIFEST_FILE = "flux.toml";

/**
 * POSIX-shell-escapes `s` for safe inclusion in a command line sent to the
 * integrated terminal. Single quotes disable every expansion (word-splitting,
 * `$`, backticks, `;`, `|`, `&`, `(`, `)`), and embedded single quotes are
 * escaped as `'\''`.
 *
 * `flux.lspServerPath` is a per-workspace setting a malicious repository can
 * control, so the binary path must never reach a shell unquoted: the earlier
 * `JSON.stringify(path)` guard produced a *double*-quoted string, inside which
 * `$(...)` and backticks still expand (audit §9.3).
 */
export function shellQuote(s: string): string {
  return `'${s.replace(/'/g, "'\\''")}'`;
}

/** The dev server port a project configures, or the spec default. */
async function projectWsPort(folder: vscode.WorkspaceFolder | undefined): Promise<number> {
  if (!folder) {
    return DEFAULT_WS_PORT;
  }
  try {
    const bytes = await vscode.workspace.fs.readFile(
      vscode.Uri.joinPath(folder.uri, MANIFEST_FILE),
    );
    return devWsPort(new TextDecoder().decode(bytes), DEFAULT_WS_PORT);
  } catch {
    return DEFAULT_WS_PORT; // no flux.toml: the spec default applies
  }
}

export interface RunOnDeviceResult {
  /** Every `ws://<LAN IPv4>:<port>` a device on the LAN can attach to. */
  readonly urls: readonly string[];
  /** The command sent to the terminal. */
  readonly command: string;
}

/**
 * Starts `flux dev --ws-host 0.0.0.0` in the integrated terminal and prints
 * the device URL(s) to `output`. Returns what was printed so the command can
 * be scripted and tested.
 */
export async function runOnDevice(options: {
  readonly devBin: string;
  readonly workspaceFolder: vscode.WorkspaceFolder | undefined;
  readonly output: vscode.OutputChannel;
  readonly createTerminal: (name: string) => vscode.Terminal;
}): Promise<RunOnDeviceResult> {
  const { devBin, output, createTerminal } = options;
  const port = await projectWsPort(options.workspaceFolder);
  const urls = localDeviceUrls(port);
  output.show(true);
  output.appendLine(`Launching \`flux dev --ws-host ${LAN_BIND_HOST}\`…`);
  for (const url of urls) {
    output.appendLine(`Device URL: ${url}`);
  }
  if (urls.length === 0) {
    output.appendLine(
      "No LAN address found — connect this machine to the device's Wi-Fi and run the command again.",
    );
  }
  const command = `${shellQuote(devBin)} dev --ws-host ${LAN_BIND_HOST}`;
  const terminal = createTerminal(DEVICE_TERMINAL_NAME);
  terminal.sendText(command);
  terminal.show();
  return { urls, command };
}
