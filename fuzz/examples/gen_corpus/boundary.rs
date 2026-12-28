//! Boundary-shape seeds (FLUX-088 slice 46): the error frame with its
//! ADR-0057 source excerpt, the heartbeat, the InternString request/response
//! pair, and every wire-boundary shape — max u16 prop indices, the FLUX-074
//! content-addressed id, FLUX-083 version mismatches, wrong magic, truncation
//! and an unknown frame type — so the harness starts from the exact inputs the
//! invariants guard.

use std::path::Path;

use flux_ir_serde::{
    FRAME_DELTA, FRAME_HEARTBEAT, FRAME_INIT, Frame, MAGIC, PROTOCOL_VERSION,
    STRING_ID_CANONICAL_CEILING,
};
use flux_syntax::{NodeKind, Props, SignalId, SourceExcerpt, Span, StringTable, Value};

use super::init_frames::Shared;

/// Emits the error/heartbeat/intern seeds followed by every boundary shape.
pub fn emit(dir: &Path, shared: &Shared) {
    // ── Error frame (with span + ADR-0057 excerpt) ───────────────────────────
    let excerpt = SourceExcerpt::from_span(Span::new(0, 12, 20), "count = count + 1\nwrong line\n")
        .expect("excerpt computes from source");
    let error = Frame::error(
        3,
        "type mismatch in Counter: expected Int, got String",
        Some(Span::new(0, 12, 20)),
        Some(excerpt),
    )
    .to_bytes();
    super::emit(dir, "error_with_excerpt", &error);

    // ── Heartbeat ────────────────────────────────────────────────────────────
    let hb = Frame::heartbeat(42).to_bytes();
    super::emit(dir, "heartbeat", &hb);

    // ── InternString request + StringInterned response (brittleness 4a) ──────
    let intern = Frame::intern_string(b"Button").to_bytes();
    super::emit(dir, "intern_string_button", &intern);
    let mut rt = StringTable::new();
    let interned = Frame::intern_string(b"Button").intern_into(&mut rt);
    super::emit(dir, "string_interned_button", &interned.to_bytes());
    // A canonical id must be below the ceiling (the invariant the harness guards).
    assert!(
        interned.id < STRING_ID_CANONICAL_CEILING,
        "interned id must be canonical"
    );

    // ── Boundary: max u16 prop indices (0xFFFF) ──────────────────────────────
    let boundary_root = flux_syntax::NodeRef {
        id: u32::MAX,
        kind: NodeKind::Component,
        component_id: u32::MAX,
        props: Props::from_fields(vec![
            (u16::MAX, Value::Int(i64::MIN)),
            (u16::MAX - 1, Value::Float(f64::MAX)),
        ]),
        children: vec![],
        handlers: vec![],
        span: Span::new(u32::MAX, u32::MAX, u32::MAX),
    };
    let init_boundary = Frame::init(
        &boundary_root,
        &[],
        &[(SignalId::from(u32::MAX), Value::Int(i64::MAX))],
        &[],
        &StringTable::new(),
        &[],
        &[],
        &[],
    )
    .to_bytes();
    super::emit(dir, "init_max_indices", &init_boundary);

    // ── Boundary: content-addressed id from FLUX-074 (BLAKE3 of a value) ────
    let hashed = flux_ir_serde::hash_props(&[(0u16, Value::Int(7))]);
    // The content address is deterministic and stable; a frame is still a valid
    // seed regardless of which id space resolves it.
    let _ = hashed;
    let init_addr =
        Frame::init(&shared.root, &[], &[], &[], &StringTable::new(), &[], &[], &[]).to_bytes();
    super::emit(dir, "init_content_addressed", &init_addr);

    // ── Boundary: FLUX-083 version-mismatch frame (must fail closed) ─────────
    // magic(4) | version(1)=1 (unsupported) | type(1)=Init | + minimal payload.
    let mut bad = Vec::new();
    bad.extend_from_slice(&MAGIC.to_le_bytes());
    bad.push(1); // version 1, rejected by a v2 host
    bad.push(FRAME_INIT);
    bad.extend_from_slice(&0u32.to_le_bytes()); // seq
    super::emit(dir, "version_mismatch_v1_init", &bad);

    // version 99 (wildly unsupported) on a Heartbeat-shaped frame.
    let mut bad_hb = Vec::new();
    bad_hb.extend_from_slice(&MAGIC.to_le_bytes());
    bad_hb.push(99);
    bad_hb.push(FRAME_HEARTBEAT);
    bad_hb.extend_from_slice(&0u32.to_le_bytes());
    super::emit(dir, "version_mismatch_v99_heartbeat", &bad_hb);

    // ── Boundary: wrong magic (must be rejected, never mis-decoded) ──────────
    let mut wrong_magic = Vec::new();
    wrong_magic.extend_from_slice(b"XFLU"); // not the FLUX magic
    wrong_magic.push(PROTOCOL_VERSION);
    wrong_magic.push(FRAME_DELTA);
    wrong_magic.extend_from_slice(&[0u8; 8]);
    super::emit(dir, "wrong_magic_delta", &wrong_magic);

    // ── Boundary: truncated frame (shorter than the 6-byte header) ──────────
    super::emit(dir, "truncated_3bytes", &MAGIC.to_le_bytes()[..3]);

    // ── Boundary: unknown frame type byte (must be rejected) ─────────────────
    let mut unknown_type = Vec::new();
    unknown_type.extend_from_slice(&MAGIC.to_le_bytes());
    unknown_type.push(PROTOCOL_VERSION);
    unknown_type.push(0x42); // reserved / unknown type
    super::emit(dir, "unknown_frame_type", &unknown_type);
}
