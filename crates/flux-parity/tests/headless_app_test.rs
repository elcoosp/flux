//! Headless `.flux` app-test harness integration tests (FLUX-034).
//!
//! Proves the user-facing API in `flux_parity::harness`:
//!  1. a `.flux` component lowers headlessly and its structural shadow tree is
//!     assertable;
//!  2. a synthetic tap expressed as an Appendix-E ISA program updates a signal
//!     cell that the test can read back.

use flux_parity::{render_component, run_tap, signal_after_tap};
use flux_syntax::{SignalId, Value};

/// A minimal counter component: a `Column` containing a `Text` and a `Button`.
/// Syntax follows the indentation-delimited "dream" surface (ADR-0029).
const COUNTER: &str = r#"
compo Counter
    $count: Int = 0

    Column gap: 8.0
        Text text: "tapped {count} times"
        Button text: "Increment", onPress: || { count = count + 1 }
"#;

#[test]
fn headless_render_builds_view_tree() {
    let comp = render_component(COUNTER, 1).expect("counter lowers headlessly");
    // The top-level component is present and named.
    assert_eq!(comp.count("Counter"), 1);
    // Its structural children (Column > Text, Button) are recoverable.
    assert_eq!(comp.count("Column"), 1);
    assert_eq!(comp.count("Text"), 1);
    assert_eq!(comp.count("Button"), 1);
    // The first Button node exists for deeper assertions.
    assert!(comp.find_first("Button").is_some());
}

#[test]
fn headless_render_rejects_bad_source() {
    let err = render_component("component { not valid flux", 2).unwrap_err();
    assert!(err.to_string().contains("headless render error"));
}

/// A handler that writes `Int(7)` into signal cell 1, then halts.
///   LOAD_INT_CONST r0, 7   (0xB0, dst=0, i64=7)
///   WRITE_SIGNAL   id=1, r0 (0x11, u32 id=1, u8 src=0)
///   HALT                  (0x00)
fn tap_writes_signal_one() -> Vec<u8> {
    let mut p = Vec::new();
    p.push(0xB0); // LOAD_INT_CONST
    p.push(0); // dst = r0
    p.extend_from_slice(&7_i64.to_le_bytes()); // value = 7
    p.push(0x11); // WRITE_SIGNAL
    p.extend_from_slice(&1_u32.to_le_bytes()); // signal id = 1
    p.push(0); // src = r0
    p.push(0x00); // HALT
    p
}

#[test]
fn synthetic_tap_updates_signal() {
    let program = tap_writes_signal_one();
    let out = run_tap(&program, Value::Null).expect("tap runs");
    // Signal cell 1 was written with Int(7).
    let written: Vec<_> = out
        .signals
        .iter()
        .filter(|(id, _)| *id == SignalId::from(1u32))
        .collect();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].1, Value::Int(7));

    // And the convenience helper returns exactly that value.
    let v = signal_after_tap(&program, Value::Null, SignalId::from(1u32))
        .expect("tap runs")
        .expect("signal 1 was written");
    assert_eq!(v, Value::Int(7));
}

#[test]
fn synthetic_tap_reports_vm_fault() {
    // A single invalid opcode must surface as a RenderError, not a panic.
    let err = signal_after_tap(&[0xFF], Value::Null, SignalId::from(1u32)).unwrap_err();
    assert!(err.to_string().contains("vm:"));
}

// ── FLUX-034: tap through the REAL lowering ─────────────────────────────────
//
// `run_tap` above needed caller-supplied ISA bytes because the harness did not
// keep the lowered IR. The lowering exists (flux-ir compiles every handler body
// to Appendix-E bytecode — the same bytes the dev server ships on the wire), so
// the harness now compiles the component itself and `tap` dispatches the REAL
// handler bytes on the reference VM.

/// Tapping a node by name + canonical verb dispatches the REAL lowered handler
/// bytecode and updates the real signal cells.
#[test]
fn tap_dispatches_the_real_lowered_handler() {
    let mut comp = render_component(COUNTER, 1).expect("counter lowers headlessly");

    // Before the tap the seeded cell reads 0.
    assert_eq!(
        comp.signal("count").expect("count resolves").expect("read"),
        Value::Int(0),
        "state seed initializes the cell"
    );

    let report = comp.tap("Button", "onPress").expect("tap dispatches");
    assert_eq!(report.written.len(), 1, "exactly one cell was written");
    assert_eq!(report.written[0].1, Value::Int(1));

    // The cell now reads 1 through the real store.
    assert_eq!(
        comp.signal("count").expect("count resolves").expect("read"),
        Value::Int(1)
    );
}

/// Repeated taps thread cell state: each dispatch reads what the previous one
/// wrote.
#[test]
fn repeated_taps_thread_signal_state() {
    let mut comp = render_component(COUNTER, 1).expect("counter lowers headlessly");
    for _ in 0..3 {
        comp.tap("Button", "onPress").expect("tap dispatches");
    }
    assert_eq!(
        comp.signal("count").expect("count resolves").expect("read"),
        Value::Int(3)
    );
}

/// Unknown node names and verbs without a bound handler fail with actionable
/// errors instead of panicking.
#[test]
fn tap_rejects_unknown_node_and_missing_verb() {
    let mut comp = render_component(COUNTER, 1).expect("counter lowers headlessly");

    let no_node = comp.tap("Slider", "onPress").unwrap_err();
    assert!(no_node.to_string().contains("Slider"), "{no_node}");

    // The Text node exists but carries no onPress handler.
    let no_verb = comp.tap("Text", "onPress").unwrap_err();
    assert!(
        no_verb.to_string().contains("onPress") && no_verb.to_string().contains("Text"),
        "{no_verb}"
    );
}

/// Unknown signal names fail with an error naming the signal.
#[test]
fn signal_resolves_only_declared_names() {
    let comp = render_component(COUNTER, 1).expect("counter lowers headlessly");
    let err = comp.signal("nope").unwrap_err();
    assert!(err.to_string().contains("nope"), "{err}");
}
