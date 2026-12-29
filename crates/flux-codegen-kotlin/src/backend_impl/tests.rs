//! Backend unit tests, moved verbatim from the monolith (FLUX-088).

use crate::backend_impl::Kotlin;
use flux_codegen_core::Backend;
use flux_codegen_core::backend::BackendText;

#[test]
fn sync_handler_stays_plain_closure() {
    // A non-async handler must not be wrapped in a coroutine.
    let out = <Kotlin as Backend>::button_open("Button", "taps = (taps + 1)");
    assert!(out.contains("Button(onClick = { taps = (taps + 1) })"));
    assert!(!out.contains("launch"), "sync handler must not be wrapped");
}

#[test]
fn async_handler_wrapped_in_launch() {
    // FLUX-064: an `await`ing handler is wrapped in `GlobalScope.launch`
    // so the release path can suspend without blocking the UI thread.
    let out = <Kotlin as Backend>::button_open("Button", "await Auth.login(\"u\")");
    assert!(
        out.contains("Button(onClick = { GlobalScope.launch { await Auth.login(\"u\") } })"),
        "async handler not wrapped in launch: {out}"
    );
}

#[test]
fn kotlin_escapes_dollar_sign() {
    // T-401: the scaffold fixture `tapped $count times` must produce `\$`
    // in Kotlin output so `$` is not treated as a string-template token.
    let escaped = <Kotlin as BackendText>::escape_text("tapped $count times");
    assert!(
        escaped.contains(r"\$"),
        "Kotlin must escape `$`: got {escaped}"
    );
}

#[test]
fn unknown_animation_curve_falls_back_to_tween() {
    // Security audit: an unknown curve name is arbitrary user text; the
    // old code spliced it verbatim into the generated Kotlin
    // (`animationSpec = <payload>`), a code-injection point. It must fall
    // back to the safe `tween()` default, mirroring Swift's
    // `Animation.default` fallback.
    let payload = "0f); evil()(y";
    let out = <Kotlin as Backend>::animation_spec(payload);
    assert_eq!(out, "tween()", "unknown curve must not be spliced: {out}");
    assert!(
        !out.contains("evil"),
        "injected curve text must not survive: {out}"
    );
    // The empty-curve case keeps the same safe default.
    assert_eq!(<Kotlin as Backend>::animation_spec(""), "tween()");
}

#[test]
fn kotlin_escapes_quotes() {
    // `Text("say \"hi\"")` — inner quotes must become Kotlin `\"`.
    let escaped = <Kotlin as BackendText>::escape_text("say \"hi\"");
    assert_eq!(escaped, r#"say \"hi\""#);
}

#[test]
fn kotlin_injection_cannot_terminate_literal() {
    let payload = "\"){ evil() }";
    let escaped = <Kotlin as BackendText>::escape_text(payload);
    assert!(
        escaped.contains(r#"\""#),
        "Kotlin must escape `\"`: got {escaped}"
    );
    // Wrap in quotes like render_string does; verify no bare `"` in the body.
    let lit = format!("\"{}\"", escaped);
    let inner = &lit[1..lit.len() - 1];
    assert_no_bare_quote(inner);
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
fn icon_literal_resolves_to_the_material_vector_spelling() {
    // FLUX-093: the shared glyph table resolves `settings` → the fully
    // qualified material-icons-core vector, so generated files compile
    // standalone (no extra import) and the parity recognizer sees one `Icon(`
    // view call.
    let out = <Kotlin as Backend>::icon_expr(
        flux_codegen_core::primitives::IconSource::Literal(
            flux_codegen_core::primitives::icon_glyph("settings")
                .expect("settings is in the shared glyph table"),
        ),
        None,
    );
    assert_eq!(
        out,
        "Icon(imageVector = androidx.compose.material.icons.Icons.Filled.Settings, contentDescription = null)"
    );
}

#[test]
fn icon_dynamic_name_degrades_to_the_default_vector() {
    // Material icons are compile-time vectors: a runtime name cannot be
    // mapped, so the backend degrades to the table default (Appendix F).
    let out = <Kotlin as Backend>::icon_expr(
        flux_codegen_core::primitives::IconSource::Dynamic("selectedIcon"),
        None,
    );
    assert_eq!(
        out,
        "Icon(imageVector = androidx.compose.material.icons.Icons.Filled.Star, contentDescription = null)"
    );
}

#[test]
fn icon_label_emits_the_content_description() {
    let out = <Kotlin as Backend>::icon_expr(
        flux_codegen_core::primitives::IconSource::Literal(
            flux_codegen_core::primitives::icon_glyph("play")
                .expect("play is in the shared glyph table"),
        ),
        Some("\"Play\""),
    );
    assert_eq!(
        out,
        "Icon(imageVector = androidx.compose.material.icons.Icons.Filled.PlayArrow, contentDescription = \"Play\")"
    );
}
