//! The `0x10` telemetry batch frame containers (Appendix D §D.12).
//!
//! [`TelemetryFrame`] carries the raw host → server events;
//! [`EnrichedTelemetryFrame`] the server-enriched ones (same byte layout, the
//! only difference is the event payload type). The event codecs live in
//! [`super::event_codec`] / [`super::enriched_codec`].

use crate::frame::{MAGIC, PROTOCOL_VERSION, PROTOCOL_VERSION_MIN};
use crate::wire::{Reader, Writer};

use super::FRAME_TELEMETRY;
use super::enriched::EnrichedTelemetryEvent;
use super::event::TelemetryEvent;

/// Layout: `MAGIC(4) version(1) kind(0x10) event_count(2) [events...]`.
#[derive(Clone, Debug, PartialEq)]
pub struct TelemetryFrame {
    /// Protocol version.
    pub version: u8,
    /// Number of contained events.
    pub event_count: u16,
    /// The batched telemetry events (raw, host → server).
    pub events: Vec<TelemetryEvent>,
}

/// A `Telemetry` frame whose payload is server-enriched (server → DevTools).
///
/// Shares the byte layout of [`TelemetryFrame`] (the same `0x10` kind); the
/// only difference is the event payload type.
#[derive(Clone, Debug, PartialEq)]
pub struct EnrichedTelemetryFrame {
    /// Protocol version.
    pub version: u8,
    /// Number of contained events.
    pub event_count: u16,
    /// The batched enriched telemetry events.
    pub events: Vec<EnrichedTelemetryEvent>,
}

impl TelemetryFrame {
    /// Encodes this frame per Appendix D §D.12 (kind `0x10`).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        w.u32(MAGIC);
        w.u8(self.version);
        w.u8(FRAME_TELEMETRY);
        w.u16(self.event_count);
        for event in &self.events {
            event.encode_into(&mut w);
        }
        w.into_vec()
    }

    /// Decodes a `Telemetry` frame, or `None` if the header is malformed or the
    /// frame kind is not `0x10`.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<TelemetryFrame> {
        let mut r = Reader::new(bytes);
        let magic = r.u32("telemetry.magic").ok()?;
        if magic != MAGIC {
            return None;
        }
        let version = r.u8("telemetry.version").ok()?;
        if !(PROTOCOL_VERSION_MIN..=PROTOCOL_VERSION).contains(&version) {
            return None;
        }
        let kind = r.u8("telemetry.kind").ok()?;
        if kind != FRAME_TELEMETRY {
            return None;
        }
        let event_count = r.u16("telemetry.event_count").ok()?;
        let mut events = Vec::with_capacity(event_count as usize);
        for _ in 0..event_count {
            match TelemetryEvent::decode_from(&mut r) {
                Ok(event) => events.push(event),
                // Truncation inside the batch is fatal for the whole frame.
                Err(_) => return None,
            }
        }
        Some(TelemetryFrame {
            version,
            event_count,
            events,
        })
    }
}

impl EnrichedTelemetryFrame {
    /// Encodes this frame per Appendix D §D.12 (kind `0x10`).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        w.u32(MAGIC);
        w.u8(self.version);
        w.u8(FRAME_TELEMETRY);
        w.u16(self.event_count);
        for event in &self.events {
            event.encode_into(&mut w);
        }
        w.into_vec()
    }

    /// Decodes an enriched `Telemetry` frame, or `None` if malformed.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<EnrichedTelemetryFrame> {
        let mut r = Reader::new(bytes);
        let magic = r.u32("telemetry.magic").ok()?;
        if magic != MAGIC {
            return None;
        }
        let version = r.u8("telemetry.version").ok()?;
        if !(PROTOCOL_VERSION_MIN..=PROTOCOL_VERSION).contains(&version) {
            return None;
        }
        let kind = r.u8("telemetry.kind").ok()?;
        if kind != FRAME_TELEMETRY {
            return None;
        }
        let event_count = r.u16("telemetry.event_count").ok()?;
        let mut events = Vec::with_capacity(event_count as usize);
        for _ in 0..event_count {
            match EnrichedTelemetryEvent::decode_from(&mut r) {
                Ok(event) => events.push(event),
                Err(_) => return None,
            }
        }
        Some(EnrichedTelemetryFrame {
            version,
            event_count,
            events,
        })
    }
}
