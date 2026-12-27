//! Unit tests for the lowering module's helper layer (FLUX-088 split): the
//! FNV-1a prop-index collision detection (audit P2.9 / theme #2), the
//! call-site-salted inlining ids (audit C6) and the checked u16 bytecode
//! narrowing (audit H14).

use flux_syntax::NodeId;

use super::lower;
use super::props::narrow_bytecode_len;
use super::{detect_prop_index_collision, prop_index_for_name};

/// Two distinct prop names that hash to the same FNV-1a u16 slot
/// must be detected as a collision (audit P2.9).
#[test]
fn prop_index_collision_is_detected() {
    // Find a collision with "foo" by brute force over a wider space.
    let foo_idx = prop_index_for_name("foo");
    let mut collision = None;
    for i in 0u32..1_000_000 {
        let candidate = format!("p{i:06x}");
        if prop_index_for_name(&candidate) == foo_idx && candidate != "foo" {
            collision = Some(candidate);
            break;
        }
    }
    let collision = collision.expect("should find a collision within 1M tries");

    // Verify the free function maps both to the same idx.
    assert_eq!(prop_index_for_name("foo"), prop_index_for_name(&collision));
    assert_ne!("foo", collision);
}

/// The collision detector fires when two distinct names hit the same
/// FNV-1a slot (audit theme #2).
#[test]
fn prop_index_collision_detector_fires() {
    // Brute-force a distinct name that collides with "foo" (same technique
    // as `prop_index_collision_is_detected`).
    let foo_idx = prop_index_for_name("foo");
    let mut collision = None;
    for i in 0u32..1_000_000 {
        let candidate = format!("p{i:06x}");
        if prop_index_for_name(&candidate) == foo_idx && candidate != "foo" {
            collision = Some(candidate);
            break;
        }
    }
    let collision = collision.expect("must find a collision within 1M tries");
    let hit = detect_prop_index_collision(&["foo", "bar", &collision]);
    assert!(hit.is_some(), "detector must fire on the known collision");
}

/// The collision detector returns `None` for a clean name set.
#[test]
fn prop_index_collision_detector_clean() {
    assert!(detect_prop_index_collision(&["alpha", "beta", "gamma"]).is_none());
}

/// Two inlined bodies of the same component must produce distinct
/// NodeIds for the same child expression (audit C6). Without the
/// call-site salt, `expr_node_id` derives identical ids from identical
/// spans and the arena silently drops one.
#[test]
fn inlined_component_bodies_get_distinct_ids_per_call_site() {
    let src = "compo Row(label: String)\n  Text(label)\n\ncompo App\n  state a: String = \"x\"\n  state b: String = \"y\"\n  Row(label: a)\n  Row(label: b)\n";
    let ast = flux_parser::parse(src, 0, "test.flux").expect("parses");
    let typed = flux_types::type_check(&ast).expect("well-typed");
    let lowered = lower(&ast, &typed).expect("lowers");

    let ids: Vec<NodeId> = lowered.arena.all_ids().collect();
    let mut unique = std::collections::BTreeSet::new();
    for id in &ids {
        assert!(unique.insert(*id), "duplicate NodeId {id:#x} in arena");
    }
    // With two Row inlinings, each containing a Text child, we expect
    // at least: 2 component decls + 1 App component + 2 Row call-sites
    // + 2 inlined Text nodes = 7 distinct ids.
    assert!(ids.len() >= 7, "expected >= 7 nodes, got {}", ids.len());
}

#[test]
fn narrow_bytecode_len_accepts_u16_max() {
    assert_eq!(
        narrow_bytecode_len(u16::MAX as usize).unwrap(),
        u16::MAX,
        "u16::MAX must narrow cleanly"
    );
}

#[test]
fn narrow_bytecode_len_rejects_u16_max_plus_one() {
    let err =
        narrow_bytecode_len(u16::MAX as usize + 1).expect_err("u16::MAX + 1 must be rejected");
    let rendered = format!("{err:?}");
    assert!(
        rendered.contains("exceeds the u16 wire length prefix"),
        "error must mention the u16 prefix limit, got: {rendered}"
    );
}

#[test]
fn narrow_bytecode_len_rejects_huge() {
    assert!(
        narrow_bytecode_len(usize::MAX).is_err(),
        "usize::MAX must be rejected, not wrap to a small u16"
    );
}
