# ADR-0062: DevTools multi-device attribution — tagged host frames

- Status: Accepted
- Date: 2026-12-31
- Scope: `flux-ir-serde` (DevTools wire codec), `flux-devserver` debug bridge, `flux-devtools-ui`
- Supersedes: none
- Superseded by: none
- Related: ADR-0039 (DevTools wire extension), FLUX-061, FLUX-039

## Context

ADR-0039 gave the DevTools channel a telemetry and command path, but the
`EnrichedTelemetry` (`0x10` server → DevTools) and `HostAnnounce` (`0x12`)
frames carry **no host discriminator**. All hosts of one dev server stream
through one merged broadcast, so when two devices are connected at once (the
FLUX-061 scenario: iOS + Android side by side), a DevTools client can only
attribute each event to *whichever host announced most recently* — the
per-event keying the FLUX-061 Solution names ("keyed by the
`EnrichedTelemetryEvent` source") is unsatisfiable on the old wire. The
FLUX-061 status note blocked on exactly this extension.

## Decision

Extend the ADR-0039 frame registry with two **server → DevTools** kinds. The
dev server assigns each accepted host connection a stable id (a monotonically
increasing `u32`, `0` reserved as "no identity") at the `Hello` handshake and
stamps every DevTools-bound frame with the id of the connection that produced
it:

1. **`TaggedTelemetry` (`0x13`, Server → DevTools)** — the enriched telemetry
   batch with the originating host id:
   `MAGIC(4) version(1) kind(0x13) host_id(4) event_count(2) [events...]`.
2. **`TaggedHostAnnounce` (`0x14`, Server → DevTools)** — the `0x12`
   identity payload with the id prepended after the kind byte:
   `MAGIC(4) version(1) kind(0x14) host_id(4) platform device capabilities`.

The id semantics: stable for the lifetime of one host connection (every
announce and every telemetry frame of that connection carries the same id);
per-connection, not per-device — a reconnect is a new connection with a new
id, so a DevTools session does not silently merge two connection lifetimes of
the same physical device.

The DevTools client (`wire_client::ingest_message`) decodes `0x13`/`0x14`
first and routes each event into the session of the connection that emitted
it (`DevToolsState::handle_telemetry_for`), keyed by the id; `0x12`/`0x10`
legacy kinds keep their codecs and their active-key fallback path, so a new
client against an old server and an old client against a new server both
degrade to the pre-ADR behavior (dropped-with-warning for unknown kinds, not
corruption). The router replays *every* cached announce and the tagged
telemetry batch on DevTools connect, so a late-subscribing client learns all
current devices immediately.

## Consequences

- **No host change, no protocol bump.** Host-facing frames (`Hello`, `Init`,
  `Delta`, `0x10` host telemetry, `0x11` DebugCommand) are byte-identical to
  the ADR-0059 v3 layouts, so `PROTOCOL_VERSION` stays `3` and neither the
  Kotlin nor the Swift decoder changes. The extension only reshapes the
  server's DevTools-bound output, whose only consumer (`flux-devtools-ui`)
  ships in lockstep.
- **Per-event attribution is real.** Two simultaneous hosts stay two
  independent streams even when they report identical platform+device
  identities (two identical simulators): the `DevToolsState` session map keys
  tagged sessions by the connection id, which disambiguates identity
  collisions.
- **Kind isolation is enforced by the codec.** `0x13`/`0x14` frames fail to
  decode as any `0x10`/`0x12` frame and vice versa (pinned by
  `telemetry_round_trip.rs`), so a misrouted frame is impossible rather than
  mis-parsed.
- Fuzz coverage of the `0x12` announce (ADR-0039) is unchanged; the tagged
  frames are round-trip + conformance tested in `telemetry_round_trip.rs`.

## Alternatives considered

- **Bump `PROTOCOL_VERSION` and add an id field to the shared `0x10`/`0x12`
  layouts**: rejected — a global bump forces every host rebuild for a change
  hosts never observe, and mixing tagged and untagged shapes under one kind
  byte would make a host telemetry frame mis-decodable as an enriched batch.
- **Derive the id from platform+device on the client**: rejected — identical
  devices collide (the exact bug this ADR fixes); the server is the only
  party that knows which connection a frame came from.
- **Have hosts self-report a stable device GUID in `Hello`**: rejected for
  now — per-device identity would survive reconnects but requires a
  host-side wire change (ADR + protocol bump + both hosts); per-connection
  attribution solves FLUX-061's simultaneous-hosts scenario with none of
  that.
