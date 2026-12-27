//! Persistence-parity unit tests, moved verbatim from the monolith (FLUX-088).

use super::*;

#[test]
fn in_memory_backend_treats_corrupt_as_absent() {
    let mut backend = InMemoryStorageBackend::default();
    backend.set("k", StoreValue(Value::Int(42)));
    assert_eq!(
        backend.get("k"),
        GetResult::Present(StoreValue(Value::Int(42)))
    );
    backend.corrupt("k");
    // Corrupt blob reads absent and is removed.
    assert_eq!(backend.get("k"), GetResult::Absent);
    assert!(!backend.blobs.contains_key("k"));
    // A genuinely missing key also reads absent.
    assert_eq!(backend.get("other"), GetResult::Absent);
}

#[test]
fn two_reference_backends_agree_on_full_script() {
    let script = default_persistence_script();
    let mut a = InMemoryStorageBackend::default();
    let mut b = InMemoryStorageBackend::default();
    assert_storage_parity(&script, &mut a, &mut b)
        .expect("reference backends must agree on the persistence script");
}

#[test]
fn entries_skips_corrupt_blob() {
    let mut backend = InMemoryStorageBackend::default();
    backend.set("good", StoreValue(Value::Int(1)));
    backend.set("bad", StoreValue(Value::Int(2)));
    backend.corrupt("bad");
    let entries = backend.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].0, "good");
}

// The wire encode/decode helpers must round-trip for the values we store.
#[test]
fn value_blob_roundtrip() {
    for v in [
        Value::Int(-3),
        Value::Bool(true),
        Value::Str(4),
        Value::List(vec![Value::Int(1), Value::Int(2)]),
        Value::Null,
    ] {
        let blob = encode_value(&v);
        let decoded = flux_ir_serde::decode_value_blob(&blob).expect("decode");
        assert_eq!(decoded, v);
    }
    // A truncated blob must fail to decode (drives the corrupt->absent path).
    let blob = encode_value(&Value::Int(7));
    assert!(flux_ir_serde::decode_value_blob(&blob[..blob.len() / 2]).is_err());
}
