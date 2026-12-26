//! Compile / incremental-lowering coverage for [`Pipeline`], moved verbatim
//! from the former in-file `mod tests` of the 1813-line `pipeline.rs`
//! (FLUX-088 slice 7).

use super::*;

use flux_parser::Decl;

#[test]
fn compiled_sources_is_empty_before_first_compile() {
    let pipeline = Pipeline::new("/tmp/project", false);
    assert!(pipeline.compiled_sources().is_empty());
}

#[test]
fn compiled_sources_returns_one_entry_per_file_with_consistent_ir_and_ast() {
    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(
        Path::new("/tmp/project/main.flux"),
        "compo Hello\n  state count: Int = 0\n  Button(text: \"tap\")\n".to_owned(),
    );

    let outcome = pipeline.compile().expect("well-formed source compiles");
    assert!(matches!(outcome, Compiled::Init(_)));

    let sources = pipeline.compiled_sources();
    assert_eq!(sources.len(), 1, "one entry per tracked .flux file");

    let (path, ir, ast) = &sources[0];
    assert_eq!(path, Path::new("/tmp/project/main.flux"));
    assert!(
        !ir.arena.is_empty(),
        "lowered arena must carry at least one node"
    );
    assert_eq!(
        ast.decls.len(),
        1,
        "ast must retain the parsed component declaration"
    );
    assert!(
        matches!(ast.decls[0], Decl::Component(_)),
        "ast must carry the expected component"
    );
}

#[test]
fn content_addressed_ids_survive_a_text_above_edit() {
    // FLUX-074, item A: inserting source text *above* a node shifts its span
    // but leaves its structural content unchanged, so its wire-tree NodeId must
    // not change. The devserver content-addresses the merged tree, which is what
    // lets the differ's state-preserving `Reattach` keep the host view alive
    // across a hot reload instead of tearing it down and rebuilding it.
    let before = "compo Hello\n  state count: Int = 0\n  Button(text: \"tap\")\n";
    let after = "// a leading comment that pushes everything below it down\n\ncompo Hello\n  state count: Int = 0\n  Button(text: \"tap\")\n";

    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(Path::new("/tmp/project/main.flux"), before.to_owned());
    pipeline.compile().expect("before compiles");
    let ids_before: Vec<flux_syntax::NodeId> = pipeline
        .last_good
        .as_ref()
        .unwrap()
        .arena
        .all_ids()
        .collect();

    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(Path::new("/tmp/project/main.flux"), after.to_owned());
    pipeline.compile().expect("after compiles");
    let ids_after: Vec<flux_syntax::NodeId> = pipeline
        .last_good
        .as_ref()
        .unwrap()
        .arena
        .all_ids()
        .collect();

    assert_eq!(
        ids_before, ids_after,
        "a pure text-above edit must not change any wire-tree NodeId (FLUX-074)"
    );
}

#[test]
fn incremental_lowering_only_re_lowers_changed_files() {
    // FLUX-074, item B: a recompile that edits one of several files must
    // re-parse / re-type-check / re-lower only the changed file. Unchanged
    // files are reused from the per-file cache, so `lower_count` counts just
    // the one edit — bounded work, not whole-program re-lower.
    use std::path::Path;

    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(
        Path::new("/tmp/project/a.flux"),
        "compo A\n  Text(\"a\")\n".to_owned(),
    );
    pipeline.set_source(
        Path::new("/tmp/project/b.flux"),
        "compo B\n  Text(\"b\")\n".to_owned(),
    );
    pipeline.compile().expect("first compile succeeds");
    assert_eq!(
        pipeline.lower_count(),
        2,
        "both files lowered the first time"
    );

    // Edit only `b.flux`. `a.flux` is byte-identical, so it must be reused.
    pipeline.set_source(
        Path::new("/tmp/project/b.flux"),
        "compo B\n  Text(\"b edited\")\n".to_owned(),
    );
    pipeline.compile().expect("recompile succeeds");
    assert_eq!(
        pipeline.lower_count(),
        1,
        "only the changed file is re-lowered (FLUX-074 item B)"
    );

    // A no-op recompile (sources unchanged) reuses both from cache.
    pipeline.compile().expect("noop recompile succeeds");
    assert_eq!(
        pipeline.lower_count(),
        0,
        "unchanged sources are not re-lowered at all"
    );
}

#[test]
fn adding_a_handler_to_one_file_does_not_collide_with_cached_handlers_in_another() {
    // Round-21 fix (FLUX-074 handler-base collision): `b.flux` has a
    // handler and its lowered IR was cached with the handler base in force
    // at lower time. Editing `a.flux` (the earlier FileId) to ADD a handler
    // moves that base; reusing the cached `b.flux` IR under the new base
    // then splices the same handler ids twice into the merged closure
    // stream and `write_closures` (flux-ir-serde) panics with "duplicate
    // handler id". The recompile must succeed with distinct ids instead.
    let path_a = Path::new("/tmp/project/a.flux");
    let path_b = Path::new("/tmp/project/b.flux");
    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(path_a, "compo A\n  Column {}\n".to_owned());
    pipeline.set_source(
        path_b,
        "compo B\n  state count: Int = 0\n  Button(text: \"inc\", onClick: fn() { count = count + 1 })\n"
            .to_owned(),
    );
    pipeline.compile().expect("initial compile succeeds");

    // Edit `a.flux` to add a handler: every later file's handler base moves.
    pipeline.set_source(
        path_a,
        "compo A\n  state count: Int = 0\n  Button(text: \"inc\", onClick: fn() { count = count + 1 })\n"
            .to_owned(),
    );
    let outcome = pipeline
        .compile()
        .expect("recompile must not collide cached and fresh handler ids");
    assert!(
        matches!(outcome, Compiled::Delta(_) | Compiled::Unchanged),
        "the handler edit still ships a frame, got {outcome:?}"
    );

    // And a no-op recompile afterwards must be a pure cache hit again: the
    // re-cached entries now agree with the (stable) handler bases.
    pipeline.compile().expect("noop recompile succeeds");
    assert_eq!(
        pipeline.lower_count(),
        0,
        "re-cached sources are not re-lowered once bases settle"
    );
}

#[test]
fn compiled_sources_is_cleared_on_failed_compile_retaining_previous_wire_tree() {
    let mut pipeline = Pipeline::new("/tmp/project", false);
    pipeline.set_source(
        Path::new("/tmp/project/main.flux"),
        "compo Hello\n  Text(\"hi\")\n".to_owned(),
    );
    pipeline.compile().expect("first compile succeeds");
    assert_eq!(pipeline.compiled_sources().len(), 1);

    // A broken recompile leaves the wire tree intact but the codegen store
    // must reflect that no new good sources were produced this round.
    pipeline.set_source(
        Path::new("/tmp/project/main.flux"),
        "compo Broken\n  state x: Int = false\n".to_owned(),
    );
    let result = pipeline.compile();
    assert!(result.is_err(), "malformed source fails to compile");
    assert!(
        pipeline.has_tree(),
        "previous good tree is retained for the wire"
    );
    assert_eq!(
        pipeline.compiled_sources().len(),
        1,
        "codegen store keeps the last good sources"
    );
}
