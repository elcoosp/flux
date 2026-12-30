---
id: FLUX-061
status: done
lane: LANE-P
phase: "Phase 4"
blocked_by: []
labels:
  - devtools
  - multi-device
source: CHANGELOG.md §PRD-P (deferred: "multi-device connect")
related_adrs:
  - ADR-0039
---

# FLUX-061: DevTools multi-device connect

- **Lane:** LANE-P (Phase 4)
- **Depends on:** none (the `:7333` DevTools endpoint already broadcasts)
- **Source:** `CHANGELOG.md` §PRD-P deferred
- **Related ADRs:** ADR-0039

## Problem Statement

PRD-P deferred "multi-device connect": connecting DevTools to more than one running
host simultaneously (needed the moment someone tests iOS+Android side by side). The
server already broadcasts telemetry to all connected DevTools clients.

## Solution

Extend `flux-devtools-ui`'s `wire_client` to manage multiple simultaneous host
connections (per-host tabs/sessions), keyed by the `EnrichedTelemetryEvent`
source. The server side already supports N clients.

## Implementation Decisions

- No server change needed — the broadcast model already supports multi-client.
- Each device is a session in the existing `DevToolsState`.

## Testing Decisions

- A test with two mock hosts asserts both streams are rendered independently.

## Out of Scope

- The on-device demo evidence (FLUX-062).

## Status (2026-08-29, attribution closed 2026-12-31)

**Multi-device session model — DONE (verified).** `DevToolsState` gained a
per-host session map (`sessions: RwLock<BTreeMap<HostKey, DeviceSession>>`) and
an `active` routing key. `set_host` now inserts/updates a `DeviceSession` keyed
by a `HostKey` derived from the `HostAnnounce` identity (platform+device) and
marks it active; `handle_telemetry` routes events into the active session (which
owns its own `ReconstructedState` + `TimelineBuffer`) while mirroring into the
legacy single-host fields so the existing `timeline_len`/`vm_state`/`state_at`
API stays stable. New accessors: `session_state`, `active_host_key` (plus
`host_keys` for the picker). Test `two_hosts_make_two_sessions` asserts two
announces with distinct identities yield two independent sessions with
correctly-sized timelines. `cargo test -p flux-devtools-ui --lib` green; fmt +
clippy `-D warnings` clean.

**Per-event attribution — DONE (ADR-0062, landed 2026-12-31).** The 2026-08-29
note below blocked the row's `EnrichedTelemetryEvent`-source keying on a wire
extension; ADR-0062 lands it. The dev server assigns each accepted host
connection a stable `host_id` (`u32`, monotonic, `0` = no identity) at
handshake and stamps every DevTools-bound frame with the id of the connection
that produced it: `0x13 TaggedTelemetry` (enriched batch + host id) and
`0x14 TaggedHostAnnounce` (identity + host id) extend the ADR-0039 registry
without touching any host-facing frame, so `PROTOCOL_VERSION` stays `3`. The
router keeps a per-id announce map and replays every identity plus the tagged
telemetry on DevTools connect; `wire_client::ingest_message` routes tagged
events via `DevToolsState::handle_telemetry_for` into the session of the
connection that emitted them (`HostKey`'s `id` field takes precedence per its
own doc note), so two hosts reporting identical identities (two identical
simulators) stay distinct sessions and attribution never follows the
most-recent announcer. The legacy `0x10`/`0x12` kinds keep their codecs and
the active-key fallback path.

**Original protocol-gap note (2026-08-29, resolved by ADR-0062):** the
issue's stated keying "by the `EnrichedTelemetryEvent` source" was not
satisfiable then: `EnrichedTelemetryEvent` and the `Telemetry`/
`EnrichedTelemetry` frames carried **no** host/source discriminator (verified
in `flux-ir-serde/src/telemetry.rs`), and the `:7333` DevTools endpoint
broadcast a single merged stream, so with two hosts streaming on the *same*
connection events could only be attributed to whichever host announced most
recently.

