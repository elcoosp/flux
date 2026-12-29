//! View-expression and prop parsers for the Swift view tree.
//!
//! Parses one view expression `Name(...)` (with or without a trailing block)
//! into a [`ViewNode::Primitive`], extracting the canonical named-argument
//! subset that survives identically in both backends.

use crate::bridge::canonicalize_expr;
use crate::model::{ViewNode, is_container, normalize_view_name};
use crate::tokenize::{Token, match_brace, match_paren};

use crate::recognize_swift::{SwiftRecognitionError, parse_body};

pub(crate) fn parse_view(
    tokens: &[Token],
    start: usize,
) -> Result<(ViewNode, usize), SwiftRecognitionError> {
    let mut name = tokens[start].text.clone();
    // FLUX-093: SwiftUI has no dedicated icon view — a vector icon IS
    // `Image(systemName:)`. The file-image spelling is `Image(uiImage:)`, so
    // the first argument label distinguishes the two: fold `systemName` back
    // to the `Icon` flux surface so the dev tree (`Icon`) and the release tree
    // compare equal. Anything else keeps the `Image` surface.
    if name == "Image" {
        let arg_label = tokens.get(start + 2).map(|t| t.text.as_str());
        let arg_colon = tokens.get(start + 3).map(|t| t.text.as_str());
        if arg_label == Some("systemName") && arg_colon == Some(":") {
            name = "Icon".to_owned();
        }
    }
    let normalized = normalize_view_name(&name);
    let mut i = start + 1;
    // Skip an optional `( ... )` argument list (present for normal adapters;
    // absent for no-arg overlay containers like `FullScreenCover {`).
    let mut props: Vec<(String, String)> = Vec::new();
    if tokens.get(i).map(|t| t.text.as_str()) == Some("(") {
        let end = match_paren(tokens, i)
            .ok_or_else(|| SwiftRecognitionError(format!("unbalanced args in {normalized}")))?;
        // T-501: extract recognised props from the argument list.
        props = extract_swift_props(&normalized, &tokens[i..=end]);
        i = end + 1;
    }
    if tokens.get(i).map(|t| t.text.as_str()) == Some("{") {
        // Container layouts (Column/Row/VStack/HStack/Stack) and FLUX-038 overlay
        // containers (Modal/Sheet/Dialog) carry real structural children. Every
        // other adapter is a leaf: its trailing block is a codegen placeholder
        // (e.g. `Button(action: {}) { Text("") }`) and must not be recovered as a
        // child — the dev path models those adapters as childless.
        if is_container(&normalized) {
            let (children, after) = parse_body(tokens, i)?;
            return Ok((
                ViewNode::Primitive {
                    name: normalized,
                    props: props.clone(),
                    children,
                },
                after,
            ));
        }
        // Leaf adapter: consume the (empty or placeholder) block and stay childless.
        let end = match_brace(tokens, i)
            .ok_or_else(|| SwiftRecognitionError(format!("unbalanced body in {normalized}")))?;
        i = end + 1;
    }
    Ok((
        ViewNode::Primitive {
            name: normalized,
            props,
            children: vec![],
        },
        i,
    ))
}

/// Extracts recognised props from a Swift/Kotlin argument-list token slice.
///
/// Codegen emits named args as `name : value` (Swift) or `name = value` (Kotlin).
/// We surface only the canonical subset (`label`, `color`, `alignment`)
/// that survives as a named argument in both backends — matching the dev-side
/// `props_from_args`. `text` is excluded because the codegen renders it either
/// positionally (Text/Image) or as a child `Text(...)` node (Button).
pub(crate) fn extract_swift_props(_name: &str, args: &[Token]) -> Vec<(String, String)> {
    const RECOGNISED: &[&str] = &["label", "color", "alignment"];
    let mut out: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    // The first token is `(`, the last is `)`. Scan interior tokens.
    let interior: Vec<&str> = args
        .iter()
        .skip(1)
        .take(args.len().saturating_sub(2))
        .map(|t| t.text.as_str())
        .collect();
    while i < interior.len() {
        let tok = interior[i];
        // Named argument: `name : value` (Swift) or `name = value` (Kotlin).
        if RECOGNISED.contains(&tok)
            && i + 1 < interior.len()
            && (interior[i + 1] == ":" || interior[i + 1] == "=")
        {
            if let Some(val) = collect_value(&interior[i + 2..]) {
                out.push((tok.to_owned(), canonicalize_expr(&val.0)));
                i += 2 + val.1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Collects a single argument value from a token slice starting at `tokens`.
/// Returns `(rendered_value, token_count_consumed)` or `None` if the first
/// token is a comma (argument boundary).
fn collect_value(tokens: &[&str]) -> Option<(String, usize)> {
    if tokens.is_empty() || tokens[0] == "," {
        return None;
    }
    let first = tokens[0];
    if first.starts_with('"') {
        // String literal — count until closing quote token.
        let mut result = first.to_owned();
        let mut j = 1;
        while j < tokens.len() && !tokens[j].ends_with('"') && tokens[j] != "," {
            result.push_str(tokens[j]);
            j += 1;
        }
        if j < tokens.len() && tokens[j] != "," && tokens[j].ends_with('"') {
            result.push_str(tokens[j]);
            j += 1;
        }
        Some((result, j))
    } else if first == "(" {
        // Parenthesised group — find matching close.
        let mut depth = 1;
        let mut j = 1;
        while j < tokens.len() && depth > 0 {
            match tokens[j] {
                "(" => depth += 1,
                ")" => depth -= 1,
                _ => {}
            }
            if depth > 0 {
                j += 1;
            }
        }
        let collected: String = tokens[..=j].join(" ");
        Some((collected, j + 1))
    } else {
        // Single identifier or number token.
        Some((first.to_owned(), 1))
    }
}
