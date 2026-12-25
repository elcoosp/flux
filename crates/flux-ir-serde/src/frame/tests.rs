//! Frame-codec unit tests (moved verbatim from the former monolithic
//! `frame.rs` in the FLUX-088 split; the round-trip and fixture suites live
//! in `crates/flux-ir-serde/tests/`).

use super::*;
use flux_syntax::StringTable;

#[test]
fn intern_string_round_trips_bytes() {
    let payload = b"Hello, Flux";
    let frame = Frame::intern_string(payload);
    assert_eq!(frame.len as usize, payload.len());
    assert_eq!(frame.bytes, payload);
    let bytes = frame.to_bytes();
    let decoded = Frame::from_intern_string_bytes(&bytes).expect("decode");
    assert_eq!(decoded.bytes, payload);
    assert_eq!(decoded.as_str(), Some("Hello, Flux"));
    assert_eq!(decoded.kind, FrameKind::InternString);
}

#[test]
fn string_interned_round_trips_id() {
    let frame = StringInternedFrame::new(0x0000_1234);
    let bytes = frame.to_bytes();
    let decoded = Frame::from_string_interned_bytes(&bytes).expect("decode");
    assert_eq!(decoded.id, 0x0000_1234);
    assert_eq!(decoded.kind, FrameKind::StringInterned);
}

#[test]
fn intern_string_yields_canonical_id_below_ceiling() {
    let mut table = StringTable::new();
    let req = Frame::intern_string(b"Column");
    let resp = req.intern_into(&mut table);
    assert!(
        resp.id < STRING_ID_CANONICAL_CEILING,
        "canonical id {:#010x} must be below {:#010x}",
        resp.id,
        STRING_ID_CANONICAL_CEILING,
    );
    // Re-interning the same bytes returns the same id (table authority).
    let again = req.intern_into(&mut table);
    assert_eq!(again.id, resp.id);
    assert_eq!(table.resolve(resp.id), Some("Column"));
}

#[test]
fn intern_string_then_interned_round_trip_proxy() {
    // Proxy the host path: host sends InternString -> server interns ->
    // server replies StringInterned -> host decodes id.
    let mut table = StringTable::new();
    let req = Frame::intern_string(b"Button");
    let encoded_req = req.to_bytes();
    let decoded_req = Frame::from_intern_string_bytes(&encoded_req).expect("req");
    let resp = decoded_req.intern_into(&mut table);
    let encoded_resp = resp.to_bytes();
    let decoded_resp = Frame::from_string_interned_bytes(&encoded_resp).expect("resp");
    assert!(
        decoded_resp.id < STRING_ID_CANONICAL_CEILING,
        "interned id must be canonical (< {:#010x})",
        STRING_ID_CANONICAL_CEILING,
    );
}

#[test]
fn intern_string_rejects_wrong_frame_kind() {
    // A Heartbeat frame must not decode as InternString.
    let hb = Frame::heartbeat(7).to_bytes();
    assert!(Frame::from_intern_string_bytes(&hb).is_none());
}

#[test]
fn hello_roundtrip_token_none_and_some() {
    // No token: the decoder must recover `None` (backward compat), never the
    // server's configured token.
    let none = Frame::hello("ios", "test", &[]).to_bytes();
    let decoded = Frame::from_hello_bytes(&none).expect("decodes");
    assert_eq!(decoded.token, None, "hello without token decodes to None");

    // With token: the decoder must recover the exact token.
    let some = Frame::hello_with_token("ios", "test", &[], "secret").to_bytes();
    let decoded = Frame::from_hello_bytes(&some).expect("decodes");
    assert_eq!(decoded.token, Some("secret".to_owned()), "token recovered");
}

#[test]
fn string_interned_normal_id_is_canonical_below_ceiling() {
    // The everyday emit path: a server-assigned id (dense from zero) builds a
    // frame and round-trips unchanged, and is well below the ceiling.
    let frame = StringInternedFrame::new(1234);
    assert!(
        frame.id < STRING_ID_CANONICAL_CEILING,
        "canonical id must be below the ceiling",
    );
    let decoded = Frame::from_string_interned_bytes(&frame.to_bytes()).expect("decode");
    assert_eq!(decoded.id, 1234);
}

#[test]
#[should_panic(expected = "must be canonical")]
fn string_interned_above_ceiling_rejected_at_emit() {
    // FLUX-084: the emit constructor must hard-fail (not log) on an id at or
    // above `STRING_ID_CANONICAL_CEILING`, so a wire path that synthesizes a
    // synthetic fallback id turns the build/CI red. This test is the
    // regression guard: if the assertion in `StringInternedFrame::new` is ever
    // removed, this test stops panicking and FAILS.
    let _ = StringInternedFrame::new(STRING_ID_CANONICAL_CEILING);
}
