// FLUX-026 — "Run on device" must print the LAN URL a physical device can
// attach to (the row: "launches `flux dev --ws-host 0.0.0.0` and prints the
// LAN URL"), honouring the project's `[dev] ws_port` in `flux.toml`.
//
// Run: `node --test test/` (after `npm run compile`).

import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { test } from "node:test";

const require = createRequire(import.meta.url);
const { devWsPort, lanDeviceUrls } = require("../dist/lanUrl.js");

test("lists one ws:// URL per non-internal IPv4 LAN address, skipping loopback and IPv6", () => {
  const urls = lanDeviceUrls(
    {
      lo: [{ address: "127.0.0.1", family: "IPv4", internal: true }],
      eth0: [
        { address: "192.168.1.7", family: "IPv4", internal: false },
        { address: "fe80::1", family: "IPv6", internal: false },
      ],
      wlan0: [{ address: "10.0.0.42", family: "IPv4", internal: false }],
      docker0: [{ address: "172.17.0.1", family: "IPv4", internal: false }],
    },
    7331,
  );
  assert.deepEqual(urls, ["ws://192.168.1.7:7331", "ws://10.0.0.42:7331", "ws://172.17.0.1:7331"]);
});

test("returns no URLs when only loopback is available", () => {
  assert.deepEqual(
    lanDeviceUrls({ lo: [{ address: "127.0.0.1", family: "IPv4", internal: true }] }, 7331),
    [],
  );
});

test("reads the patch-channel port from the project's [dev] section only", () => {
  const manifest = '[project]\nname = "counter"\nentry = "main.flux"\nws_port = 9999\n\n[dev]\nws_port = 8800\nhttp_port = 8801\n';
  assert.equal(devWsPort(manifest, 7331), 8800);
  assert.equal(devWsPort('[project]\nname = "x"\n', 7331), 7331);
  assert.equal(devWsPort(undefined, 7331), 7331);
  assert.equal(devWsPort("[dev]\nws_port = \"not a number\"\n", 7331), 7331);
  assert.equal(devWsPort("[dev]\nws_port = 70000\n", 7331), 7331);
});
