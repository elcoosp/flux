//! FLUX-070: the release-path call site for an `async fn` capability method
//! (Kotlin backend).
//!
//! The full pipeline (`parse` → `type_check` → `lower` → `codegen`) must emit
//! the coroutine `.await()` form (ADR-0045 §3) for a capability method the IDL
//! declares `async fn`, wrapped by the FLUX-064 `GlobalScope.launch { }`
//! handler lift keyed on the emitted `await`. Sync methods stay unwrapped.

use flux_codegen_kotlin::codegen;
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
fn async_capability_call_emits_the_awaited_call_inside_the_coroutine_wrap() {
    // `Geolocation.getCurrentPosition` is declared `async fn` in
    // `CAPABILITY_IDL` (FLUX-070 names `Geolocation.get` async).
    let out = codegen_src(
        "compo Locate\n  Button(onPress: { Geolocation.getCurrentPosition() }) { Text(\"Where\") }\n",
    );
    assert!(
        out.contains("GlobalScope.launch { Geolocation.getCurrentPosition().await() }"),
        "an async capability call must emit `Cap.method().await()` inside the \
         FLUX-064 coroutine wrap: {out}"
    );
}

#[test]
fn sync_capability_call_stays_unwrapped_and_unawaited() {
    // `RouterNav.navigate` is declared `fn`; its dedicated native emission
    // (route push) carries no await and no coroutine wrap.
    let out = codegen_src(
        "compo Nav\n  Button(onPress: { RouterNav.navigate(\"settings\") }) { Text(\"Go\") }\n",
    );
    assert!(
        !out.contains(".await()"),
        "a sync capability call must not emit `.await()`: {out}"
    );
    assert!(
        !out.contains("GlobalScope.launch"),
        "a sync handler must not be wrapped in a coroutine: {out}"
    );
}
