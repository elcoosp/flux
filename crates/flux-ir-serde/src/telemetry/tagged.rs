//! The FLUX-061 tagged multi-device frames (Server → `DevTools`, ADR-0062).
//!
//! Extends the ADR-0039 frame registry with two kinds that carry the stable
//! per-connection `host_id` the dev server assigns at the `Hello` handshake:
//!
//! - [`TaggedTelemetryFrame`] (`0x13`) — the span-enriched telemetry batch,
//!   tagged with the originating host so a `DevTools` client can attribute
//!   every event to the connection that emitted it (the FLUX-061 keying
//!   "by the `EnrichedTelemetryEvent` source").
//! - [`TaggedHostAnnounceFrame`] (`0x14`) — the device identity, tagged with
//!   the same id so the client can resolve `host_id` → identity.
//!
//! Host-facing frames (`Hello`, `Init`, `Delta`, `0x10` Telemetry, `0x11`
//! `DebugCommand`) are untouched: only the server's `DevTools`-bound output
//! changes shape, so no host rebuild or `PROTOCOL_VERSION` bump is required.
//! The `0x12`/`0x10` legacy kinds keep their codecs for clients that decode
//! an older server's stream.

use crate::frame::{MAGIC, PROTOCOL_VERSION, PROTOCOL_VERSION_MIN};
use crate::wire::{Reader, Writer};

use super::core::{decode_str, encode_str};
use super::enriched::EnrichedTelemetryEvent;
use super::{FRAME_HOST_ANNOUNCE_TAGGED, FRAME_TAGGED_TELEMETRY};

/// A span-enriched telemetry batch tagged with its originating host
/// (`0x13`, Server → `DevTools`, ADR-0062).
///
/// Layout: `MAGIC(4) version(1) kind(0x13) host_id(4) event_count(2)
/// [events...]`. `host_id` is the server-assigned connection id (never `0` on
/// a live server; `0` means "no host identity" for the legacy single-host
/// fallback path).
#[derive(Clone, Debug, PartialEq)]
pub struct TaggedTelemetryFrame {
    /// Protocol version.
    pub version: u8,
    /// Server-assigned id of the host connection that produced these events.
    pub host_id: u32,
    /// Number of contained events.
    pub event_count: u16,
    /// The batched enriched telemetry events.
    pub events: Vec<EnrichedTelemetryEvent>,
}

/// A device identity tagged with its server-assigned host id (`0x14`,
/// Server → `DevTools`, ADR-0062).
///
/// Layout: `MAGIC(4) version(1) kind(0x14) host_id(4) platform device
/// capabilities` — the `HostAnnounceFrame` payload with the id prepended
/// after the kind byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaggedHostAnnounceFrame {
    /// Protocol version.
    pub version: u8,
    /// Server-assigned id of this host connection.
    pub host_id: u32,
    /// Host platform, e.g. `"ios"` or `"android"`.
    pub platform: String,
    /// Device model string (e.g. `UIDevice.current.model` on iOS).
    pub device: String,
    /// Capabilities the host advertised at handshake (`(name, version, features)`).
    pub capabilities: Vec<(String, u32, Vec<String>)>,
}

impl TaggedTelemetryFrame {
    /// Encodes this frame per ADR-0062 (kind `0x13`).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        w.u32(MAGIC);
        w.u8(self.version);
        w.u8(FRAME_TAGGED_TELEMETRY);
        w.u32(self.host_id);
        w.u16(self.event_count);
        for event in &self.events {
            event.encode_into(&mut w);
        }
        w.into_vec()
    }

    /// Decodes a tagged telemetry frame, or `None` if malformed / wrong kind.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<TaggedTelemetryFrame> {
        let mut r = Reader::new(bytes);
        let magic = r.u32("tagged_telemetry.magic").ok()?;
        if magic != MAGIC {
            return None;
        }
        let version = r.u8("tagged_telemetry.version").ok()?;
        if !(PROTOCOL_VERSION_MIN..=PROTOCOL_VERSION).contains(&version) {
            return None;
        }
        let kind = r.u8("tagged_telemetry.kind").ok()?;
        if kind != FRAME_TAGGED_TELEMETRY {
            return None;
        }
        let host_id = r.u32("tagged_telemetry.host_id").ok()?;
        let event_count = r.u16("tagged_telemetry.event_count").ok()?;
        let mut events = Vec::with_capacity(event_count as usize);
        for _ in 0..event_count {
            match EnrichedTelemetryEvent::decode_from(&mut r) {
                Ok(event) => events.push(event),
                // Truncation inside the batch is fatal for the whole frame.
                Err(_) => return None,
            }
        }
        Some(TaggedTelemetryFrame {
            version,
            host_id,
            event_count,
            events,
        })
    }
}

impl TaggedHostAnnounceFrame {
    /// Encodes this frame per ADR-0062 (kind `0x14`).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        w.u32(MAGIC);
        w.u8(self.version);
        w.u8(FRAME_HOST_ANNOUNCE_TAGGED);
        w.u32(self.host_id);
        encode_str(&mut w, &self.platform);
        encode_str(&mut w, &self.device);
        w.u16_len(self.capabilities.len(), "telemetry.capabilities");
        for (name, ver, feats) in &self.capabilities {
            encode_str(&mut w, name);
            w.u32(*ver);
            w.u16_len(feats.len(), "telemetry.capability.features");
            for f in feats {
                encode_str(&mut w, f);
            }
        }
        w.into_vec()
    }

    /// Decodes a tagged host-announce frame, or `None` if malformed.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<TaggedHostAnnounceFrame> {
        let mut r = Reader::new(bytes);
        let magic = r.u32("tagged_announce.magic").ok()?;
        if magic != MAGIC {
            return None;
        }
        let version = r.u8("tagged_announce.version").ok()?;
        if !(PROTOCOL_VERSION_MIN..=PROTOCOL_VERSION).contains(&version) {
            return None;
        }
        let kind = r.u8("tagged_announce.kind").ok()?;
        if kind != FRAME_HOST_ANNOUNCE_TAGGED {
            return None;
        }
        let host_id = r.u32("tagged_announce.host_id").ok()?;
        let platform = decode_str(&mut r, "tagged_announce.platform").ok()?;
        let device = decode_str(&mut r, "tagged_announce.device").ok()?;
        let cap_count = r.u16("tagged_announce.cap_count").ok()? as usize;
        let mut capabilities = Vec::with_capacity(cap_count);
        for _ in 0..cap_count {
            let name = decode_str(&mut r, "tagged_announce.cap.name").ok()?;
            let ver = r.u32("tagged_announce.cap.ver").ok()?;
            let feat_count = r.u16("tagged_announce.cap.feat_count").ok()? as usize;
            let mut feats = Vec::with_capacity(feat_count);
            for _ in 0..feat_count {
                feats.push(decode_str(&mut r, "tagged_announce.cap.feat").ok()?);
            }
            capabilities.push((name, ver, feats));
        }
        Some(TaggedHostAnnounceFrame {
            version,
            host_id,
            platform,
            device,
            capabilities,
        })
    }
}
