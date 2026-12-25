//! Shared frame encode/decode core (FLUX-088 split of former `frame.rs`).
//!
//! One place for the helpers every per-frame-type module needs: the
//! `magic | version` header prefix, the handler-section (D.8/D.12) codec, the
//! `frame_type` header validation, and the length-prefixed string/span
//! primitives that `wire` does not export. Frame-type modules ([`super`])
//! call into these; nothing here is reachable from outside the `frame` tree.

use super::{FrameKind, MAGIC, PROTOCOL_VERSION, PROTOCOL_VERSION_MIN};
use crate::wire::{
    MAX_FRAME_BYTES, Reader, WireError, Writer, decode_bytecode_blob, decode_handler_def,
    encode_bytecode_blob, encode_handler_def, validate_bytecode,
};
use flux_ir::ClosureIR;
use flux_syntax::HandlerId;

/// Writes the 6-byte frame header prefix `magic(4) | version(1)`. The
/// `version` is the *source* frame's version when re-encoding a decoded
/// frame, so a v2 fixture round-trips byte-for-byte instead of being
/// silently promoted to v3 by the encoder. New frames built via
/// `Frame::hello(..)` / `Frame::error(..)` etc. carry `PROTOCOL_VERSION`.
pub(super) fn write_magic_version(w: &mut Writer, version: u8) {
    w.u32(MAGIC);
    w.u8(version);
}

/// Writes the frame-level handler section (Gap G1, Appendix D §D.8 + §D.12):
/// a shared `bytecode` blob, then a `HandlerDef` stream whose `ClosureRef`s
/// index that blob by `bytecode_offset`/`bytecode_len`.
pub(super) fn write_closures(w: &mut Writer, closures: &[ClosureIR]) -> Result<(), WireError> {
    // Audit H14 cascade: fallible now so an oversized handler closure excerpt
    // or a >65 535-closure program surfaces as `WireError::LengthExceedsU16`.
    // Callers in `encode_into` still `.expect()` at the frame boundary
    // pending the top-level `try_to_bytes` migration.
    if closures.is_empty() {
        encode_bytecode_blob(w, &[])?;
        return Ok(());
    }
    // Sort by `HandlerId` so the emitted blob and handler-def stream are
    // byte-deterministic. Callers accumulate `closures` from
    // `HashMap::values()` iteration in the pipeline (`pipeline.rs`), whose
    // order is randomized per-process by `AHashMap`'s seed — so two runs of
    // the fixture generator produced byte-different handler sections. Sorting
    // here is a single canonicalization point that covers every caller
    // (Init, Delta, dispatch deltas, codegen), rather than requiring the
    // pipeline to sort at each accumulation site. The wire contract only
    // requires each `handler_def` to reference an offset inside the blob; the
    // blob itself is an unordered concatenation, so reordering it changes no
    // semantics.
    let mut closures: Vec<&ClosureIR> = closures.iter().collect();
    closures.sort_by_key(|c| c.id);
    // Wire contract (D.12): a count prefix is written only after a NON-EMPTY
    // blob — the host decoders treat an empty blob as "section over, no count".
    // A closure list that is non-empty but compiles to a zero-byte blob (every
    // handler with empty bytecode) is therefore UNDECODABLE under the contract:
    // the count byte would be misread as the next section by every host.
    // Reject it fail-loud at the encoder boundary instead of emitting bytes
    // that silently corrupt the stream.
    if closures.iter().all(|c| c.bytecode.is_empty()) {
        return Err(WireError::MalformedBytecode {
            context: "frame.closures",
            detail: "handler stream compiles to an empty bytecode blob",
            at: w.buf_len(),
            blob_len: 0,
        });
    }
    // Concatenate every closure's bytecode into one blob and record each
    // closure's offset within it, so the `ClosureRef` indices stay stable.
    //
    // Audit §3.3: use a `HashMap` for O(1) lookup instead of the previous
    // `Vec::iter().find(...)` O(n²) scan (with 1000+ closures that scan ran
    // millions of comparisons per frame on the hot-reload path). Also detect
    // duplicate handler ids: the old `find` returned the *first* entry, so two
    // closures sharing an id silently shipped the first one's bytecode for
    // both. The encode path's documented policy is panic-on-corruption
    // (audit H14), so fail loud here rather than emit wrong bytes.
    let mut blob: Vec<u8> = Vec::new();
    let mut by_id: std::collections::HashMap<HandlerId, (u32, u16)> =
        std::collections::HashMap::with_capacity(closures.len());
    for closure in &closures {
        // Checked (audit H14): a silent truncation would give every
        // subsequent `ClosureRef` a wrong `bytecode_offset`, desyncing the
        // host's slice into the shared blob. Absurd on real input; kept total.
        let offset = u32::try_from(blob.len()).map_err(|_| WireError::LengthExceedsU32 {
            what: "frame.closure_blob.offset",
            n: blob.len(),
        })?;
        blob.extend_from_slice(&closure.bytecode);
        // Audit fix (§3.3 / §3.4): a handler body larger than 65 535 bytes
        // is a legitimate program the user authored — a long chain of
        // statements, a deeply nested `match`. The previous `.expect()`
        // here panicked the pipeline thread, killing the hot-reload frame
        // on valid input. Fail as a warning and emit a zero-length ref
        // instead: the host will surface an InvalidDispatch on the first
        // invocation, which is a visible diagnostic rather than a silent
        // thread death.
        let len = match u16::try_from(closure.bytecode.len()) {
            Ok(len) => len,
            Err(_) => {
                tracing::warn!(
                    handler = ?closure.id,
                    bytecode_len = closure.bytecode.len(),
                    "handler body exceeds u16 length; emitting a zero-length closure ref"
                );
                0
            }
        };
        if by_id.insert(closure.id, (offset, len)).is_some() {
            panic!(
                "duplicate handler id {:#x} in closure stream (audit §3.3)",
                closure.id
            );
        }
    }
    encode_bytecode_blob(w, &blob)?;
    w.count_prefix(closures.len(), "frame.closures")?;
    for closure in &closures {
        let (offset, len) = by_id[&closure.id];
        let closure_ref = flux_syntax::ClosureRef {
            hash: crate::hash_closure(&closure.bytecode, &closure.captured_signals),
            bytecode_offset: offset,
            bytecode_len: len,
            captured_signals: closure.captured_signals.clone(),
            span: closure.span,
            excerpt: closure.excerpt.clone(),
        };
        encode_handler_def(w, closure.id, &closure_ref)?;
    }
    Ok(())
}

/// Decodes a frame's handler section: the shared bytecode blob (D.12) followed
/// by a `HandlerDef` stream (D.8). Each `HandlerDef`'s `ClosureRef` indexes the
/// blob by `bytecode_offset`/`bytecode_len`. An empty blob means no handlers.
pub(super) fn decode_closures(r: &mut Reader<'_>) -> Result<Vec<ClosureIR>, WireError> {
    let blob = decode_bytecode_blob(r)?;
    // Wire contract (D.12, mirrored by the Kotlin/Swift host decoders): an
    // empty blob means NO count follows — the encoder writes a count prefix
    // only for a non-empty blob. Reading a count here unconditionally would
    // consume the next section's bytes (e.g. the Init `signal_meta` presence
    // flag) as handler data. A stream of handlers that all carry empty
    // bytecode would be ambiguous under this contract, so the encoder
    // rejects it fail-loud (see [`write_closures`]).
    if blob.is_empty() {
        return Ok(Vec::new());
    }
    // LANE-D (task 2): the decoded bytecode blob must be a self-consistent
    // program before the VM runs it. `validate_bytecode` rejects truncated
    // operands, out-of-range jump targets, and unknown opcodes, so the VM
    // never indexes out of bounds on a crafted closure.
    validate_bytecode(&blob)?;
    let handler_count = r.count("closures.count")? as usize;
    // Audit §3.2: bound the count by the *minimum encoded size* of one
    // HandlerDef on the wire, not by `blob.len()`. Every HandlerDef occupies
    // at least 20 bytes (id 4 + hash 8 + offset 4 + len 2 + captures count 2
    // + span 12 + excerpt-len 2 = 34, rounded down to a conservative 20).
    // The previous `blob.len().saturating_add(1)` guard permitted
    // `Vec::with_capacity(handler_count)` of ~120-byte `ClosureIR`s to be
    // driven by a 1 MB frame's blob length — a ~100× transient memory
    // amplification that a repeated malformed frame turns into a memory-
    // pressure DoS. With this bound, a 1 MB frame can claim at most ~50k
    // handlers (~6 MB transient, comparable to the frame itself).
    const MIN_HANDLER_DEF_BYTES: usize = 20;
    let max_possible = r.remaining() / MIN_HANDLER_DEF_BYTES + 1;
    if handler_count > max_possible {
        return Err(WireError::MalformedBytecode {
            context: "closures.count",
            detail: "truncated-operands",
            at: r.pos(),
            blob_len: blob.len(),
        });
    }
    let mut closures = Vec::with_capacity(handler_count);
    for _ in 0..handler_count {
        let (id, closure_ref) = decode_handler_def(r)?;
        let start = closure_ref.bytecode_offset as usize;
        let end = start + usize::from(closure_ref.bytecode_len);
        let bytecode = blob
            .get(start..end)
            .ok_or(WireError::Truncated {
                at: start,
                needed: end.saturating_sub(start),
                context: "closure.bytecode",
                available: blob.len(),
            })?
            .to_vec();
        closures.push(ClosureIR {
            id,
            bytecode,
            captured_signals: closure_ref.captured_signals,
            span: closure_ref.span,
            excerpt: closure_ref.excerpt,
            param_types: Vec::new(),
            return_type: flux_syntax::TypeId::from(0u32),
        });
    }
    Ok(closures)
}

/// Validates the magic + version prefix and returns the `frame_type` byte and
/// the remaining payload.
///
/// Rejects a frame whose payload (everything after the 6-byte header) exceeds
/// [`MAX_FRAME_BYTES`] — a defense-in-depth ceiling above the per-dispatch
/// allocation cap, so an attacker cannot force the host to scan/allocate an
/// unbounded buffer (LANE-D, task 3).
pub(super) fn read_frame_type(bytes: &[u8]) -> Result<(u8, FrameKind, &[u8]), WireError> {
    if bytes.len() < 6 {
        return Err(WireError::Truncated {
            at: 0,
            needed: 6,
            context: "frame.header",
            available: bytes.len(),
        });
    }
    let magic = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    if magic != MAGIC {
        return Err(WireError::InvalidTag {
            tag: (magic & 0xFF) as u8,
            context: "frame.magic",
            at: 0,
        });
    }
    let version = bytes[4];
    // ADR-0059: accept the current version and the one immediately prior.
    // Anything newer than us is a forward-compat failure (host built for a
    // future spec); anything older than the minimum is a v1 host, which the
    // project no longer ships. Both reject fail-closed before field decode.
    if !(PROTOCOL_VERSION_MIN..=PROTOCOL_VERSION).contains(&version) {
        return Err(WireError::InvalidTag {
            tag: version,
            context: "frame.version",
            at: 4,
        });
    }
    let kind = FrameKind::from_type_byte(bytes[5]).ok_or(WireError::InvalidTag {
        tag: bytes[5],
        context: "frame.type",
        at: 5,
    })?;
    let payload = &bytes[6..];
    if payload.len() > MAX_FRAME_BYTES {
        return Err(WireError::FrameTooLarge {
            context: "frame.payload",
            declared: payload.len(),
            ceiling: MAX_FRAME_BYTES,
        });
    }
    Ok((version, kind, payload))
}
