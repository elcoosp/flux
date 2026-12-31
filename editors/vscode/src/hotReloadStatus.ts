/**
 * The hot-reload status bar (FLUX-026): renders `saved ✔ / compiling… /
 * reloaded ✔` from the dev server's EXISTING DevTools frames — no new wire
 * fields (row decision; ADR-0039/0062).
 *
 * The bridge (`:7333`) has no "compile started" frame, so the cycle is
 * anchored on the editor's own save event and closed by the server's report:
 *
 * | state       | entered when                                                                  |
 * |-------------|-------------------------------------------------------------------------------|
 * | `connected` | the DevTools bridge accepted a connection (a dev server is running)          |
 * | `compiling` | a `.flux` document was saved while connected                                   |
 * | `reloaded`  | the server then shipped a `PerfRecord`: a compile succeeded and its patch went out. The server stays silent when a save fails (`crates/flux-devserver/tests/devtools_compile_report.rs`). |
 * | `error`     | the language server's latest diagnostics for the saved document hold errors (it publishes on edit, not on save) |
 * | `no-report` | while compiling, no report arrived before `compileTimeoutMs`                 |
 * | `saved`     | a document was saved with no dev server connected (nothing further will happen) |
 * | `idle`      | no dev server connected                                                       |
 *
 * The class owns the WebSocket and the state machine only; the VS Code
 * status-bar item is a `StatusSink` adapter (`extension.ts`), which keeps the
 * machine testable against a real `flux dev` process without an editor.
 */

import { basename } from "path";
import { WebSocket } from "ws";

import {
  DevtoolsFrame,
  EVENT_PERF_RECORD,
  PerfMetric,
  decodeDevtoolsFrame,
} from "./devtoolsFrame";

/** The hot-reload lifecycle as the status bar renders it. */
export type HotReloadState =
  | "idle"
  | "connected"
  | "saved"
  | "compiling"
  | "reloaded"
  | "error"
  | "no-report";

/** Everything the status bar shows at one moment. */
export interface HotReloadSnapshot {
  readonly state: HotReloadState;
  /** Short label shown after the `Flux:` prefix. */
  readonly text: string;
  /** One explanatory sentence. */
  readonly tooltip: string;
  /** `"<device> (<platform>)"` per attached host, in announce order. */
  readonly devices: readonly string[];
}

/** Where the status is rendered (the VS Code `StatusBarItem` in production). */
export interface StatusSink {
  set(snapshot: HotReloadSnapshot): void;
}

export interface HotReloadStatusOptions {
  /** The DevTools bridge URL, e.g. `ws://127.0.0.1:7333/devtools`. */
  readonly url: string;
  readonly sink: StatusSink;
  /** How long a save may go unreported before the bar says `no-report`. */
  readonly compileTimeoutMs?: number;
  /** Pause between attempts to reach the dev server. */
  readonly reconnectMs?: number;
}

/** Default wait for the server's compile report (saves normally report in ~100 ms). */
export const DEFAULT_COMPILE_TIMEOUT_MS = 10_000;
/** Default pause before retrying a dropped dev-server connection. */
export const DEFAULT_RECONNECT_MS = 3_000;

/**
 * Perf reports are ignored this long after a connection opens: the server
 * replays its most recent telemetry batch on connect, which is a snapshot —
 * not the answer to a save made the instant the bar turned `connected`. A
 * real report cannot arrive sooner: the watcher debounces saves for 50 ms.
 */
export const REPLAY_GRACE_MS = 50;

const LABELS: Readonly<Record<HotReloadState, string>> = {
  idle: "dev server off",
  connected: "watching",
  saved: "saved ✔",
  compiling: "compiling…",
  reloaded: "reloaded ✔",
  error: "error ✖",
  "no-report": "no report",
};

const NO_SERVER_HINT =
  "Start `flux dev` or run 'Flux: Run on device' to hot reload.";

/** A save the dev server has not reported on yet. */
interface PendingSave {
  readonly uri: string;
  readonly file: string;
}

interface Host {
  readonly platform: string;
  readonly device: string;
}

function labelOf(host: Host): string {
  return `${host.device} (${host.platform})`;
}

/** `file.flux` from a document URI (percent-decoded). */
function fileNameOf(uri: string): string {
  return decodeURIComponent(basename(uri)) || uri;
}

export class HotReloadStatus {
  readonly #options: HotReloadStatusOptions;
  readonly #devices = new Map<number, Host>();
  #state: HotReloadState = "idle";
  #tooltip = `No dev server connected. ${NO_SERVER_HINT}`;
  #socket: WebSocket | undefined;
  #pending: PendingSave | undefined;
  /** Error count of the language server's latest diagnostics per document URI. */
  readonly #errorsFor = new Map<string, number>();
  #lastMetric: PerfMetric | undefined;
  #appliedOn: string | undefined;
  #reportsIgnoredUntil = 0;
  #compileTimer: NodeJS.Timeout | undefined;
  #reconnectTimer: NodeJS.Timeout | undefined;
  #disposed = false;

  constructor(options: HotReloadStatusOptions) {
    this.#options = options;
  }

  /** Opens the DevTools bridge connection; keeps retrying until `dispose`. */
  start(): void {
    this.#connect();
  }

  /** The current status. */
  get snapshot(): HotReloadSnapshot {
    return {
      state: this.#state,
      text: LABELS[this.#state],
      tooltip: this.#tooltip,
      devices: [...this.#devices.values()].map(labelOf),
    };
  }

  /** A `.flux` document was saved (`workspace.onDidSaveTextDocument`). */
  noteSave(uri: string): void {
    const file = fileNameOf(uri);
    if (!this.#socket) {
      this.#show("saved", `Saved ${file} — no dev server connected, so nothing reloaded. ${NO_SERVER_HINT}`);
      return;
    }
    this.#pending = { uri, file };
    this.#appliedOn = undefined;
    this.#clearCompileTimer();
    this.#show("compiling", `Saved ${file} — the dev server is compiling it.`);
    this.#compileTimer = setTimeout(() => {
      this.#compileTimer = undefined;
      if (this.#state === "compiling") {
        this.#pending = undefined;
        this.#show(
          "no-report",
          `The dev server did not report a compile within ${this.#timeoutMs / 1000} s of saving ${file} — is \`flux dev\` running on this workspace?`,
        );
      }
    }, this.#timeoutMs);
    // The language server publishes on edit, so its verdict for this document
    // usually predates the save; apply it now rather than waiting for a reply.
    this.#applyDiagnostics();
  }

  /** The language server published `errorCount` errors for `uri`. */
  noteDiagnostics(uri: string, errorCount: number): void {
    this.#errorsFor.set(uri, errorCount);
    this.#applyDiagnostics();
  }

  /** Moves a pending save to `error` when its document's latest diagnostics hold errors. */
  #applyDiagnostics(): void {
    const errors = this.#pending && (this.#errorsFor.get(this.#pending.uri) ?? 0);
    if (this.#state !== "compiling" || !this.#pending || !errors) {
      return;
    }
    this.#clearCompileTimer();
    const problems = `${errors} ${errors === 1 ? "problem" : "problems"}`;
    this.#show(
      "error",
      `${problems} in ${this.#pending.file} — the dev server kept the previous good tree. Fix them (Problems panel) and save again.`,
    );
  }

  /** Closes the connection and cancels every pending timer. */
  dispose(): void {
    this.#disposed = true;
    this.#clearCompileTimer();
    this.#clearReconnectTimer();
    const socket = this.#socket;
    this.#socket = undefined;
    socket?.removeAllListeners();
    socket?.close();
  }

  get #timeoutMs(): number {
    return this.#options.compileTimeoutMs ?? DEFAULT_COMPILE_TIMEOUT_MS;
  }

  #show(state: HotReloadState, tooltip: string): void {
    this.#state = state;
    this.#tooltip = tooltip;
    this.#options.sink.set(this.snapshot);
  }

  #clearCompileTimer(): void {
    if (this.#compileTimer) {
      clearTimeout(this.#compileTimer);
      this.#compileTimer = undefined;
    }
  }

  #clearReconnectTimer(): void {
    if (this.#reconnectTimer) {
      clearTimeout(this.#reconnectTimer);
      this.#reconnectTimer = undefined;
    }
  }

  #connect(): void {
    if (this.#disposed || this.#socket) {
      return;
    }
    const socket = new WebSocket(this.#options.url);
    this.#socket = socket;
    socket.on("open", () => {
      if (this.#socket === socket) {
        // A fresh connection re-announces every attached device; drop the stale set.
        this.#devices.clear();
        this.#reportsIgnoredUntil = Date.now() + REPLAY_GRACE_MS;
        if (this.#state !== "compiling") {
          this.#show("connected", "Dev server connected — save a .flux file to hot reload.");
        }
      }
    });
    socket.on("message", (data: Buffer) => {
      if (this.#socket === socket) {
        this.#onFrame(decodeDevtoolsFrame(data));
      }
    });
    socket.on("close", () => {
      if (this.#socket !== socket) {
        return;
      }
      this.#socket = undefined;
      this.#devices.clear();
      // A save still waiting for its report keeps `compiling`; its own timer decides.
      if (this.#state !== "compiling" && this.#state !== "saved") {
        this.#show("idle", `Dev server disconnected — retrying. ${NO_SERVER_HINT}`);
      }
      const pause = this.#options.reconnectMs ?? DEFAULT_RECONNECT_MS;
      this.#reconnectTimer = setTimeout(() => {
        this.#reconnectTimer = undefined;
        this.#connect();
      }, pause);
    });
    // The `close` handler owns reconnection; an error alone changes nothing.
    socket.on("error", () => {});
  }

  #onFrame(frame: DevtoolsFrame | undefined): void {
    if (frame?.kind === "announce") {
      this.#devices.set(frame.hostId, { platform: frame.platform, device: frame.device });
      if (this.#state === "reloaded") {
        this.#show("reloaded", this.#reloadedTooltip());
      }
      return;
    }
    if (frame?.kind !== "telemetry") {
      return;
    }
    const report = frame.events.find(
      (event) => event.tag === EVENT_PERF_RECORD && event.perf !== undefined,
    )?.perf;
    // Only a report that answers a pending save is a reload; the
    // snapshot-on-connect replay and unrelated batches are not. A report that
    // arrives in `error` wins too: the server compiled fine, so the diagnostics
    // were stale (a fix typed and saved within the publish debounce).
    const answered = this.#state === "compiling" || this.#state === "error";
    const replayed = Date.now() < this.#reportsIgnoredUntil;
    if (frame.hostId === 0 && report && answered && this.#pending && !replayed) {
      this.#lastMetric = report;
      this.#pending = undefined;
      this.#clearCompileTimer();
      this.#show("reloaded", this.#reloadedTooltip());
      return;
    }
    // Host activity right after a reload means that device applied the patch.
    const host = this.#devices.get(frame.hostId);
    if (frame.hostId !== 0 && host && this.#state === "reloaded" && !this.#appliedOn) {
      this.#appliedOn = labelOf(host);
      this.#show("reloaded", this.#reloadedTooltip());
    }
  }

  #reloadedTooltip(): string {
    const metric = this.#lastMetric;
    const compiled = metric
      ? `Compiled in ${metric.latencyMs.toFixed(2)} ms (${metric.treeSize} nodes) — patch shipped`
      : "Patch shipped";
    const count = this.#devices.size;
    const attached =
      count === 0 ? "no device attached" : `${count} ${count === 1 ? "device" : "devices"} attached`;
    const applied = this.#appliedOn ? ` and applied on ${this.#appliedOn}` : "";
    return `${compiled} (${attached}${applied}).`;
  }
}
