//! FLUX-088 slice gate: `crates/flux-ir/src/lower/mod.rs` is split into
//! single-responsibility modules (façade + per-responsibility `impl Lowerer`
//! siblings).
//!
//! Plan row: `docs/issues/FLUX-088-split-oversized-files.md` — the Problem
//! Statement's oversized table is the "checker.rs · high (VM-adjacent)"
//! lowering family, and the Solution names *"Parser/bytecode/telemetry/
//! pipeline/ShadowTree/arena → natural sub-responsibilities (each file's own
//! section comments usually already hint at the split points)"*. `lower/mod.rs`
//! is the same FLUX-018 AST→IR pipeline the checker feeds and, at 1276 lines
//! after the slice-2 `bytecode.rs` split, was the largest remaining oversized
//! file in the crates/ tree. The cap is AGENTS.md §1.2 "No files longer than
//! 300 lines", enforced repo-wide by `scripts/ci-size-gate.sh` (FLUX-087).
//!
//! This gate pins the slice's acceptance criterion end to end:
//!
//! 1. the split file is back under the 300-line cap;
//! 2. it is no longer an active `ci-size-gate.allowlist` escape hatch;
//! 3. the public lowering contract is unchanged through the real seam — the
//!    Appendix C FNV-1a prop-index mapping keeps its canonical value, and a
//!    real `.flux` program still lowers through the full
//!    `parse → type_check → lower` pipeline into the ADR-0027 node-ID-bridged
//!    arena with compiled handler closures and the handler-base seeding the
//!    dev server compiles through.

use std::path::PathBuf;

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn allowlist_path() -> PathBuf {
    repo_root().join("scripts").join("ci-size-gate.allowlist")
}

fn lower_mod_path() -> PathBuf {
    repo_root()
        .join("crates")
        .join("flux-ir")
        .join("src")
        .join("lower")
        .join("mod.rs")
}

/// FLUX-088 / AGENTS.md §1.2: after the split, `lower/mod.rs` is the
/// lowering façade (module map, `LoweredIr`, the `lower` entry points and the
/// `Lowerer` state struct) and must sit under the same 300-line cap the
/// FLUX-087 gate enforces on every other non-allowlisted file.
#[test]
fn lower_mod_is_under_the_300_line_cap() {
    let text =
        std::fs::read_to_string(lower_mod_path()).expect("src/lower/mod.rs must exist in flux-ir");
    let lines = text.lines().count();
    assert!(
        lines <= 300,
        "FLUX-088 gate: src/lower/mod.rs still has {lines} lines (cap 300) — \
         split it into single-responsibility modules instead of allowlisting it"
    );
}

/// FLUX-088 slice contract: the split file must not remain (or return) as an
/// active allowlist escape hatch — the fix is the split, not the exemption.
#[test]
fn lower_mod_is_not_allowlisted() {
    let allowlist = std::fs::read_to_string(allowlist_path())
        .expect("scripts/ci-size-gate.allowlist must exist");
    let active: Vec<&str> = allowlist
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let entry = "crates/flux-ir/src/lower/mod.rs";
    assert!(
        !active.contains(&entry),
        "FLUX-088 gate: {entry} is exempt in scripts/ci-size-gate.allowlist — \
         fix the file (split it) instead of allowlisting it"
    );
}

/// The split keeps the public seam intact: the Appendix C FNV-1a prop-index
/// mapping (the exact slots the wire record layout is keyed by, mirrored by
/// `flux-vm-ref/tests/isa_vector_gate.rs` and `flux-parity`) is unchanged and
/// stays reachable at the `flux_ir::lower::` path.
#[test]
fn prop_index_for_name_keeps_the_canonical_fnv1a_mapping() {
    // The canonical FNV-1a-32 masked to u16, computed here independently.
    fn expected(name: &str) -> u16 {
        let mut hash: u32 = 0x811c_9dc5;
        for &byte in name.as_bytes() {
            hash ^= u32::from(byte);
            hash = hash.wrapping_mul(0x0100_0193);
        }
        (hash & 0xFFFF) as u16
    }
    for name in ["route", "text", "initialRouteName", "label"] {
        assert_eq!(
            flux_ir::lower::prop_index_for_name(name),
            expected(name),
            "prop_index_for_name({name:?}) must stay the canonical FNV-1a u16 slot"
        );
    }
    assert!(
        flux_ir::lower::detect_prop_index_collision(&["alpha", "beta"]).is_none(),
        "collision detector contract unchanged"
    );
}

/// The split keeps the full lowering seam intact: a real `.flux` program
/// (the counter example shape — state, nested primitives, an `onPress`
/// handler) still lowers through `parse → type_check → lower` into an arena
/// whose node ids all carry the type-checker-recorded id (the ADR-0027
/// bridge the differ and wire codec consume), with the handler closure
/// materialised and `lower_with_handler_base` offsetting the closure ids.
#[test]
fn lowering_pipeline_still_lowers_a_real_program_end_to_end() {
    let src = "compo Counter\n    $count: Int = 0\n\n    Column gap: 8.0\n        Text text: \"tapped {count} times\"\n        Button text: \"Increment\", onPress: || { count = count + 1 }\n";
    let ast = flux_parser::parse(src, 0, "counter.flux").expect("parses");
    let typed = flux_types::type_check(&ast).expect("well-typed");
    let lowered = flux_ir::lower::lower(&ast, &typed).expect("lowers");

    // The ADR-0027 bridge: every lowered node id is one the type checker
    // recorded, so downstream can look up its inferred type by id.
    for id in lowered.arena.all_ids() {
        assert!(
            typed.types.contains_key(&id),
            "lowered node {id:#x} has no checker-recorded type (ADR-0027 bridge broken)"
        );
    }
    // The handler body compiled into a registered closure (the seam the wire
    // codec ships as the §D.12 handler section).
    assert!(
        !lowered.closures.is_empty(),
        "the onPress handler must compile into a registered ClosureIR"
    );
    assert!(
        !lowered.state_seed.is_empty(),
        "the $count state cell must seed an initial value"
    );

    // `lower_with_handler_base` (the multi-file handler-id seeding seam the
    // dev server compiles through) offsets every closure id by the base.
    let lowered2 = flux_ir::lower::lower_with_handler_base(&ast, &typed, 7).expect("lowers");
    let unseeded = lowered
        .closures
        .keys()
        .copied()
        .min()
        .expect("closures non-empty above");
    let seeded = lowered2
        .closures
        .keys()
        .copied()
        .min()
        .expect("closures non-empty above");
    let offset = seeded - unseeded;
    assert_eq!(offset, 7, "handler_base must offset the closure ids by 7");
}
