//! `Delta` (patch) frame (Appendix D §D.1) — the generic D.1 header:
//! `magic(4) version(1) frame_type(1)=0x04 seq(4) flags(1) patch_count(2)
//! handler_count(2) string_count(2)`, payload at offset 16. FLUX-088 split
//! of former `frame.rs`.

use super::core::{decode_closures, read_frame_type, write_closures, write_magic_version};
use super::{FLAG_NODE_HAS_SIGNAL_DEPS, Frame, FrameKind, PROTOCOL_VERSION};
use crate::wire::{
    NodeSignalMeta, Reader, WireError, Writer, decode_patch, decode_signal_meta_section,
    decode_string_entry, encode_patch, encode_signal_meta_section, encode_string_entry,
};
use flux_ir::ClosureIR;
use flux_syntax::{Patch, StringId};

/// A decoded `Delta` (patch) frame.
#[derive(Clone, Debug)]
pub struct DeltaFrame {
    /// Protocol version.
    pub version: u8,
    /// Monotonic sequence number.
    pub seq: u32,
    /// Frame kind (always `Delta`).
    pub kind: FrameKind,
    /// Delta flags (D.1 bitfield).
    pub flags: u8,
    /// Patch stream.
    pub patches: Vec<Patch>,
    /// Newly interned strings carried by this frame.
    pub strings: Vec<(StringId, String)>,
    /// Handler closures carried by this frame (Gap G1). Empty when the delta
    /// introduces no new handlers.
    pub closures: Vec<ClosureIR>,
    /// ADR-0027 (FA-IRWIRE) per-node signal-graph metadata (T13/T14), present
    /// only when `flags` carries `FLAG_NODE_HAS_SIGNAL_DEPS`. Empty otherwise
    /// (back-compatible decode).
    pub signal_meta: Vec<NodeSignalMeta>,
}

impl Frame {
    /// Builds a `Delta` frame carrying `patches`, a string delta and a handler
    /// closure delta.
    #[must_use]
    pub fn delta(
        seq: u32,
        flags: u8,
        patches: &[Patch],
        strings: &[(StringId, String)],
        closures: &[ClosureIR],
        signal_meta: &[NodeSignalMeta],
    ) -> DeltaFrame {
        DeltaFrame {
            version: PROTOCOL_VERSION,
            seq,
            kind: FrameKind::Delta,
            flags,
            patches: patches.to_vec(),
            strings: strings.to_vec(),
            closures: closures.to_vec(),
            signal_meta: signal_meta.to_vec(),
        }
    }

    /// Decodes a `Delta` frame.
    pub fn from_delta_bytes(bytes: &[u8]) -> Result<DeltaFrame, WireError> {
        let (version, kind, payload) = read_frame_type(bytes)?;
        if kind != FrameKind::Delta {
            return Err(WireError::InvalidTag {
                tag: 0,
                context: "frame.kind.delta",
                at: 5,
            });
        }
        // Read the fixed D.1 header through the bounds-checked `Reader` rather
        // than raw indexing. The header is `seq(4) flags(1) patch_count(2)
        // handler_count(2) string_count(2)` = 11 bytes; indexing `payload[10]`
        // when the payload is exactly 10 bytes would panic on attacker input
        // (libFuzzer flagged this as an out-of-bounds read → abort). The `Reader`
        // yields `WireError::Truncated` instead, so the decoder stays total.
        let mut r = Reader::with_version(payload, version);
        let seq = r.u32("delta.seq")?;
        let flags = r.u8("delta.flags")?;
        let patch_count = r.count("delta.patch_count")? as usize;
        let handler_count = r.count("delta.handler_count")? as usize;
        let str_count = r.count("delta.string_count")? as usize;
        // Round-21 adversarial: the guards below ran *after* `with_capacity`,
        // so a mutated count still triggered the huge allocation before the
        // check could reject it. Allocate only once the count is proven
        // satisfiable by the remaining bytes.
        r.ensure_capacity(patch_count, "delta.patches")?;
        let mut patches = Vec::with_capacity(patch_count);
        for _ in 0..patch_count {
            patches.push(decode_patch(&mut r)?);
        }
        r.ensure_capacity(str_count, "delta.strings")?;
        let mut strings = Vec::with_capacity(str_count);
        for _ in 0..str_count {
            strings.push(decode_string_entry(&mut r)?);
        }
        // D.12 handler section (Gap G1): shared blob, then HandlerDef stream.
        let closures = decode_closures(&mut r)?;
        // T-316.6: validate the D.1 `handler_count` header against the decoded
        // closure count. A mismatch means the server and host disagree on layout.
        if closures.len() != handler_count {
            return Err(WireError::HandlerCountMismatch {
                at: r.pos(),
                expected: handler_count as u32,
                // Diagnostic-only field: saturate rather than panic/truncate.
                // A silently-wrapped count here changes only the message, but
                // saturating keeps the value honest (audit H14 consistency).
                actual: u32::try_from(closures.len()).unwrap_or(u32::MAX),
            });
        }
        // ADR-0027 (FA-IRWIRE): `signal_meta` section, present only when the
        // Delta `flags` carry `FLAG_NODE_HAS_SIGNAL_DEPS`.
        let signal_meta = if flags & FLAG_NODE_HAS_SIGNAL_DEPS != 0 {
            decode_signal_meta_section(&mut r)?
        } else {
            Vec::new()
        };
        Ok(DeltaFrame {
            version,
            seq,
            kind,
            flags,
            patches,
            strings,
            closures,
            signal_meta,
        })
    }
}

impl DeltaFrame {
    /// Fallible convenience: encodes to a fresh `Vec<u8>`.
    ///
    /// # Errors
    ///
    /// See [`Self::try_encode_into`].
    pub fn try_to_bytes(&self) -> Result<Vec<u8>, WireError> {
        let mut buf = Vec::new();
        self.try_encode_into(&mut buf)?;
        Ok(buf)
    }

    /// Encodes the `Delta` frame per Appendix D §D.1 + §D.2/§D.9 + §D.12 handler section.
    ///
    /// Panics on encoder overflow. Prefer [`Self::try_to_bytes`] in production.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.try_to_bytes()
            .expect("frame.delta.to_bytes: value exceeds wire length limits")
    }

    /// Encodes this frame, appending to `buf` (which is cleared first).
    ///
    /// The dev server emits a `Delta` on every hot-reload edit; reusing one
    /// scratch buffer across frames avoids a fresh heap allocation per edit
    /// (OPT-B). `buf` keeps its capacity between calls, so after warm-up the
    /// hot path performs no allocation at all.
    /// Fallible frame encoder. Returns [`WireError::LengthExceedsU16`] when a
    /// length-prefixed section exceeds the wire format's `u16` width.
    ///
    /// # Errors
    ///
    /// Returns [`WireError::LengthExceedsU16`] on an oversized patch count,
    /// closure count, string delta, or signal-meta section — the exact
    /// "user authored too many of something" case the audit's H14 called out.
    pub fn try_encode_into(&self, buf: &mut Vec<u8>) -> Result<(), WireError> {
        let mut w = Writer::from_vec(std::mem::take(buf));
        w.set_version(self.version);
        write_magic_version(&mut w, self.version);
        w.u8(self.kind.type_byte());
        w.u32(self.seq);
        w.u8(self.flags);
        w.count_prefix(self.patches.len(), "frame.patches")?;
        w.count_prefix(self.closures.len(), "frame.closures")?;
        w.count_prefix(self.strings.len(), "frame.strings")?;
        for patch in &self.patches {
            encode_patch(&mut w, patch)?;
        }
        for (id, text) in &self.strings {
            encode_string_entry(&mut w, *id, text)?;
        }
        write_closures(&mut w, &self.closures)?;
        if self.flags & FLAG_NODE_HAS_SIGNAL_DEPS != 0 {
            encode_signal_meta_section(&mut w, &self.signal_meta)?;
        }
        *buf = w.into_vec();
        Ok(())
    }

    /// Encodes this frame, appending to `buf` (which is cleared first).
    ///
    /// Panics on encoder overflow — prefer [`Self::try_encode_into`] in
    /// production paths (see the `InitFrame` counterpart for the H14
    /// rationale).
    pub fn encode_into(&self, buf: &mut Vec<u8>) {
        self.try_encode_into(buf)
            .expect("frame.delta.encode: value exceeds wire length limits");
    }
}
