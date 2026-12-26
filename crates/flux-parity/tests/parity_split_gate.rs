//! FLUX-088 slice gate: the three oversized `flux-parity` files are split into
//! single-responsibility modules.
//!
//! Plan (docs/issues/FLUX-088-split-oversized-files.md, Solution): "split each
//! file into single-responsibility modules (no `mod.rs` — AGENTS.md §2.1)"
//! with AGENTS.md §1.2 "No files longer than 300 lines." as the cap the
//! FLUX-087 gate enforces. The allowlist header pins the flip side: "Do NOT
//! add new paths here to silence the gate — fix the file instead."
//!
//! This gate pins the slice's acceptance criterion end to end:
//! 1. each split file is back under the 300-line cap;
//! 2. none of them was (or becomes) an active `ci-size-gate.allowlist`
//!    escape hatch — the fix is the split, not the allowlist;
//! 3. behavior is unchanged through the real seams — the wire rejection
//!    corpus (`assert_error_frame_parity`), the full dev→release parity
//!    pipeline (`check_parity` over the Appendix B examples, which reaches
//!    `equivalence` through `relation`), and the Swift recognizer over a
//!    corpus that reaches every `swift_views` parser arm the split
//!    distributes (`if` / `ForEach` / `NavigationStack` / screen comment /
//!    view + prop extraction).

use std::path::PathBuf;

use flux_ir_serde::FrameKind;
use flux_parity::{
    Rejection, WireErrorKind, all_examples, assert_error_frame_parity, check_parity,
    recognize_swift,
};

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn parity_src(name: &str) -> PathBuf {
    let mut p = repo_root();
    p.push("crates");
    p.push("flux-parity");
    p.push("src");
    p.join(name)
}

fn allowlist_path() -> PathBuf {
    repo_root().join("scripts").join("ci-size-gate.allowlist")
}

/// The FLUX-088 files this slice split; every one must sit under the same
/// 300-line cap the FLUX-087 gate enforces on every other non-allowlisted file.
const SPLIT_FILES: &[(&str, &str)] = &[
    ("equivalence.rs", "equivalence/{compare,normalize}.rs"),
    (
        "error_frame.rs",
        "error_frame/{contract,decoders,corpus}.rs",
    ),
    (
        "recognize_swift/swift_views.rs",
        "swift_views/{control,views}.rs",
    ),
];

#[test]
fn split_parity_files_are_under_the_300_line_cap() {
    for (file, modules) in SPLIT_FILES {
        let text = std::fs::read_to_string(parity_src(file))
            .unwrap_or_else(|e| panic!("{file} must exist in the flux-parity crate: {e}"));
        let lines = text.lines().count();
        assert!(
            lines <= 300,
            "FLUX-088 gate: src/{file} still has {lines} lines (cap 300) — \
             split it into {modules} single-responsibility modules"
        );
    }
}

/// FLUX-088: "Adding an entry requires justification in the PR." These files
/// were never allowlisted — they grew past the cap after the seed, so the fix
/// is the split. The gate fails if anyone ever silences them via the allowlist.
#[test]
fn split_parity_files_are_not_allowlisted() {
    let text = std::fs::read_to_string(allowlist_path()).expect("allowlist must exist");
    for (file, _) in SPLIT_FILES {
        let entry = format!("crates/flux-parity/src/{file}");
        let active = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .any(|line| line == entry);
        assert!(
            !active,
            "FLUX-088 gate: {entry} is exempt in scripts/ci-size-gate.allowlist — \
             fix the file (split it) instead of allowlisting it"
        );
    }
}

/// The `error_frame` split keeps the wire rejection parity contract intact:
/// reference decoder and modeled host decoder still agree on every corpus frame.
#[test]
fn error_frame_split_keeps_reference_host_parity() {
    assert_error_frame_parity().expect("reference and host decoders must agree on the corpus");
}

/// The malformed-variant outcomes the split must not drift.
#[test]
fn error_frame_rejection_outcomes_are_unchanged() {
    let corpus = flux_parity::default_corpus();
    let outcome = |label: &str| {
        let frame = corpus
            .iter()
            .find(|f| f.label == label)
            .unwrap_or_else(|| panic!("corpus frame {label} must exist"));
        flux_parity::HostDecoder::decode(&frame.bytes)
    };
    assert_eq!(
        outcome("valid_hello"),
        Rejection::Accepted(FrameKind::Hello)
    );
    assert_eq!(
        outcome("bad_version"),
        Rejection::Rejected(WireErrorKind::InvalidTag)
    );
    assert_eq!(
        outcome("truncated"),
        Rejection::Rejected(WireErrorKind::Truncated)
    );
}

/// The `equivalence` split keeps the full dev→release parity pipeline green:
/// every Appendix B example still reduces to one structural model on all
/// three paths (this drives `relation` → `equivalence::compare/normalize`).
#[test]
fn equivalence_split_keeps_all_examples_equivalent() {
    for (name, source) in all_examples() {
        let report = check_parity(source, 1)
            .unwrap_or_else(|e| panic!("example {name} must parse, type-check and lower: {e}"));
        assert!(
            report.is_equivalent(),
            "example {name} diverged after the equivalence split: {}",
            report.verdict()
        );
    }
}

/// The `swift_views` split keeps every parser arm reachable through the
/// public `recognize_swift` seam with unchanged recognition results.
#[test]
fn swift_views_split_keeps_recognizer_arms_reachable() {
    let source = concat!(
        "import SwiftUI\n",
        "struct CounterView: View {\n",
        "    var body: some View {\n",
        "        NavigationStack(path: $route) {\n",
        "            Text(\"home\")\n",
        "        }.navigationDestination(for: String.self) { route in\n",
        "            if route == \"home\" {\n",
        "                VStack(spacing: 12) {\n",
        "                    Text(label: \"hits\")\n",
        "                    if count > 0 {\n",
        "                        Image(src: \"logo.png\")\n",
        "                    } else {\n",
        "                        Text(\"fallback\")\n",
        "                    }\n",
        "                }\n",
        "            }\n",
        "            if route == \"detail\" {\n",
        "                ForEach(items, id: \\.self) { item in\n",
        "                    Text(\"\")\n",
        "                }\n",
        "            }\n",
        "        }\n",
        "    }\n",
        "}\n",
    );
    let trees = recognize_swift(&[], source).expect("corpus must recognize");
    assert_eq!(trees.len(), 1, "one component is recognized");

    /// Walks the recognized tree, recording the parser arms it reaches and
    /// the prop lists of every `Text` leaf (for the extraction assertion).
    fn walk<'a>(
        node: &'a flux_parity::ViewNode,
        seen: &mut Vec<&'static str>,
        texts: &mut Vec<&'a [(String, String)]>,
    ) {
        match node {
            flux_parity::ViewNode::Component { children, .. } => {
                for child in children {
                    walk(child, seen, texts);
                }
            }
            flux_parity::ViewNode::Router { children } => {
                seen.push("router");
                for child in children {
                    walk(child, seen, texts);
                }
            }
            flux_parity::ViewNode::Screen { children, .. } => {
                seen.push("screen");
                for child in children {
                    walk(child, seen, texts);
                }
            }
            flux_parity::ViewNode::If {
                then_branch,
                else_branch,
                ..
            } => {
                seen.push("if");
                for child in then_branch.iter().chain(else_branch.iter()) {
                    walk(child, seen, texts);
                }
            }
            flux_parity::ViewNode::ForEach { .. } => seen.push("foreach"),
            flux_parity::ViewNode::Match { arms, .. } => {
                seen.push("match");
                for (_, body) in arms {
                    for child in body {
                        walk(child, seen, texts);
                    }
                }
            }
            flux_parity::ViewNode::Primitive {
                name,
                props,
                children,
            } => {
                if name == "Column" {
                    seen.push("column");
                }
                if name == "Text" {
                    seen.push("text");
                    texts.push(props);
                }
                for child in children {
                    walk(child, seen, texts);
                }
            }
        }
    }
    let mut seen = Vec::new();
    let mut texts = Vec::new();
    for node in &trees {
        walk(node, &mut seen, &mut texts);
    }
    for arm in ["router", "screen", "if", "foreach", "column", "text"] {
        assert!(
            seen.contains(&arm),
            "swift_views split must keep the `{arm}` parser arm reachable: {seen:?}"
        );
    }
    assert!(
        texts
            .iter()
            .any(|props| props.iter().any(|(k, _)| k == "label")),
        "prop extraction (views module) must survive: texts={texts:?}"
    );
}
