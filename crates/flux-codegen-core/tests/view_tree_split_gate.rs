//! FLUX-088 slice gate: `crates/flux-codegen-core/src/view_tree.rs` split into
//! single-responsibility `view_tree/` modules.
//!
//! Plan (docs/issues/FLUX-088-split-oversized-files.md, Solution):
//! "One file per PR, each removing itself from the FLUX-087 allowlist. Keep
//! behavior byte-identical (this is a refactor, not a behavior change)" —
//! with AGENTS.md §1.2 "No files longer than 300 lines." as the cap the
//! FLUX-087 gate enforces.
//!
//! This gate pins the slice's acceptance criterion end to end:
//! 1. the split file is back under the 300-line cap;
//! 2. its `scripts/ci-size-gate.allowlist` escape hatch is gone, so the
//!    FLUX-087 file-length rule re-arms on it;
//! 3. the structural walk is byte-identical through the real seam —
//!    `parse → type_check → lower → Bridge::build → view_tree` (the exact
//!    pipeline the release backends and the parity harness share) — including
//!    the name-normalization table every parity verdict leans on.

use std::path::PathBuf;

use flux_codegen_core::Bridge;
use flux_codegen_core::view_tree::{ViewNode, is_container, normalize_view_name, view_tree};
use flux_ir::lower;
use flux_parser::parse;
use flux_types::type_check;

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn view_tree_source_path() -> PathBuf {
    repo_root()
        .join("crates")
        .join("flux-codegen-core")
        .join("src")
        .join("view_tree.rs")
}

fn allowlist_path() -> PathBuf {
    repo_root().join("scripts").join("ci-size-gate.allowlist")
}

/// FLUX-088 / AGENTS.md §1.2: after the split, `view_tree.rs` is the thin
/// facade and must sit under the same 300-line cap the FLUX-087 gate enforces
/// on every other non-allowlisted file.
#[test]
fn view_tree_module_is_under_the_300_line_cap() {
    let text = std::fs::read_to_string(view_tree_source_path())
        .expect("src/view_tree.rs must exist in the flux-codegen-core crate");
    let lines = text.lines().count();
    assert!(
        lines <= 300,
        "FLUX-088 gate: src/view_tree.rs still has {lines} lines (cap 300) — \
         split it into view_tree/ single-responsibility modules"
    );
}

/// FLUX-088: "each landed split removes its line so the gate re-arms". The
/// uncommented `crates/flux-codegen-core/src/view_tree.rs` entry must be gone
/// once the split lands; a commented provenance note is allowed.
#[test]
fn view_tree_allowlist_entry_is_removed() {
    let text = std::fs::read_to_string(allowlist_path())
        .expect("scripts/ci-size-gate.allowlist must exist");
    let active = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|line| line == "crates/flux-codegen-core/src/view_tree.rs");
    assert!(
        !active,
        "FLUX-088 gate: src/view_tree.rs is split but still exempt in \
         scripts/ci-size-gate.allowlist — remove its line so the rule re-arms"
    );
}

/// The name-normalization table is the cross-backend parity contract ("Swift
/// `VStack` and Kotlin `Column` compare equal") — pin its exact spellings and
/// the container set the walk uses to keep children.
#[test]
fn name_normalization_and_container_sets_are_unchanged() {
    assert_eq!(normalize_view_name("VStack"), "Column");
    assert_eq!(normalize_view_name("HStack"), "Row");
    assert_eq!(normalize_view_name("CupertinoButton"), "Button");
    assert_eq!(normalize_view_name("MaterialButton"), "Button");
    assert_eq!(normalize_view_name("TextField"), "TextInput");
    assert_eq!(normalize_view_name("ModalBottomSheet"), "Sheet");
    assert_eq!(normalize_view_name("AlertDialog"), "Dialog");
    assert_eq!(normalize_view_name("Alert"), "Dialog");
    assert_eq!(normalize_view_name("Dialog"), "Modal");
    assert_eq!(normalize_view_name("FullScreenCover"), "Modal");
    assert_eq!(normalize_view_name("Sheet"), "Sheet");
    assert_eq!(normalize_view_name("withAnimation"), "Animate");
    assert_eq!(normalize_view_name("AnimatedContent"), "Animate");
    assert_eq!(normalize_view_name("MaterialTheme"), "Theme");
    assert_eq!(normalize_view_name("FluxTheme"), "Theme");
    assert_eq!(normalize_view_name("ZStack"), "Stack");
    assert_eq!(normalize_view_name("Box"), "Stack");
    assert_eq!(normalize_view_name("LazyVerticalGrid"), "Grid");
    assert_eq!(normalize_view_name("Scaffold"), "SafeArea");
    assert_eq!(normalize_view_name("Switch"), "Toggle");
    assert_eq!(normalize_view_name("Text"), "Text");
    for name in [
        "Column",
        "Row",
        "VStack",
        "HStack",
        "ZStack",
        "Stack",
        "Grid",
        "SafeArea",
        "Provider",
        "Modal",
        "Sheet",
        "Dialog",
        "ScrollView",
    ] {
        assert!(is_container(name), "{name} must remain a container");
    }
    for name in ["Text", "Button", "TextInput", "Toggle", "Image"] {
        assert!(!is_container(name), "{name} must not be a container");
    }
}

/// Compiles `source` through the release pipeline the backends share and
/// returns the structural view tree.
fn walk(source: &str) -> Vec<ViewNode> {
    let ast = parse(source, 0, "view-tree-split-gate.flux").expect("fixture must parse");
    let typed = type_check(&ast).expect("fixture must type-check");
    let lowered = lower(&ast, &typed).expect("fixture must lower");
    let bridge = Bridge::build(&ast);
    view_tree(&lowered, &bridge)
}

/// The structural walk is byte-identical for a fixture reaching every
/// [`ViewNode`] variant the split distributes: `Component`, `Primitive`,
/// `If`, `ForEach`, `Match`, `Router`, and `Screen`. `ViewNode` is
/// `PartialEq`, so this pins the exact tree the parity harness compares.
#[test]
fn structural_walk_output_is_byte_identical() {
    let source = "compo Counter\n  state count: Int = 0\n  state items: List[String] = []\n\n  Column(gap: 8) {\n    if count > 0 {\n      Text(\"positive\")\n    }\n    ForEach(items, key: fn(item) { item.name }) { item =>\n      Text(item)\n    }\n    match count {\n      * => Text(\"other\")\n      0 => Text(\"zero\")\n    }\n    Button(text: \"+\", onClick: || { count = count + 1 })\n  }\n\ncompo Nav\n  Router {\n    Screen(\"home\") { Home() }\n    Screen(\"profile\") { Profile() }\n  }\n\ncompo Home\n  Text(\"home\")\n\ncompo Profile\n  Text(\"profile\")\n";
    let roots = walk(source);

    assert_eq!(
        roots,
        vec![
            ViewNode::Component {
                name: "Counter".to_owned(),
                children: vec![ViewNode::Primitive {
                    name: "Column".to_owned(),
                    props: vec![],
                    children: vec![
                        ViewNode::If {
                            cond: "(count > 0)".to_owned(),
                            then_branch: vec![ViewNode::Primitive {
                                name: "Text".to_owned(),
                                props: vec![],
                                children: vec![],
                            }],
                            else_branch: vec![],
                        },
                        ViewNode::ForEach {
                            collection: "items".to_owned(),
                            key_path: "key:.name".to_owned(),
                        },
                        ViewNode::Match {
                            scrutinee: "count".to_owned(),
                            arms: vec![
                                (
                                    "_".to_owned(),
                                    vec![ViewNode::Primitive {
                                        name: "Text".to_owned(),
                                        props: vec![],
                                        children: vec![],
                                    }],
                                ),
                                (
                                    "0".to_owned(),
                                    vec![ViewNode::Primitive {
                                        name: "Text".to_owned(),
                                        props: vec![],
                                        children: vec![],
                                    }],
                                ),
                            ],
                        },
                        ViewNode::Primitive {
                            name: "Button".to_owned(),
                            props: vec![],
                            children: vec![],
                        },
                    ],
                }],
            },
            ViewNode::Component {
                name: "Nav".to_owned(),
                children: vec![ViewNode::Router {
                    children: vec![
                        ViewNode::Screen {
                            route: "\"home\"".to_owned(),
                            children: vec![ViewNode::Primitive {
                                name: "Home".to_owned(),
                                props: vec![],
                                children: vec![],
                            }],
                        },
                        ViewNode::Screen {
                            route: "\"profile\"".to_owned(),
                            children: vec![ViewNode::Primitive {
                                name: "Profile".to_owned(),
                                props: vec![],
                                children: vec![],
                            }],
                        },
                    ],
                }],
            },
            ViewNode::Component {
                name: "Home".to_owned(),
                children: vec![ViewNode::Primitive {
                    name: "Text".to_owned(),
                    props: vec![],
                    children: vec![],
                }],
            },
            ViewNode::Component {
                name: "Profile".to_owned(),
                children: vec![ViewNode::Primitive {
                    name: "Text".to_owned(),
                    props: vec![],
                    children: vec![],
                }],
            },
        ],
        "structural walk changed — the split must be behavior-identical"
    );
}
