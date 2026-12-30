//! FLUX-046 user-capability escape hatch — pipeline end-to-end acceptance.
//!
//! Pins the row's acceptance criterion ("a `.flux` declaration syntax for a
//! user capability") at the compile-pipeline level: a project that DECLARES a
//! user capability and CALLS it must compile through the real
//! [`Pipeline`] — parse → type-check → lower — with the call resolved to the
//! shared user-band id (`derive_capability_id`), the same derivation both
//! native hosts perform when registering the module
//! (`AGENTS.md` §3.4: ids are derived, never hand-assigned).

use flux_devserver::Pipeline;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/counter");

/// A user project declaring its own native-module capability and calling it
/// from a handler. The declaration syntax is the same one
/// `stdlib/capabilities.flux` uses for framework capabilities; the name is
/// NOT in the frozen manifest, so it resolves through the user band.
const USER_CAP_PROJECT: &str = r#"
capability Notes {
    fn add(note: String) -> Bool
}

compo Counter
    state count: Int = 0
    state saved: Bool = false

    Column(gap: 8.0) {
        Text(text: "tapped {count} times")
        Button(text: "Save", onClick: fn() { saved = Notes.add("hi") })
    }
"#;

/// The declared capability must bind its name (checker) and the call must
/// lower (IR) — before FLUX-046 this faulted with "unbound name `Notes`"
/// because only the prelude-seeded framework names resolved.
#[test]
fn user_declared_capability_compiles_end_to_end() {
    let mut p = Pipeline::new(ROOT, false);
    let path = format!("{ROOT}/main.flux");
    p.set_source(std::path::Path::new(&path), USER_CAP_PROJECT.to_string());
    let compiled = p
        .compile()
        .unwrap_or_else(|e| panic!("user capability project must compile: {}", e.message));
    assert!(
        matches!(compiled, flux_devserver::Compiled::Init(_)),
        "a fresh project compiles to an Init frame"
    );
}

/// The shipped reference example (`examples/native-notes`) — the USER half of
/// the escape-hatch story — compiles through the real pipeline from its own
/// project root (the same fixture-root pattern the counter e2e test uses).
#[test]
fn native_notes_example_compiles_from_its_project_root() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/native-notes");
    let mut p = Pipeline::new(root, false);
    p.compile()
        .unwrap_or_else(|e| panic!("examples/native-notes must compile: {}", e.message));
}

/// The pipeline must stay green for the framework band: the same project
/// shape calling a prelude-seeded framework capability is the baseline the
/// user-band path must not regress.
#[test]
fn framework_capability_still_compiles() {
    let mut p = Pipeline::new(ROOT, false);
    let path = format!("{ROOT}/main.flux");
    let src = r#"
compo Counter
    state ok: Bool = false

    Column(gap: 8.0) {
        Text(text: "tapped")
        Button(text: "Snap", onClick: fn() { ok = Camera.takePicture() })
    }
"#;
    p.set_source(std::path::Path::new(&path), src.to_string());
    let compiled = p
        .compile()
        .unwrap_or_else(|e| panic!("framework capability project must compile: {}", e.message));
    assert!(matches!(compiled, flux_devserver::Compiled::Init(_)));
}
