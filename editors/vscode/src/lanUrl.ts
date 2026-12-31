/**
 * "Run on device" addressing (FLUX-026): the LAN URL a physical device uses to
 * reach a dev server started with `flux dev --ws-host 0.0.0.0`.
 *
 * The server itself only prints the address it bound (`ws://0.0.0.0:7331`),
 * which a phone cannot dial; the dialable form is `ws://<LAN IPv4>:<ws_port>`
 * where the port is the project's `[dev] ws_port` in `flux.toml` when set and
 * the spec default (`:7331`) otherwise.
 */

import * as os from "os";

/** The spec default patch-channel port (`flux dev --ws-port`). */
export const DEFAULT_WS_PORT = 7331;

/** An IPv4 address a device on the same LAN can dial. */
function isLanIpv4(info: os.NetworkInterfaceInfo): boolean {
  if (info.family !== "IPv4" || info.internal) {
    return false;
  }
  // Link-local (169.254.0.0/16) is reachable only by accident; skip it.
  return !info.address.startsWith("169.254.");
}

/**
 * One `ws://<address>:<wsPort>` URL per non-internal IPv4 address of this
 * machine, in interface order — the URLs a phone on the LAN can attach to.
 */
export function lanDeviceUrls(
  interfaces: NodeJS.Dict<os.NetworkInterfaceInfo[]>,
  wsPort: number,
): string[] {
  const urls: string[] = [];
  for (const name of Object.keys(interfaces)) {
    for (const info of interfaces[name] ?? []) {
      if (isLanIpv4(info)) {
        urls.push(`ws://${info.address}:${wsPort}`);
      }
    }
  }
  return urls;
}

/**
 * The patch-channel port a project configures: `[dev] ws_port` in its
 * `flux.toml`, or `fallback` when there is no manifest, no such key, or the
 * value is not a port number.
 */
export function devWsPort(manifest: string | undefined, fallback: number): number {
  if (!manifest) {
    return fallback;
  }
  const dev = /\[dev\]([^[]*)/.exec(manifest)?.[1];
  const match = dev && /^\s*ws_port\s*=\s*(\d+)\s*(?:#.*)?$/m.exec(dev);
  if (!match) {
    return fallback;
  }
  const port = Number(match[1]);
  return Number.isInteger(port) && port >= 1 && port <= 65_535 ? port : fallback;
}

/** The LAN URLs for this machine and `wsPort`, read from the real interfaces. */
export function localDeviceUrls(wsPort: number): string[] {
  return lanDeviceUrls(os.networkInterfaces(), wsPort);
}
