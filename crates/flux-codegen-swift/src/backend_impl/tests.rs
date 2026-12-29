//! Backend unit tests, moved verbatim from the monolith (FLUX-088).

use crate::backend_impl::Swift;
use flux_codegen_core::Backend;
use flux_codegen_core::backend::BackendText;

#[test]
fn sync_handler_stays_plain_closure() {
    let out = <Swift as Backend>::button_open("Button", "taps = (taps + 1)");
    assert!(out.contains("Button(action: { taps = (taps + 1) })"));
    assert!(!out.contains("Task "), "sync handler must not be wrapped");
}

#[test]
fn async_handler_wrapped_in_task() {
    // FLUX-064: an `await`ing handler is wrapped in `Task { }` so the
    // release path can suspend.
    let out = <Swift as Backend>::button_open("Button", "await Auth.login(\"u\")");
    assert!(
        out.contains("Button(action: { Task { await Auth.login(\"u\") } })"),
        "async handler not wrapped in Task: {out}"
    );
}

#[test]
fn swift_escapes_quotes() {
    // T-401: `Text("say \"hi\"")` — inner quotes must become Swift `\"`.
    let escaped = <Swift as BackendText>::escape_text("say \"hi\"");
    assert_eq!(escaped, r#"say \"hi\""#);
}

#[test]
fn swift_injection_cannot_terminate_literal() {
    // A string containing `\"){ ... }` must not close the Swift literal early.
    let payload = "\"){ evil() }";
    let escaped = <Swift as BackendText>::escape_text(payload);
    assert!(
        escaped.contains(r#"\""#),
        "Swift must escape `\"`: got {escaped}"
    );
    let inner = escaped;
    assert_no_bare_quote(&inner);
}

/// Asserts that `body` contains no unescaped `"`. A `"` is "escaped" only
/// when it immediately follows an odd number of backslashes.
fn assert_no_bare_quote(body: &str) {
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let mut backslashes = 0;
            let mut j = i;
            while j > 0 && bytes[j - 1] == b'\\' {
                backslashes += 1;
                j -= 1;
            }
            assert!(
                backslashes % 2 == 1,
                "unescaped bare `\"` in string body: {body}"
            );
        }
        i += 1;
    }
}

#[test]
fn icon_literal_resolves_to_the_sf_symbol_spelling() {
    // FLUX-093: the shared glyph table resolves `settings` → SF Symbol
    // `gearshape`; the emitted call is SwiftUI's vector-symbol spelling so the
    // parity recognizer folds it back to the `Icon` surface.
    let out = <Swift as Backend>::icon_expr(
        flux_codegen_core::primitives::IconSource::Literal(
            flux_codegen_core::primitives::icon_glyph("settings")
                .expect("settings is in the shared glyph table"),
        ),
        None,
    );
    assert_eq!(out, "Image(systemName: \"gearshape\")");
}

#[test]
fn icon_dynamic_name_keeps_the_runtime_expression() {
    // SF Symbols resolve at runtime, so a signal-driven name re-emits the
    // expression instead of degrading to a static glyph.
    let out = <Swift as Backend>::icon_expr(
        flux_codegen_core::primitives::IconSource::Dynamic("selectedIcon"),
        None,
    );
    assert_eq!(out, "Image(systemName: selectedIcon)");
}

#[test]
fn icon_label_emits_the_accessibility_modifier() {
    let out = <Swift as Backend>::icon_expr(
        flux_codegen_core::primitives::IconSource::Literal(
            flux_codegen_core::primitives::icon_glyph("play")
                .expect("play is in the shared glyph table"),
        ),
        Some("\"Play\""),
    );
    assert_eq!(
        out,
        "Image(systemName: \"play.fill\").accessibilityLabel(\"Play\")"
    );
}
