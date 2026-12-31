/**
 * Decoder for the frames the dev server's DevTools bridge (`:7333`) ships to
 * its clients — the byte layout of `flux-ir-serde`'s telemetry codec
 * (`crates/flux-ir-serde/src/telemetry/{tagged,enriched_codec,core}.rs`):
 * little-endian integers, `u16`-length-prefixed UTF-8 strings and, per
 * telemetry event, a `u32` length prefix so a decoder can skip a tag it does
 * not know without desyncing the batch.
 *
 * Two frame kinds travel this link (ADR-0062), both `MAGIC(4) version(1)
 * kind(1)`:
 * - `0x13` tagged telemetry: `host_id(4) event_count(2) [events…]`, where
 *   `host_id` `0` marks server-originated events (perf records);
 * - `0x14` tagged host announce: `host_id(4) platform device capabilities`.
 *
 * Everything else on the wire (notably `0x11` DebugCommands, which travel to
 * the host) decodes to `undefined`.
 */

/** `MAGIC` of every Flux wire frame (`0x465C5558`). */
const MAGIC = 0x465c_5558;

/** Protocol versions this decoder accepts (`PROTOCOL_VERSION_MIN..=PROTOCOL_VERSION`). */
const VERSION_MIN = 2;
const VERSION_MAX = 3;

/** Frame kind: tagged telemetry batch (server → DevTools). */
export const FRAME_TAGGED_TELEMETRY = 0x13;
/** Frame kind: tagged host announce (server → DevTools). */
export const FRAME_HOST_ANNOUNCE_TAGGED = 0x14;

/** Event tag: the server's compile report (`MetricRecord` JSON). */
export const EVENT_PERF_RECORD = 0x07;

/** The known telemetry event tags and their names. */
const EVENT_KINDS: Readonly<Record<number, string>> = {
  0x01: "vm-step",
  0x02: "signal-write",
  0x03: "view-mutation",
  0x04: "handler-invocation",
  0x05: "network-request",
  0x06: "network-response",
  [EVENT_PERF_RECORD]: "perf-record",
};

/** One render-perf metric sample, as the dev server reports it per compile. */
export interface PerfMetric {
  /** The harness scenario the sample belongs to (e.g. `loopback-e2e`). */
  readonly scenario: string;
  /** The measured leg (`save-to-photon` or `patch-round-trip`). */
  readonly metric: string;
  /** Node count of the compiled tree the sample was taken on. */
  readonly treeSize: number;
  /** The sample's latency in milliseconds. */
  readonly latencyMs: number;
}

/** One event of a telemetry batch; `perf` is set for perf records only. */
export interface DevtoolsEvent {
  /** Raw wire tag. */
  readonly tag: number;
  /** The event's name, `unknown` for tags this decoder does not know. */
  readonly kind: string;
  /** The decoded metric for perf records. */
  readonly perf?: PerfMetric;
}

/** A telemetry batch tagged with the host that produced it (`0` = server). */
export interface TelemetryFrame {
  readonly kind: "telemetry";
  readonly hostId: number;
  readonly events: readonly DevtoolsEvent[];
}

/** A device identity announcement. */
export interface AnnounceFrame {
  readonly kind: "announce";
  readonly hostId: number;
  readonly platform: string;
  readonly device: string;
}

export type DevtoolsFrame = TelemetryFrame | AnnounceFrame;

/** A bounds-checked little-endian cursor over one frame. */
class Cursor {
  #offset = 0;

  constructor(private readonly bytes: Uint8Array) {}

  /** Whether `count` more bytes are available. */
  has(count: number): boolean {
    return this.#offset + count <= this.bytes.length;
  }

  u8(): number {
    const value = this.bytes[this.#offset];
    this.#offset += 1;
    return value;
  }

  u16(): number {
    const view = new DataView(this.bytes.buffer, this.bytes.byteOffset + this.#offset, 2);
    this.#offset += 2;
    return view.getUint16(0, true);
  }

  u32(): number {
    const view = new DataView(this.bytes.buffer, this.bytes.byteOffset + this.#offset, 4);
    this.#offset += 4;
    return view.getUint32(0, true);
  }

  /** `count` raw bytes; throws `RangeError` past the end of the frame. */
  take(count: number): Uint8Array {
    if (!this.has(count)) {
      throw new RangeError(`truncated frame: wanted ${count} bytes at offset ${this.#offset}`);
    }
    const slice = this.bytes.subarray(this.#offset, this.#offset + count);
    this.#offset += count;
    return slice;
  }

  /** A `u16`-length-prefixed UTF-8 string. */
  str(): string {
    return new TextDecoder().decode(this.take(this.u16()));
  }
}

/** The `MetricRecord` JSON a perf record carries, reduced to one metric. */
function perfMetric(json: string): PerfMetric | undefined {
  try {
    const parsed = JSON.parse(json) as {
      scenario?: unknown;
      kind?: unknown;
      tree_size?: unknown;
      samples?: { latency?: unknown }[];
    };
    const latency = parsed.samples?.[0]?.latency;
    if (typeof parsed.scenario !== "string" || typeof parsed.kind !== "string") {
      return undefined;
    }
    return {
      scenario: parsed.scenario,
      metric: parsed.kind,
      treeSize: typeof parsed.tree_size === "number" ? parsed.tree_size : 0,
      latencyMs: typeof latency === "number" ? latency : Number.NaN,
    };
  } catch {
    return undefined;
  }
}

function decodeTelemetry(cursor: Cursor): TelemetryFrame | undefined {
  const hostId = cursor.u32();
  const eventCount = cursor.u16();
  const events: DevtoolsEvent[] = [];
  for (let index = 0; index < eventCount; index += 1) {
    const length = cursor.u32();
    if (!cursor.has(length)) {
      return undefined;
    }
    const body = new Cursor(cursor.take(length));
    const tag = body.u8();
    const kind = EVENT_KINDS[tag] ?? "unknown";
    const perf = tag === EVENT_PERF_RECORD && body.has(2) ? perfMetric(body.str()) : undefined;
    events.push(perf ? { tag, kind, perf } : { tag, kind });
  }
  return { kind: "telemetry", hostId, events };
}

function decodeAnnounce(cursor: Cursor): AnnounceFrame | undefined {
  if (!cursor.has(4)) {
    return undefined;
  }
  const hostId = cursor.u32();
  const platform = cursor.str();
  const device = cursor.str();
  return { kind: "announce", hostId, platform, device };
}

/**
 * Decodes one DevTools-bridge frame, or returns `undefined` when the bytes are
 * not a frame this link carries (wrong magic, unsupported protocol version,
 * another frame kind, truncation or a malformed metric).
 */
export function decodeDevtoolsFrame(bytes: Uint8Array): DevtoolsFrame | undefined {
  const cursor = new Cursor(bytes);
  if (!cursor.has(6) || cursor.u32() !== MAGIC) {
    return undefined;
  }
  const version = cursor.u8();
  if (version < VERSION_MIN || version > VERSION_MAX) {
    return undefined;
  }
  try {
    switch (cursor.u8()) {
      case FRAME_TAGGED_TELEMETRY:
        return decodeTelemetry(cursor);
      case FRAME_HOST_ANNOUNCE_TAGGED:
        return decodeAnnounce(cursor);
      default:
        return undefined;
    }
  } catch (RangeError) {
    // A truncated field ran past the end of the buffer: malformed, not a frame.
    return undefined;
  }
}
