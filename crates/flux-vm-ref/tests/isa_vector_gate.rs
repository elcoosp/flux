//! T-336 Phase-3 exit-gate pins (docs/roadmaps/flux-production-readiness-agent-fix-instructions.md,
//! task T-336): "`tests/isa-vectors/` contains `list_ops.json`, `foreach_ids.json`,
//! `json_object.json`, `typed_arith.json` — each read by at least one test on each
//! applicable platform."
//!
//! The VM-conformance runners (Rust / Kotlin / Swift) glob every file that carries
//! `bytecode_hex`, so any VM vector in the directory is automatically executed on
//! all three runtimes. This gate additionally pins:
//! 1. the four plan-named files are actually present (they were named by the
//!    roadmap but `list_ops.json` / `json_object.json` never landed);
//! 2. `list_ops.json` is a well-formed VM vector and passes through the oracle;
//! 3. `json_object.json` carries the T-316.3 shared fixture contract (JSON text +
//!    expected record fields keyed by canonical `prop_index_for_name`), which the
//!    Kotlin and Swift `FluxValueJson` unit tests read.

use std::path::PathBuf;

fn vector_dir() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p.push("tests");
    p.push("isa-vectors");
    p
}

fn read_vector(name: &str) -> serde_json::Value {
    let path = vector_dir().join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("T-336 gate: {name} missing from tests/isa-vectors ({e})"));
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("T-336 gate: {name} is not valid JSON: {e}"))
}

/// Canonical `prop_index_for_name` (Appendix C): FNV-1a-32 of the ASCII name,
/// masked to the u16 prop-index space. Mirrors `flux_ir::lower::prop_index_for_name`
/// and both host kits' derivations (`PropsIndex.propIndexForName` /
/// `Props.propIndex(for:)`) — inlined here because the manifest freeze forbids
/// adding a `flux-ir` dev-dependency to this crate.
fn prop_index_for_name(name: &str) -> u16 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in name.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash as u16
}

/// T-336: the four roadmap-named vector files exist under `tests/isa-vectors/`.
#[test]
fn t336_named_vector_files_are_present() {
    for name in [
        "list_ops.json",
        "foreach_ids.json",
        "json_object.json",
        "typed_arith.json",
    ] {
        let path = vector_dir().join(name);
        assert!(
            path.is_file(),
            "T-336 gate: tests/isa-vectors/{name} is named by the roadmap exit gate but missing"
        );
    }
}

/// T-336 + T-303/T-304: `list_ops.json` is a VM vector and the oracle agrees
/// with its combined ALLOC_LIST/PUSH/INSERT/REMOVE/REMOVE_ITEM/GET/LEN/CONCAT/CLEAR
/// pipeline (all eight list opcodes in one program).
#[test]
fn list_ops_vector_executes_on_the_oracle() {
    let v = read_vector("list_ops.json");
    let hex = v
        .get("bytecode_hex")
        .and_then(|x| x.as_str())
        .expect("list_ops.json must be a VM conformance vector (bytecode_hex present)");
    let bytecode = hex::decode(hex).expect("list_ops.json bytecode_hex decodes");

    let mut signals = flux_vm_ref::InMemorySignals::default();
    let strings = flux_syntax::StringTable::new();
    let out = flux_vm_ref::run(&bytecode, &mut signals, &strings, flux_syntax::Value::Null)
        .expect("list_ops.json must execute cleanly on the reference VM");

    let expected_gas = v
        .get("expected_gas_used")
        .and_then(|x| x.as_u64())
        .expect("expected_gas_used");
    assert_eq!(
        out.gas_used, expected_gas as u32,
        "gas must match the vector"
    );

    // r6 = r0[1] == 40, r7 = len(r0) == 2 after the mutations.
    assert_eq!(out.registers[6], flux_syntax::Value::Int(40), "LIST_GET r6");
    assert_eq!(out.registers[7], flux_syntax::Value::Int(2), "LIST_LEN r7");
    // r8 = r0 ++ r0 == [30,40,30,40]; r0 was cleared to [].
    assert_eq!(
        out.registers[8],
        flux_syntax::Value::List(vec![
            flux_syntax::Value::Int(30),
            flux_syntax::Value::Int(40),
            flux_syntax::Value::Int(30),
            flux_syntax::Value::Int(40),
        ]),
        "LIST_CONCAT r8"
    );
    assert_eq!(
        out.registers[0],
        flux_syntax::Value::List(Vec::new()),
        "LIST_CLEAR r0"
    );
}

/// T-316.3: `json_object.json` is the shared JSON→record fixture consumed by the
/// Kotlin (`FluxValueJsonObjectFixtureTest`) and Swift
/// (`FluxValueJsonObjectFixtureTests`) unit tests. Its contract: a JSON object's
/// member KEY maps to the canonical `prop_index_for_name(key)` record index
/// (Appendix C / AGENTS.md §3.2) and the member VALUE to the field value — so
/// `Http.getJson` results are readable by handler `GET_FIELD`s, which compile the
/// same canonical indices (audit P2.27, flux-ir/src/lower/bytecode.rs:1446).
#[test]
fn json_object_fixture_carries_the_canonical_field_contract() {
    let v = read_vector("json_object.json");
    let text = v
        .get("json_text")
        .and_then(|x| x.as_str())
        .expect("json_object.json must carry the fixture input under json_text");
    assert_eq!(
        text, "{\"a\": 1, \"b\": \"x\"}",
        "T-316.3 fixture input is {{\"a\": 1, \"b\": \"x\"}}"
    );

    let expected = v
        .get("expected_fields")
        .and_then(|x| x.as_array())
        .expect("json_object.json must carry expected_fields");
    assert_eq!(expected.len(), 2, "two members -> two record fields");

    let idx_a = prop_index_for_name("a");
    let idx_b = prop_index_for_name("b");
    assert_ne!(
        idx_a, idx_b,
        "distinct keys must not collide in the u16 index space"
    );

    let field_index = |i: usize| -> u16 {
        expected[i]
            .get("prop_index")
            .and_then(|x| x.as_u64())
            .expect("field.prop_index") as u16
    };
    let field_ty = |i: usize| -> &str {
        expected[i]
            .get("value")
            .and_then(|x| x.get("type"))
            .and_then(|x| x.as_str())
            .expect("field.value.type")
    };

    assert_eq!(
        field_index(0),
        idx_a,
        "field 'a' keyed by canonical prop_index_for_name"
    );
    assert_eq!(
        field_ty(0),
        "Int",
        "member value 1 parses to an Int field value"
    );
    assert_eq!(
        expected[0].pointer("/value/value").and_then(|x| x.as_i64()),
        Some(1)
    );
    assert_eq!(
        field_index(1),
        idx_b,
        "field 'b' keyed by canonical prop_index_for_name"
    );
    assert_eq!(
        field_ty(1),
        "Str",
        "member value \"x\" parses to a Str field value"
    );
}
