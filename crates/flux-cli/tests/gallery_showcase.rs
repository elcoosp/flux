//! Integration tests for the FLUX-036 showcase-app row (the one deliverable
//! noun of that issue never landed as code).
//!
//! Pinned plan rows:
//! - `docs/roadmaps/flux-roadmap-to-1.0.md` §10 Phase 8: "Build 2–3 substantial
//!   showcase apps (beyond `counter`/`router`) that exercise the Phase 2
//!   stdlib end-to-end and double as living integration tests plus marketing
//!   assets."
//! - `docs/issues/FLUX-036` Solution item 3 + Testing Decisions: "Showcase
//!   apps: 2–3 real apps (beyond `counter`/`router`) exercising the Phase 2
//!   stdlib (FLUX-037..044) end-to-end"; "Each showcase app builds (release
//!   codegen) + runs a smoke test in CI."
//!
//! Slice 1 of the row's slice map is `examples/gallery`. Every test here
//! exercises the REAL seams: the app source goes through the real parse →
//! type-check → lower pipeline (`flux_parity::render_component`), the `flux
//! test` suite dispatches the REAL lowered handler bytecode on the reference
//! VM through the real CLI runner, and the codegen leg runs the real
//! `flux build` emission for both platforms.

use std::fs;
use std::path::{Path, PathBuf};

use flux_cli::{Command, Platform, run, run_tests};
use tempfile::TempDir;

/// The repo root (`crates/flux-cli/tests` → repo root).
fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn gallery_root() -> PathBuf {
    repo_root().join("examples").join("gallery")
}

fn gallery_source() -> String {
    fs::read_to_string(gallery_root().join("main.flux"))
        .expect("examples/gallery/main.flux exists — slice 1 of the FLUX-036 showcase row")
}

/// The row's living-integration-test criterion: the showcase app's own `flux
/// test` suite ("Each showcase app … runs a smoke test") passes end to end —
/// real pipeline compile, real handler bytecode dispatched by the spec's taps,
/// real signal cells + shadow tree read by the expectations.
#[test]
fn gallery_showcase_passes_its_own_flux_test_suite() {
    let summary = run_tests(&[], &gallery_root()).expect("flux test runs against examples/gallery");
    assert_eq!(
        summary.failed, 0,
        "gallery suite is green: {:?}",
        summary.results
    );
    assert_eq!(
        summary.passed, 1,
        "the gallery fixture is the showcase's smoke test"
    );
}

/// The row's "exercise the Phase 2 stdlib (FLUX-037..044) end-to-end"
/// criterion: every Phase-2 primitive family the stdlib declares is present in
/// the app's real dev shadow tree after the real compile.
#[test]
fn gallery_shadow_tree_carries_every_phase2_primitive_family() {
    let source = gallery_source();
    let comp = flux_parity::render_component(&source, 0x0360_3700_u32)
        .expect("examples/gallery compiles through the real pipeline");
    for family in [
        // FLUX-037 layout.
        "SafeArea",
        "ScrollView",
        "Stack",
        "Grid",
        "Spacer",
        // FLUX-040 form primitives (`Switch` carries its canonical dev-tree
        // name — the shared view-name table normalizes `Switch`→`Toggle`).
        "Toggle",
        "Checkbox",
        "Slider",
        "Picker",
        "DatePicker",
        "TextArea",
        // FLUX-041 gestures.
        "Gesture",
        // FLUX-042 motion.
        "Animate",
        // FLUX-038 overlays.
        "Modal",
        "Sheet",
        "Dialog",
        // FLUX-039 media.
        "Image",
        // FLUX-093 media & input: the vector icon primitive.
        "Icon",
    ] {
        assert!(
            comp.count(family) > 0,
            "the gallery showcase never renders `{family}` — the Phase-2 family is not exercised end-to-end"
        );
    }
}

/// FLUX-044's a11y contract (`label`/`role`/`focusOrder`) is threaded through a
/// real app, not just kit unit tests: the lowered arena carries the canonical
/// FNV prop indices the adapter kits read by name.
#[test]
fn gallery_lowered_arena_carries_the_a11y_props() {
    let source = gallery_source();
    let comp = flux_parity::render_component(&source, 0x0444_4000_u32).expect("gallery compiles");
    let mut seen: Vec<String> = Vec::new();
    for id in comp.lowered.arena.all_ids() {
        let Some(view) = comp.lowered.arena.get(id) else {
            continue;
        };
        for (idx, _) in view.props().fields() {
            for name in ["label", "role", "focusOrder"] {
                if *idx == flux_ir::prop_index_for_name(name) && !seen.contains(&name.to_owned()) {
                    seen.push(name.to_owned());
                }
            }
        }
    }
    for name in ["label", "role", "focusOrder"] {
        assert!(
            seen.contains(&name.to_owned()),
            "no node carries the a11y prop `{name}` — FLUX-044 is not threaded through the showcase"
        );
    }
}

/// The row's "Each showcase app builds (release codegen)" criterion: `flux
/// build` emits non-empty SwiftUI and Compose sources for the app. The build
/// runs against a temp copy of the app (including its `tests/` fixture) so the
/// repo tree stays free of `platforms/` output; CI (`codegen-compile.yml`)
/// runs the same emission in the real tree.
///
/// The copy includes the `tests/gallery.test.flux` fixture on purpose: it pins
/// that the app build never treats a FLUX-034 `.test.flux` fixture as an app
/// source. Both files declare the root component `Gallery`, so a fixture that
/// leaked into `sources::gather` would resolve both writes to the entry file
/// name and the fixture's codegen would silently overwrite the app's (the
/// Audit T-404 silent-overwrite class) — with the fixture compiled LAST, the
/// shipped app would actually be the test fixture.
#[tokio::test]
async fn gallery_generates_release_codegen_for_both_platforms() {
    let tmp = TempDir::new().expect("temp dir");
    let root = tmp.path();
    fs::create_dir(root.join("tests")).expect("tests dir");
    fs::copy(gallery_root().join("main.flux"), root.join("main.flux")).expect("app copied");
    fs::copy(
        gallery_root().join("tests/gallery.test.flux"),
        root.join("tests/gallery.test.flux"),
    )
    .expect("fixture copied");
    fs::write(
        root.join("flux.toml"),
        "[project]\nname = \"gallery\"\nentry = \"main.flux\"\n\n[dev]\nws_port = 7331\nhttp_port = 7332\n",
    )
    .expect("flux.toml written");

    for (platform, ext) in [(Platform::Ios, "swift"), (Platform::Android, "kt")] {
        run(Command::Build {
            platform,
            root: root.to_path_buf(),
        })
        .await
        .unwrap_or_else(|e| panic!("flux build {platform:?} emits release codegen: {e}"));
        let dir = root
            .join("platforms")
            .join(platform.generated_dir_name())
            .join("Generated");
        let mut files = Vec::new();
        collect_files(&dir, &mut files);
        assert!(
            !files.is_empty(),
            "no generated sources under {} for {platform:?}",
            dir.display()
        );
        // The `.test.flux` fixture is not an app source: exactly one app file
        // (the entry) is emitted, and it is the app's, not the fixture's —
        // `main.flux` carries the app-only "Phase-2 stdlib showcase" marker
        // line, which the fixture copy does not.
        assert_eq!(
            files.len(),
            1,
            "the .test.flux fixture leaked into the app build's source gather — \
             sources::gather must skip FLUX-034 fixtures"
        );
        let entry_text = fs::read_to_string(&files[0]).expect("entry file readable");
        assert!(
            entry_text.contains("Phase-2 stdlib showcase"),
            "the emitted app is not the gallery app's own code — the test fixture \
             silently overwrote the entry source ({})",
            files[0].display()
        );
        for f in &files {
            assert!(
                f.extension().is_some_and(|e| e == ext)
                    && fs::metadata(f).is_ok_and(|m| m.len() > 0),
                "generated source {} is not a non-empty {} file",
                f.display(),
                ext
            );
        }
    }
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            out.push(path);
        }
    }
}
