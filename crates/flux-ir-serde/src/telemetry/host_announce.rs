//! The `0x12` HostAnnounce frame (Server → DevTools, Appendix D §D.12).
//!
//! Sent once per host connection so the DevTools client knows *which* device
//! it is inspecting. The dev server learns this from the host's `Hello`
//! handshake (`platform`, `device`, advertised `capabilities`) and forwards it
//! to every subscribed DevTools client.

use crate::frame::{MAGIC, PROTOCOL_VERSION, PROTOCOL_VERSION_MIN};
use crate::wire::{Reader, Writer};

use super::FRAME_HOST_ANNOUNCE;
use super::core::{decode_str, encode_str};

/// A `HostAnnounce` frame (Server → DevTools, Appendix D §D.12, kind `0x12`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostAnnounceFrame {
    /// Protocol version.
    pub version: u8,
    /// Host platform, e.g. `"ios"` or `"android"`.
    pub platform: String,
    /// Device model string (e.g. `UIDevice.current.model` on iOS).
    pub device: String,
    /// Capabilities the host advertised at handshake (`(name, version, features)`).
    pub capabilities: Vec<(String, u32, Vec<String>)>,
}

impl HostAnnounceFrame {
    /// Encodes this frame per Appendix D §D.12 (kind `0x12`).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        w.u32(MAGIC);
        w.u8(self.version);
        w.u8(FRAME_HOST_ANNOUNCE);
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

    /// Decodes a `HostAnnounce` frame, or `None` if malformed / wrong kind.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<HostAnnounceFrame> {
        let mut r = Reader::new(bytes);
        let magic = r.u32("host_announce.magic").ok()?;
        if magic != MAGIC {
            return None;
        }
        let version = r.u8("host_announce.version").ok()?;
        if !(PROTOCOL_VERSION_MIN..=PROTOCOL_VERSION).contains(&version) {
            return None;
        }
        let kind = r.u8("host_announce.kind").ok()?;
        if kind != FRAME_HOST_ANNOUNCE {
            return None;
        }
        let platform = decode_str(&mut r, "host_announce.platform").ok()?;
        let device = decode_str(&mut r, "host_announce.device").ok()?;
        let cap_count = r.u16("host_announce.cap_count").ok()? as usize;
        let mut capabilities = Vec::with_capacity(cap_count);
        for _ in 0..cap_count {
            let name = decode_str(&mut r, "host_announce.cap.name").ok()?;
            let ver = r.u32("host_announce.cap.ver").ok()?;
            let feat_count = r.u16("host_announce.cap.feat_count").ok()? as usize;
            let mut feats = Vec::with_capacity(feat_count);
            for _ in 0..feat_count {
                feats.push(decode_str(&mut r, "host_announce.cap.feat").ok()?);
            }
            capabilities.push((name, ver, feats));
        }
        Some(HostAnnounceFrame {
            version,
            platform,
            device,
            capabilities,
        })
    }
}
