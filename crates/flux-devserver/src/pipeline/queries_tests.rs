//! Query coverage for [`Pipeline`] (capability extraction, monomorphization
//! merge, perf records), moved verbatim from the former in-file `mod tests` of
//! the 1813-line `pipeline.rs` (FLUX-088 slice 7).

use super::*;

use flux_ir::{ClosureIR, InstanceRegistry};
use flux_perf_harness::{MetricKind, MetricRecord, Scenario};
use flux_syntax::Span;

#[test]
fn required_capabilities_extracts_call_cap_pairs() {
    // A handler closure whose bytecode CALL_CAPs cap 2 method 2 and cap 3
    // method 1, plus a prop thunk CALL_CAPing cap 2 method 2 again (deduped),
    // and a trailing HALT.
    let call_cap = |cap_id: u32, method_id: u16| -> Vec<u8> {
        let mut b = vec![0x90u8, 0x00];
        b.extend_from_slice(&cap_id.to_le_bytes());
        b.extend_from_slice(&method_id.to_le_bytes());
        b.push(0x00); // args_reg
        b
    };
    let mut bytecode = call_cap(2, 2);
    bytecode.extend_from_slice(&call_cap(3, 1));
    bytecode.push(0x00); // HALT

    let thunk_bytecode = call_cap(2, 2); // duplicate of cap 2 method 2

    let ir = LoweredIr {
        arena: IRArena::new(),
        closures: std::collections::HashMap::from([(
            flux_syntax::HandlerId::from(1u32),
            ClosureIR::new(
                flux_syntax::HandlerId::from(1u32),
                bytecode,
                Vec::new(),
                Span::new(0, 0, 0),
            ),
        )]),
        prop_thunks: std::collections::HashMap::from([(
            flux_syntax::NodeId::from(2u32),
            ClosureIR::new(
                flux_syntax::HandlerId::from(2u32),
                thunk_bytecode,
                Vec::new(),
                Span::new(0, 0, 0),
            ),
        )]),
        state_seed: Vec::new(),
        signal_decls: Vec::new(),
        component_names: Vec::new(),
        monomorphizations: Vec::new(),
        instances: InstanceRegistry::new(),
    };

    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.last_good = Some(ir);
    let required = pipeline.required_capabilities();
    assert_eq!(required, vec![(2, 2), (3, 1)], "CALL_CAP pairs, deduped");
}

/// A generic `Counter` and one call site, self-contained: the pipeline
/// type-checks each file independently, so a cross-file reference is an
/// unbound name. The merge is still what's under test — each file lowers its
/// own instantiation and the tree must collect all of them.
fn generic_file(component: &str, initial: &str) -> String {
    format!(
        "trait Numeric[T] {{\n  fn zero() -> T\n  fn one() -> T\n}}\n\ncompo Counter[T: Numeric](initial: T)\n  state count: T = initial\n\n\ncompo {component}\n  Counter(initial: {initial})\n\n"
    )
}

#[test]
fn monomorphizations_are_empty_before_the_first_compile() {
    let pipeline = Pipeline::new("/tmp/project", false);
    assert!(pipeline.monomorphizations().is_empty());
}

#[test]
fn a_program_without_generics_has_no_monomorphizations() {
    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(
        Path::new("/tmp/project/main.flux"),
        "compo Hello\n  Button(text: \"tap\")\n".to_owned(),
    );
    pipeline.compile().expect("compiles");
    assert!(
        pipeline.monomorphizations().is_empty(),
        "no generic call sites means nothing to specialise"
    );
}

#[test]
fn the_tree_merge_collects_instantiations_from_every_file() {
    // Phase 1's pipeline task: instantiations discovered in separate files
    // must all survive into the merged tree, or a backend emits only the
    // types it happened to see in one file.
    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(
        Path::new("/tmp/project/int.flux"),
        generic_file("IntCase", "0"),
    );
    pipeline.set_source(
        Path::new("/tmp/project/float.flux"),
        generic_file("FloatCase", "0.0"),
    );
    pipeline.compile().expect("the generic program compiles");

    let mut names: Vec<String> = pipeline
        .monomorphizations()
        .into_iter()
        .map(|mono| mono.mangled)
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names,
        vec!["Counter_Float", "Counter_Int"],
        "both instantiations must reach the merged tree"
    );
}

#[test]
fn merged_instantiations_are_deduplicated() {
    // Two files instantiating `Counter[Int]` must not yield two identical
    // entries, or the backend would emit the same native type twice.
    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(Path::new("/tmp/project/a.flux"), generic_file("ACase", "0"));
    pipeline.set_source(Path::new("/tmp/project/b.flux"), generic_file("BCase", "0"));
    pipeline.compile().expect("compiles");

    let monos = pipeline.monomorphizations();
    let int_entries = monos
        .iter()
        .filter(|mono| mono.mangled == "Counter_Int")
        .count();
    assert_eq!(
        int_entries, 1,
        "the same instantiation in two files is one specialisation"
    );
}

#[test]
fn perf_records_empty_before_first_compile() {
    // `perf_records` must not fabricate data before a compile has recorded
    // timings (no fake flamegraph bars before the server has measured).
    let mut pipeline = Pipeline::new(".", false);
    pipeline.set_source(
        Path::new("/tmp/perf_test/main.flux"),
        "compo Hello\n  Button(text: \"hi\")\n".to_owned(),
    );
    assert!(pipeline.perf_records().is_empty());
}

#[test]
fn perf_records_reports_save_to_photon_and_patch_round_trip() {
    // After a real compile, `perf_records` emits the server-side Save→pixels
    // breakdown the DevTools flamegraph consumes (FLUX-059 / PRD-J): the full
    // pipeline as SaveToPhoton and the serialize leg as PatchRoundTrip.
    let mut pipeline = Pipeline::new(".", false);
    pipeline.set_source(
        Path::new("/tmp/perf_test/main.flux"),
        "compo Hello\n  Button(text: \"hi\")\n".to_owned(),
    );
    pipeline.compile().expect("compiles");
    let records = pipeline.perf_records();
    assert_eq!(records.len(), 2);
    let kinds: Vec<_> = records.iter().map(|r| r.kind).collect();
    assert!(kinds.contains(&MetricKind::SaveToPhoton));
    assert!(kinds.contains(&MetricKind::PatchRoundTrip));
    // Every record is a valid, parseable MetricRecord document.
    for rec in &records {
        assert!(rec.scenario == Scenario::LoopbackE2e);
        let json = rec.to_json().expect("serialize");
        let back = MetricRecord::from_json(&json).expect("round-trip");
        assert!(rec.approx_eq(&back), "record must round-trip through JSON");
        assert!(!rec.samples.is_empty(), "a record must carry a sample");
    }
}

#[test]
fn perf_records_tree_size_is_the_lowered_node_count() {
    // Round-21 fix: `tree_size` reported `lower_count` (files lowered in
    // the last compile) instead of the lowered arena's node count, so the
    // DevTools flamegraph's tree-size axis collapsed as the FLUX-074 cache
    // made recompiles reuse more files. It must equal the last-good
    // arena's node count.
    let mut pipeline = Pipeline::new(".", false);
    pipeline.set_source(
        Path::new("/tmp/perf_test/main.flux"),
        "compo Hello\n  state count: Int = 0\n  Button(text: \"hi\")\n  Text(text: \"{count}\")\n"
            .to_owned(),
    );
    pipeline.compile().expect("compiles");
    let node_count = pipeline
        .last_good
        .as_ref()
        .expect("tree compiled")
        .arena
        .len() as u64;
    assert!(node_count > 1, "the test tree has more than one node");
    for rec in pipeline.perf_records() {
        assert_eq!(
            rec.tree_size, node_count,
            "tree_size must be the lowered arena's node count, not the files-lowered count"
        );
    }
}
