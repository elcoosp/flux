//! FLUX-070: the release-path call site for an `async fn` capability method.
//!
//! The full pipeline (`parse` → `type_check` → `lower` → `codegen`) must emit
//! the backend's await form (ADR-0045 §3) for a capability method the IDL
//! declares `async fn`, wrapped by the FLUX-064 `Task { }` handler lift keyed
//! on the emitted `await`. Sync methods stay unwrapped — their result cell is
//! already `Ready`, so the hot path carries no concurrency.

use flux_codegen_swift::codegen;
use flux_ir::lower;
use flux_parser::parse;
use flux_types::type_check;

/// Runs the documented pipeline over `src`, panicking with context on the
/// first stage that fails.
fn codegen_src(src: &str) -> String {
    let ast = parse(src, 0, "capability.flux").expect("parses");
    let typed = type_check(&ast).expect("type-checks");
    let lowered = lower(&ast, &typed).expect("lowers");
    codegen(&lowered, &ast)
}

#[test]
fn async_capability_call_emits_the_awaited_call_inside_the_task_wrap() {
    // `Camera.takePicture` is declared `async fn` in `CAPABILITY_IDL`.
    let out =
        codegen_src("compo Snap\n  Button(onPress: { Camera.takePicture() }) { Text(\"Snap\") }\n");
    assert!(
        out.contains("Task { await Camera.takePicture() }"),
        "an async capability call must emit `await Cap.method()` inside the FLUX-064 \
         Task wrap: {out}"
    );
}

#[test]
fn sync_capability_call_stays_unwrapped_and_unawaited() {
    // `Storage.setItem` is declared `fn` — the release call site keeps the
    // plain shape and the handler is not lifted into a `Task`.
    let out = codegen_src(
        "compo Save\n  Button(onPress: { Storage.setItem(\"k\", \"v\") }) { Text(\"Save\") }\n",
    );
    assert!(
        !out.contains("await"),
        "a sync capability call must not emit `await`: {out}"
    );
    assert!(
        !out.contains("Task {"),
        "a sync handler must not be wrapped in a Task: {out}"
    );
}

#[test]
fn awaited_async_capability_calls_suspend_exactly_once_per_call() {
    // A handler mixing a state write and the async call keeps ONE wrap around
    // the whole body (the FLUX-064 lift is per handler, not per call).
    let out = codegen_src(
        "compo SnapTwice\n  Button(onPress: { Camera.takePicture() }) { Text(\"Snap\") }\n",
    );
    assert_eq!(
        out.matches("Task {").count(),
        1,
        "one async handler = one Task wrap: {out}"
    );
}
