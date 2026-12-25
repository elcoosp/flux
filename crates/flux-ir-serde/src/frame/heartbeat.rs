//! `Heartbeat` frame (Appendix D §D.12.5) — D.12 header shape with `seq` at
//! offset 6 and no payload. FLUX-088 split of former `frame.rs`.

use super::core::{read_frame_type, write_magic_version};
use super::{Frame, FrameKind, PROTOCOL_VERSION};
use crate::wire::Writer;

/// A decoded `Heartbeat` frame (Appendix D §D.12.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeartbeatFrame {
    /// Protocol version.
    pub version: u8,
    /// Monotonic sequence number.
    pub seq: u32,
    /// Frame kind (always `Heartbeat`).
    pub kind: FrameKind,
}

impl Frame {
    /// Builds a `Heartbeat` frame.
    #[must_use]
    pub fn heartbeat(seq: u32) -> HeartbeatFrame {
        HeartbeatFrame {
            version: PROTOCOL_VERSION,
            seq,
            kind: FrameKind::Heartbeat,
        }
    }

    /// Decodes a `Heartbeat` frame.
    #[must_use]
    pub fn from_heartbeat_bytes(bytes: &[u8]) -> Option<HeartbeatFrame> {
        let (version, kind, payload) = read_frame_type(bytes).ok()?;
        if kind != FrameKind::Heartbeat {
            return None;
        }
        if payload.len() < 4 {
            return None;
        }
        let seq = u32::from_le_bytes(payload[0..4].try_into().unwrap());
        Some(HeartbeatFrame { version, seq, kind })
    }
}

impl HeartbeatFrame {
    /// Encodes the `Heartbeat` frame per Appendix D §D.12.5.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        w.u32(self.seq);
        w.into_vec()
    }
}
