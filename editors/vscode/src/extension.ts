import * as vscode from "vscode";
import {
  LanguageClient,
  ServerOptions,
  TransportKind,
} from "vscode-languageclient/node";

import {
  HotReloadSnapshot,
  HotReloadStatus,
  StatusSink,
} from "./hotReloadStatus";
import { runOnDevice } from "./runOnDevice";

/**
 * The Flux language client, or `undefined` until `activate` wires it up.
 */
let client: LanguageClient | undefined;

/**
 * The hot-reload status machine behind the status-bar item (FLUX-026).
 */
let hotReload: HotReloadStatus | undefined;

/**
 * The extension's single output channel. Created once at `activate`; a
 * per-invocation `createOutputChannel("Flux")` would leak a channel on every
 * `flux.runOnDevice` call (audit §9.3).
 */
let outputChannel: vscode.OutputChannel | undefined;

/** Default dev server telemetry port (`:7333`, spec §4.1). */
const DEFAULT_TELEMETRY_PORT = 7333;

/** The status-bar item as a `StatusSink`: one item, updated from every snapshot. */
function statusBarSink(item: vscode.StatusBarItem): StatusSink {
  return {
    set: (snapshot: HotReloadSnapshot) => {
      item.text = `$(sync) Flux: ${snapshot.text}`;
      item.tooltip = snapshot.tooltip;
      item.show();
    },
  };
}

/** `flux.lspServerPath`, the command the language server is launched with. */
function lspServerPath(): string {
  return vscode.workspace
    .getConfiguration("flux")
    .get<string>("lspServerPath", "flux-lsp");
}

/** The dev server binary (`flux`, flux-cli) resolved alongside `flux-lsp`. */
function devBin(): string {
  return lspServerPath().replace(/flux-lsp$/, "flux") || "flux";
}

/** The DevTools bridge URL the hot-reload status subscribes to. */
function telemetryUrl(): string {
  const port = vscode.workspace
    .getConfiguration("flux")
    .get<number>("devServerTelemetryPort", DEFAULT_TELEMETRY_PORT);
  return `ws://127.0.0.1:${port}/devtools`;
}

/** Starts the language client over stdio, feeding diagnostics to the status bar. */
function startLanguageClient(context: vscode.ExtensionContext): LanguageClient {
  const serverOptions: ServerOptions = {
    command: lspServerPath(),
    args: [],
    transport: TransportKind.stdio,
  };
  const started = new LanguageClient(
    "flux",
    "Flux Language Server",
    serverOptions,
    {
      documentSelector: [{ scheme: "file", language: "flux" }],
      synchronize: {
        fileEvents: vscode.workspace.createFileSystemWatcher("**/*.flux"),
      },
      middleware: {
        // A save whose document the server reports errors for must not wait
        // for a reload that will never come (FLUX-026 `error` state).
        handleDiagnostics: (uri, diagnostics, next) => {
          hotReload?.noteDiagnostics(
            uri.toString(),
            diagnostics.filter((diagnostic) => diagnostic.severity === vscode.DiagnosticSeverity.Error)
              .length,
          );
          next(uri, diagnostics);
        },
      },
    },
  );
  context.subscriptions.push(started);
  void started.start().catch((err: unknown) => {
    vscode.window.showErrorMessage(`Flux language server failed to start: ${String(err)}`);
  });
  return started;
}

/**
 * Activates the extension: registers the language, starts the LSP client, wires
 * the hot-reload status bar, and registers the Run-on-device command.
 */
export function activate(context: vscode.ExtensionContext): void {
  outputChannel = vscode.window.createOutputChannel("Flux");
  context.subscriptions.push(outputChannel);

  const item = vscode.window.createStatusBarItem(
    vscode.StatusBarAlignment.Right,
    100,
  );
  context.subscriptions.push(item);
  hotReload = new HotReloadStatus({ url: telemetryUrl(), sink: statusBarSink(item) });
  hotReload.start();
  context.subscriptions.push({ dispose: () => hotReload?.dispose() });

  context.subscriptions.push(
    vscode.workspace.onDidSaveTextDocument((document) => {
      if (document.languageId === "flux" || document.uri.path.endsWith(".flux")) {
        hotReload?.noteSave(document.uri.toString());
      }
    }),
    vscode.commands.registerCommand("flux.runOnDevice", () =>
      runOnDevice({
        devBin: devBin(),
        workspaceFolder: vscode.workspace.workspaceFolders?.[0],
        output: outputChannel ?? vscode.window.createOutputChannel("Flux"),
        createTerminal: (name) => vscode.window.createTerminal({ name }),
      }),
    ),
    // Returns the snapshot as well as showing it, so the bar can be scripted
    // and exercised by the extension-host test (`test/e2e`).
    vscode.commands.registerCommand("flux.showHotReloadStatus", (): HotReloadSnapshot | undefined => {
      const snapshot = hotReload?.snapshot;
      vscode.window.showInformationMessage(snapshot?.tooltip ?? "Flux hot-reload status");
      return snapshot;
    }),
  );

  client = startLanguageClient(context);
}

/**
 * Stops the language client and the status machine on deactivate.
 */
export function deactivate(): Thenable<void> | undefined {
  const stopping = client?.stop();
  client = undefined;
  outputChannel = undefined;
  return stopping;
}
