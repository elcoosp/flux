//! Native spelling helpers for the Kotlin backend: scalar type names, the import prelude, text escaping, named arguments, list/interpolation forms, and the registry view-name lookup.

use flux_codegen_core::primitives::PrimitiveSpec;

pub(crate) fn record_type(fields: &[String]) -> String {
    format!("/* record */ ({})", fields.join(", "))
}

pub(crate) fn interp_open() -> &'static str {
    "${"
}

pub(crate) fn interp_close() -> &'static str {
    "}"
}

pub(crate) fn list_literal(elements: &[String]) -> String {
    format!("listOf({})", elements.join(", "))
}

pub(crate) fn render_await(expr: &str) -> String {
    // Audit T-403.8: Kotlin launches a coroutine — replace `await expr`
    // with `expr.await()` inside the coroutine.
    format!("{expr}.await()")
}

pub(crate) fn list_type(element: &str) -> String {
    format!("List<{element}>")
}

pub(crate) fn unsupported_placeholder() -> String {
    "/* unsupported expr */ 0".to_owned()
}

pub(crate) fn native_name(spec: &PrimitiveSpec) -> &'static str {
    spec.kotlin_view
}

pub(crate) fn prelude() -> &'static str {
    // Round-16: `Color(0xFF…)` (in the FluxTheme block) needs
    // `androidx.compose.ui.graphics.Color`, and `<n>.sp` needs
    // `androidx.compose.ui.unit.sp`. Both were missing from the emitted
    // import block, so every generated file failed type-check with
    // `unresolved reference 'Color'` / `'sp'`. The Swift prelude emits
    // equivalent symbols via `import SwiftUI`, which is why the same bug
    // never surfaced there.
    "package dev.flux.app\n\n\
import androidx.compose.animation.core.*\n\
import androidx.compose.foundation.Image\n\
import androidx.compose.foundation.layout.*\n\
import androidx.compose.foundation.lazy.*\n\
import androidx.compose.foundation.shape.RoundedCornerShape\n\
import androidx.compose.foundation.text.KeyboardActions\n\
import androidx.compose.foundation.text.KeyboardOptions\n\
import androidx.compose.material3.*\n\
import androidx.compose.material3.Button\n\
import androidx.compose.material3.Text\n\
import androidx.compose.runtime.*\n\
import androidx.compose.ui.Alignment\n\
import androidx.compose.ui.Modifier\n\
import androidx.compose.ui.graphics.Color\n\
import androidx.compose.ui.res.painterResource\n\
import androidx.compose.ui.text.input.KeyboardType\n\
import androidx.compose.ui.unit.dp\n\
import androidx.compose.ui.unit.sp\n\
import androidx.navigation.NavHostController\n\
import androidx.navigation.compose.NavHost\n\
import androidx.navigation.compose.composable\n\
import androidx.navigation.compose.rememberNavController\n\
import kotlinx.coroutines.GlobalScope\n\
import kotlinx.coroutines.launch\n\n"
}

pub(crate) fn escape_text(s: &str) -> String {
    // Kotlin metacharacters: backslash, double quote, and $ (string templates).
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

pub(crate) fn named_arg(name: &str, value: &str) -> String {
    // Kotlin named arguments require `=`; `:` is a syntax error at a call
    // site. Swift's default (in the trait) is `name: value`.
    format!("{name} = {value}")
}
