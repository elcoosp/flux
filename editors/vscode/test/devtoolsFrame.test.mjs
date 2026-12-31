// FLUX-026 — the DevTools bridge frame decoder, against the byte layout the
// Rust codec emits (`crates/flux-ir-serde/src/telemetry/{tagged,enriched_codec,
// core}.rs`: little-endian, `MAGIC(4) version(1) kind(1)`, `u16`-prefixed
// strings, each telemetry event `u32`-length-prefixed).
//
// Run: `node --test test/` (after `npm run compile`).

import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { test } from "node:test";

const require = createRequire(import.meta.url);
const { decodeDevtoolsFrame } = require("../dist/devtoolsFrame.js");

const MAGIC = Buffer.from([0x58, 0x55, 0x5c, 0x46]); // 0x465C5558 little-endian

function u16(n) {
  const b = Buffer.alloc(2);
  b.writeUInt16LE(n, 0);
  return b;
}

function u32(n) {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(n, 0);
  return b;
}

/** `u16`-length-prefixed UTF-8 string bytes (the codec's `encode_str`). */
function str(text) {
  return Buffer.concat([u16(Buffer.byteLength(text)), Buffer.from(text, "utf8")]);
}

/** `tag body` as one `u32`-length-prefixed event. */
function event(tag, body = Buffer.alloc(0)) {
  const tagged = Buffer.concat([Buffer.from([tag]), body]);
  return Buffer.concat([u32(tagged.length), tagged]);
}

/** `MAGIC version(3) 0x13 host_id event_count [events…]`. */
function telemetry(hostId, events) {
  return Buffer.concat([MAGIC, Buffer.from([3, 0x13]), u32(hostId), u16(events.length), ...events]);
}

function perfRecord(json) {
  return event(0x07, str(json));
}

/** `MAGIC version(3) 0x14 host_id platform device capabilities(0)`. */
function announce(hostId, platform, device) {
  return Buffer.concat([MAGIC, Buffer.from([3, 0x14]), u32(hostId), str(platform), str(device), u16(0)]);
}

test("decodes a server perf record as untagged telemetry carrying the metric", () => {
  const json =
    '{"scenario":"loopback-e2e","kind":"save-to-photon","tree_size":4,"samples":[{"latency":0.612664}]}';
  assert.deepEqual(decodeDevtoolsFrame(telemetry(0, [perfRecord(json)])), {
    kind: "telemetry",
    hostId: 0,
    events: [
      {
        tag: 0x07,
        kind: "perf-record",
        perf: { scenario: "loopback-e2e", metric: "save-to-photon", treeSize: 4, latencyMs: 0.612664 },
      },
    ],
  });
});

test("skips event bodies it does not decode via their length prefix, including future tags", () => {
  // ViewMutation (0x03): node_id(4) native_view_id(8) parent_id(4) kind(1) frame(1) span(1) name.
  const viewMutation = event(0x03, Buffer.concat([u32(3), Buffer.alloc(8, 7), u32(1), Buffer.from([1, 0, 0]), str("Counter")]));
  const future = event(0x2a, Buffer.from([1, 2, 3]));
  assert.deepEqual(decodeDevtoolsFrame(telemetry(5, [viewMutation, future])), {
    kind: "telemetry",
    hostId: 5,
    events: [{ tag: 0x03, kind: "view-mutation" }, { tag: 0x2a, kind: "unknown" }],
  });
});

test("decodes a tagged host announce with its device identity", () => {
  assert.deepEqual(decodeDevtoolsFrame(announce(7, "ios", "iPhone 15")), {
    kind: "announce",
    hostId: 7,
    platform: "ios",
    device: "iPhone 15",
  });
});

test("rejects wrong magic, unsupported versions, foreign kinds and truncation", () => {
  const badMagic = announce(1, "ios", "sim");
  badMagic[0] = 0;
  assert.equal(decodeDevtoolsFrame(badMagic), undefined);

  const oldVersion = announce(1, "ios", "sim");
  oldVersion[4] = 1; // below PROTOCOL_VERSION_MIN (2)
  assert.equal(decodeDevtoolsFrame(oldVersion), undefined);

  const foreignKind = announce(1, "ios", "sim");
  foreignKind[5] = 0x11; // a DebugCommand travels the host link, never this one
  assert.equal(decodeDevtoolsFrame(foreignKind), undefined);

  const batch = telemetry(0, [perfRecord("{}")]);
  assert.equal(decodeDevtoolsFrame(batch.subarray(0, batch.length - 3)), undefined);
  assert.equal(decodeDevtoolsFrame(Buffer.alloc(3)), undefined);
});
