//! Wire-frame coverage for [`Pipeline`] (delta string-table contract,
//! error-frame fallback), moved verbatim from the former in-file `mod tests`
//! of the 1813-line `pipeline.rs` (FLUX-088 slice 7).

use super::*;

use crate::error::Diagnostic;
use flux_ir_serde::Frame;

#[test]
fn delta_ships_full_string_table_for_positional_ids() {
    // Correctness guard (not a micro-opt): `flux_syntax::StringTable` interns
    // ids densely in first-insertion order *per compile*, so an edit that
    // shifts the table reassigns every id. A host applies a Delta by mapping
    // string ids to text, so the Delta must carry the FULL table — not a
    // partial delta — or the host would bind a stale id→text pair and render
    // wrong text. (A tempting "ship only new strings" optimization is unsafe
    // precisely because the ids are not content-stable across compiles.)
    //
    // Note (FLUX-074): a *content-preserving* literal edit no longer churns
    // ids — content-addressed wire IDs keep the node stable, so a pure text
    // edit that preserves content yields `Unchanged` rather than a churned
    // `Delta`. That is the desired hot-reload win. A genuine *structural* edit
    // still ships a `Delta`, and that Delta carries the complete table for the
    // new compile.
    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(
        Path::new("/tmp/project/main.flux"),
        "compo Hello\n  Button(text: \"first\")\n".to_owned(),
    );
    let init = match pipeline.compile().expect("compiles") {
        Compiled::Init(bytes) => bytes,
        other => panic!("first compile is an Init, got {other:?}"),
    };
    let init_frame = Frame::from_init_bytes(&init).expect("decodes as Init");
    let init_string_count = init_frame.string_table.len();

    // Genuine prop-value edit: "first" → "second". The literal text changes,
    // but strings are interned positionally, so the prop's `StringId` is
    // identical in both compiles. The differ must resolve the string *content*
    // (not the positional id) to detect the change and ship a `Delta` — the
    // host MUST receive "second", so `Unchanged` here would be a hot-reload
    // bug (stale label). The Delta carries the *full* string table for this
    // compile, not a partial subset.
    pipeline.set_source(
        Path::new("/tmp/project/main.flux"),
        "compo Hello\n  Button(text: \"second\")\n".to_owned(),
    );
    let delta = match pipeline.compile().expect("recompiles") {
        Compiled::Delta(bytes) => bytes,
        other => panic!("prop-value edit ships a Delta, got {other:?}"),
    };
    let delta_frame = Frame::from_delta_bytes(&delta).expect("decodes as Delta");
    let full_table_len = pipeline
        .last_good
        .as_ref()
        .expect("tree compiled")
        .arena
        .string_table()
        .len();
    assert_eq!(
        delta_frame.strings.len(),
        full_table_len,
        "value-edit Delta ships the full table (positional ids are per-compile)"
    );

    // Genuine structural edit: add a second child node. The compiler must
    // still ship a `Delta`, and that Delta carries the complete (full) string
    // table for the new compile, not a partial one.
    pipeline.set_source(
        Path::new("/tmp/project/main.flux"),
        "compo Hello\n  Button(text: \"first\")\n  Button(text: \"second\")\n".to_owned(),
    );
    let delta = match pipeline.compile().expect("recompiles") {
        Compiled::Delta(bytes) => bytes,
        other => panic!("structural edit ships a Delta, got {other:?}"),
    };
    let delta_frame = Frame::from_delta_bytes(&delta).expect("decodes as Delta");
    // The Delta must carry the *full* string table for this compile — the
    // same table the arena holds — not a partial subset (positional ids are
    // per-compile, so dropping any entry would bind a stale id→text pair).
    let full_table_len = pipeline
        .last_good
        .as_ref()
        .expect("tree compiled")
        .arena
        .string_table()
        .len();
    assert_eq!(
        delta_frame.strings.len(),
        full_table_len,
        "Delta ships the full table (positional ids are per-compile, not content-stable)"
    );
    let _ = init_string_count;
}

/// Audit H14: the `Error`-frame fallback used by every caller that hits
/// an encoder-overflow (`compile`, `init_frame`, and the dispatch path all
/// route through `error_frame`) must produce a *decodable* `Error` frame.
/// This locks the shape of that fallback: a wrong version, seq, or header
/// layout here would leave the host with an undecodable frame when a
/// program legitimately overflows the wire — the exact situation the
/// fallback exists to handle.
#[test]
fn error_frame_round_trips_as_decodable_error_frame() {
    let mut pipeline = Pipeline::new("/tmp/project", false);
    let seq_before = pipeline.seq;

    let bytes = pipeline.error_frame(&Diagnostic::new("payload too large", None));

    // The frame decodes via the client-side helper; a corrupt header would
    // fail here (the same path a real host takes).
    let frame =
        Frame::from_error_bytes(&bytes).expect("error frame must decode via from_error_bytes");

    assert_eq!(
        frame.kind,
        flux_ir_serde::FrameKind::Error,
        "fallback frame must carry the Error kind byte"
    );
    assert_eq!(
        frame.message, "payload too large",
        "fallback frame must carry the diagnostic message verbatim"
    );
    assert_eq!(
        frame.seq,
        seq_before.wrapping_add(1),
        "error_frame must advance seq by one (same contract as any other frame)"
    );
    assert!(frame.span.is_none(), "no span when the diagnostic has none");
    assert!(
        frame.excerpt.is_none(),
        "no excerpt when the diagnostic has no span"
    );
}
