//! `Hello` handshake frame (Appendix D §D.12.1) — D.12 header shape, no
//! sequence number. FLUX-088 split of former `frame.rs`.

use super::core::{read_frame_type, write_magic_version};
use super::str::{decode_str, encode_str, r_ensure_capacity, read_u32};
use super::{Frame, FrameKind, PROTOCOL_VERSION};
use crate::wire::Writer;

/// A decoded `Hello` handshake frame (Appendix D §D.12.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelloFrame {
    /// Protocol version.
    pub version: u8,
    /// Frame kind (always `Hello`).
    pub kind: FrameKind,
    /// Host platform, e.g. `"ios"` or `"android"`.
    pub platform: String,
    /// Device model string.
    pub device: String,
    /// `(capability, version, features)` triples advertised by the host.
    pub capabilities: Vec<(String, u32, Vec<String>)>,
    /// Optional pairing token. When the server is started with a token, the host
    /// must present the same one or the handshake is rejected (Appendix D §D.12.1,
    /// `flux dev --token`). Absent on the wire means "no token presented".
    pub token: Option<String>,
}

impl Frame {
    /// Builds a `Hello` handshake frame (Appendix D §D.12.1).
    #[must_use]
    pub fn hello(
        platform: &str,
        device: &str,
        capabilities: &[(String, u32, Vec<String>)],
    ) -> HelloFrame {
        HelloFrame {
            version: PROTOCOL_VERSION,
            kind: FrameKind::Hello,
            platform: platform.to_owned(),
            device: device.to_owned(),
            capabilities: capabilities.to_vec(),
            token: None,
        }
    }

    /// Builds a `Hello` handshake frame carrying a pairing `token` (Appendix D
    /// §D.12.1, `flux dev --token`).
    #[must_use]
    pub fn hello_with_token(
        platform: &str,
        device: &str,
        capabilities: &[(String, u32, Vec<String>)],
        token: &str,
    ) -> HelloFrame {
        HelloFrame {
            version: PROTOCOL_VERSION,
            kind: FrameKind::Hello,
            platform: platform.to_owned(),
            device: device.to_owned(),
            capabilities: capabilities.to_vec(),
            token: Some(token.to_owned()),
        }
    }

    /// Decodes a `Hello` frame, or `None` on a malformed/short buffer.
    #[must_use]
    pub fn from_hello_bytes(bytes: &[u8]) -> Option<HelloFrame> {
        let (version, kind, payload) = read_frame_type(bytes).ok()?;
        if kind != FrameKind::Hello {
            return None;
        }
        let mut pos = 0;
        let platform = decode_str(payload, &mut pos, version).ok()?;
        let device = decode_str(payload, &mut pos, version).ok()?;
        let cap_count =
            u16::from_le_bytes([payload.get(pos).copied()?, payload.get(pos + 1).copied()?])
                as usize;
        r_ensure_capacity(payload, pos, cap_count, "hello.capabilities")?;
        pos += 2;
        let mut capabilities = Vec::with_capacity(cap_count);
        for _ in 0..cap_count {
            let name = decode_str(payload, &mut pos, version).ok()?;
            let ver = read_u32(payload, &mut pos, "hello.cap.ver").ok()?;
            let feat_count =
                u16::from_le_bytes([payload.get(pos).copied()?, payload.get(pos + 1).copied()?])
                    as usize;
            pos += 2;
            let mut feats = Vec::with_capacity(feat_count);
            for _ in 0..feat_count {
                feats.push(decode_str(payload, &mut pos, version).ok()?);
            }
            capabilities.push((name, ver, feats));
        }
        // The pairing token (u16 len + utf8) is the final field. It is optional on
        // the wire: an absent/short buffer means "no token presented", which keeps
        // the handshake backward-compatible with hosts built before this field
        // existed. Only the server's configured token policy turns absence into a
        // rejection (Appendix D §D.12.1).
        let token = if pos + 2 <= payload.len() {
            match decode_str(payload, &mut pos, version) {
                Ok(t) if !t.is_empty() => Some(t),
                _ => None,
            }
        } else {
            None
        };
        Some(HelloFrame {
            version,
            kind,
            platform,
            device,
            capabilities,
            token,
        })
    }
}

impl HelloFrame {
    /// Encodes the `Hello` frame per Appendix D §D.12.1.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        encode_str(&mut w, &self.platform);
        encode_str(&mut w, &self.device);
        w.u16_len(self.capabilities.len(), "frame.capabilities");
        for (name, ver, feats) in &self.capabilities {
            encode_str(&mut w, name);
            w.u32(*ver);
            w.u16_len(feats.len(), "frame.capability.features");
            for f in feats {
                encode_str(&mut w, f);
            }
        }
        // Pairing token (version-aware len + utf8: u32 in v3, u16 in v2).
        // Encoded last so older decoders that stop reading after the
        // capabilities still parse this frame; an absent token is written as
        // a zero-length string (treated as "no token"). Must go through
        // `encode_str` (not a hardcoded `u16(0)`) so the prefix width matches
        // this frame's version byte.
        encode_str(&mut w, self.token.as_deref().unwrap_or(""));
        w.into_vec()
    }
}
