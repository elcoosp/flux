//! Generates the committed FLUX-085 wire-fuzz **seed corpus** of *real* frames.
//!
//! Every seed is produced through the production `Frame::*` round-trip API
//! (exactly what the dev server emits), so the bytes match real wire shapes
//! rather than hand-crafted approximations. `cargo fuzz` automatically seeds
//! from `fuzz/corpus/<target>`; this tool writes each frame there under a
//! `real_<name>` filename so the harness starts every run from known-good +
//! known-boundary shapes, not just random bytes. (The filename is irrelevant
//! to libFuzzer — it feeds the file *contents* as seeds — but the `real_` prefix
//! keeps the curated set reviewable and distinct from the auto-generated
//! random corpus.)
//!
//! Run: `cargo +nightly run --example gen_corpus` (from the `fuzz/` crate).
//!
//! Split into single-responsibility modules (FLUX-088 slice 46): this file is
//! the orchestrator — the seed emitter and the section order — while each
//! frame family builds its seeds in `gen_corpus/{handshake,init_frames,deltas,
//! boundary,capability}.rs`.

use std::io::Write;
use std::path::Path;

#[path = "gen_corpus/boundary.rs"]
mod boundary;
#[path = "gen_corpus/capability.rs"]
mod capability;
#[path = "gen_corpus/deltas.rs"]
mod deltas;
#[path = "gen_corpus/handshake.rs"]
mod handshake;
#[path = "gen_corpus/init_frames.rs"]
mod init_frames;

/// Writes `bytes` to `dir/real_<name>` (the curated, reviewable seed filename),
/// skipping if an identical seed already exists.
fn emit(dir: &Path, name: &str, bytes: &[u8]) {
    let path = dir.join(format!("real_{name}"));
    if path.exists() {
        return;
    }
    let mut f = std::fs::File::create(&path).expect("create seed");
    f.write_all(bytes).expect("write seed");
    eprintln!("  seed {:>10} bytes  real_{}", bytes.len(), name);
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("corpus")
        .join("decode_frame");
    std::fs::create_dir_all(&dir).expect("create corpus dir");
    eprintln!("writing curated wire seeds to {}", dir.display());

    // ── Hello (handshake, no token + with token) ────────────────────────────
    handshake::emit(&dir);

    // ── Init (full tree, nested component + primitive, string-table + caps),
    //    then Init with a handler closure (Gap G1 bytecode transport). The
    //    built root/table/span stay shared with the delta + boundary sections.
    let shared = init_frames::emit(&dir);

    // ── Delta: every patch tag + value variant, a string delta, and the
    //    signal_meta-flagged variant (ADR-0027 trailing section).
    deltas::emit(&dir, &shared);

    // ── Error / heartbeat / intern pair, then every boundary shape (max
    //    indices, content-addressed ids, version mismatch, wrong magic,
    //    truncation, unknown frame type).
    boundary::emit(&dir, &shared);

    // ── Capability dispatch (roadmap §2.0.6): real CALL_CAP programs for the
    //    `dispatch_cap` harness — sync parity stub, async suspend/resume
    //    bridge, undeclared-capability fault, operand extremes.
    let cap_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("corpus")
        .join("dispatch_cap");
    capability::emit(&cap_dir);

    eprintln!("done.");
}
