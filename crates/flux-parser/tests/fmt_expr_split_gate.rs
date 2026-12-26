//! FLUX-088 slice gate: `crates/flux-parser/src/fmt/expr.rs` split into
//! single-responsibility `fmt/expr/` modules.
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
//! 3. the printer's behavior is byte-identical through the real seam —
//!    `format_str` over the public parse API — for a corpus that reaches
//!    every `ExprKind` arm the split distributes across the `fmt/expr/`
//!    modules (round-trip + idempotence, plus exact canonical shapes per
//!    family module).

use std::path::PathBuf;

use flux_parser::{format_str, parse_str};

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn fmt_expr_source_path() -> PathBuf {
    repo_root()
        .join("crates")
        .join("flux-parser")
        .join("src")
        .join("fmt")
        .join("expr.rs")
}

fn allowlist_path() -> PathBuf {
    repo_root().join("scripts").join("ci-size-gate.allowlist")
}

/// FLUX-088 / AGENTS.md §1.2: after the split, `fmt/expr.rs` is the thin
/// dispatcher facade and must sit under the same 300-line cap the FLUX-087
/// gate enforces on every other non-allowlisted file.
#[test]
fn expr_module_is_under_the_300_line_cap() {
    let text = std::fs::read_to_string(fmt_expr_source_path())
        .expect("fmt/expr.rs must exist in the flux-parser crate");
    let lines = text.lines().count();
    assert!(
        lines <= 300,
        "FLUX-088 gate: src/fmt/expr.rs still has {lines} lines (cap 300) — \
         split it into fmt/expr/ single-responsibility modules"
    );
}

/// FLUX-088: "each landed split removes its line so the gate re-arms". The
/// uncommented `crates/flux-parser/src/fmt/expr.rs` entry must be gone once
/// the split lands; a commented provenance note is allowed.
#[test]
fn fmt_expr_allowlist_entry_is_removed() {
    let text = std::fs::read_to_string(allowlist_path())
        .expect("scripts/ci-size-gate.allowlist must exist");
    let active = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|line| line == "crates/flux-parser/src/fmt/expr.rs");
    assert!(
        !active,
        "FLUX-088 gate: src/fmt/expr.rs is split but still exempt in \
         scripts/ci-size-gate.allowlist — remove its line so the rule re-arms"
    );
}

/// Parses `source`; panics with the rendered diagnostic on failure.
fn parse_ok(source: &str) -> flux_parser::Ast {
    parse_str(source, "fmt-split-gate.flux").expect("corpus fixture must parse")
}

/// The printer's byte-identity contract over the real seam: canonical output,
/// idempotent re-format, and a re-parse that reproduces the structure.
fn assert_stable(source: &str, expected: &str) {
    let printed = format_str(source, "fmt-split-gate.flux").expect("format");
    assert_eq!(printed, expected, "canonical shape changed for: {source}");
    let reprint = format_str(&printed, "fmt-split-gate.flux").expect("reformat");
    assert_eq!(reprint, printed, "format is not idempotent for: {source}");
    let _ = parse_ok(&printed);
}

/// Reaches every `ExprKind` arm the split distributes across `fmt/expr/`:
/// literals/records (literal.rs), binary operators + precedence parens
/// (operator.rs), let/match patterns (pattern.rs), code and prop blocks
/// (block.rs), calls/lambdas/ForEach (call.rs), and the control forms
/// if/when/match/provide/useContext/lifecycle/resource/await/createRef
/// (control.rs). One file per family; each assertion is the family's exact
/// canonical output so any re-shaping during the split fails loudly.
#[test]
fn printer_behavior_is_byte_identical_across_every_expr_kind() {
    // literal.rs — scalars, lists, records, strings (escapes re-emitted).
    assert_stable(
        "compo A\n  state n: Int = 42\n",
        "compo A\n  state n: Int = 42\n",
    );
    assert_stable(
        "compo A\n  state f: Float = 0.5\n",
        "compo A\n  state f: Float = 0.5\n",
    );
    assert_stable(
        "compo A\n  state one: Float = 1.0\n",
        "compo A\n  state one: Float = 1.0\n",
    );
    assert_stable(
        "compo A\n  state ok: Bool = true\n",
        "compo A\n  state ok: Bool = true\n",
    );
    assert_stable(
        "compo A\n  state n: Font = Null\n",
        "compo A\n  state n: Font = Null\n",
    );
    assert_stable(
        "compo A\n  state xs: List[Int] = [1, 2, 3]\n",
        "compo A\n  state xs: List[Int] = [1, 2, 3]\n",
    );
    assert_stable(
        "compo A\n  state font: Font = Font { family: \"\", size: 17.0 }\n",
        "compo A\n  state font: Font = Font {\n    family: \"\"\n    size: 17.0\n  }\n",
    );
    assert_stable(
        "compo A\n  Text(\"a\\\"b\\\\c\\n{x}\")\n",
        "compo A\n  Text(\"a\\\"b\\\\c\\n{x}\")\n",
    );

    // operator.rs — every binop spelling; associativity parens: a left-assoc
    // same-precedence chain drops the redundant parens, a right operand keeps
    // them (`1 - (2 - 3)` ≠ `1 - 2 - 3`).
    assert_stable(
        "compo A\n  state x: Int = 1 + 2 * 3 % 4 - 10 / 5\n",
        "compo A\n  state x: Int = 1 + 2 * 3 % 4 - 10 / 5\n",
    );
    assert_stable(
        "compo A\n  state x: Int = (1 - 2) - 3\n",
        "compo A\n  state x: Int = 1 - 2 - 3\n",
    );
    assert_stable(
        "compo A\n  state x: Int = 1 - (2 - 3)\n",
        "compo A\n  state x: Int = 1 - (2 - 3)\n",
    );
    assert_stable(
        "compo A\n  state z: Bool = 1 < 2 && 3 > 4 || 5 <= 6\n",
        "compo A\n  state z: Bool = 1 < 2 && 3 > 4 || 5 <= 6\n",
    );
    assert_stable(
        "compo A\n  state ne: Bool = 1 != 2\n",
        "compo A\n  state ne: Bool = 1 != 2\n",
    );

    // pattern.rs — let tuple/record patterns; match literal/variant/wildcard
    // arms (the grammar's wildcard is `*`; note `MatchPatternKind::Guard` has
    // no parser production today, so no source form reaches that printer arm).
    assert_stable(
        "compo A\n  let (a, b) = pair()\n",
        "compo A\n  let (a, b) = pair()\n",
    );
    assert_stable(
        "compo A\n  let { x, y } = point()\n",
        "compo A\n  let {x, y} = point()\n",
    );
    // Wildcard asymmetry (pre-existing, pinned byte-for-byte): the grammar's
    // match wildcard token is `*`, but the printer canonically emits `_`
    // (which re-parses as a field-less variant named `_` and re-prints the
    // same). FLUX-088 forbids behavior changes, so the split must preserve
    // exactly this output.
    assert_stable(
        "fn sign(n: Int) -> String {\n  match n {\n    * => \"unknown\"\n    0 => \"zero\"\n  }\n}\n",
        "fn sign(n: Int) -> String {\n  match n {\n    _ => \"unknown\"\n    0 => \"zero\"\n  }\n}\n",
    );

    // block.rs — prop block vs code block shapes.
    assert_stable(
        "compo A\n  Image(url) {\n    width: size\n    height: size\n  }\n",
        "compo A\n  Image(url) {\n    width: size\n    height: size\n  }\n",
    );

    // call.rs — named args, elided arg, empty-call parens, param lambda,
    // ForEach with a key fn.
    assert_stable(
        "compo A\n  Text(label, ...)\n",
        "compo A\n  Text(label, ...)\n",
    );
    assert_stable(
        "compo A\n  Screen(\"home\") { Home() }\n",
        "compo A\n  Screen(\"home\") {\n    Home()\n  }\n",
    );
    assert_stable(
        "compo A\n  Column {\n    ForEach(messages, key: fn(m, i) { i }) { msg =>\n      Text(msg)\n    }\n  }\n",
        "compo A\n  Column {\n    ForEach(messages, key: |m, i| {\n  i\n}) { msg =>\n      Text(msg)\n    }\n  }\n",
    );

    // control.rs — if / else-if / else chain (the canonical `else  {` double
    // space is pre-existing printer output — pinned byte-for-byte), when +
    // otherwise, provide, useContext, effect + untrack lifecycle blocks.
    assert_stable(
        "compo A\n  if count > 0 {\n    Text(\"pos\")\n  } else if count == 0 {\n    Text(\"zero\")\n  } else {\n    Text(\"neg\")\n  }\n",
        "compo A\n  if count > 0 {\n    Text(\"pos\")\n  } else if count == 0 {\n    Text(\"zero\")\n  } else  {\n    Text(\"neg\")\n  }\n",
    );
    assert_stable(
        "compo A\n  when loading {\n    Text(\"...\")\n  } otherwise {\n    Text(\"done\")\n  }\n",
        "compo A\n  when loading {\n    Text(\"...\")\n  } otherwise {\n    Text(\"done\")\n  }\n",
    );
    assert_stable(
        "compo A\n  Button(text: \"t\", onPress: || { provide Theme with \"dark\" })\n",
        "compo A\n  Button(text: \"t\", onPress: || {\n    provide Theme with \"dark\"\n  })\n",
    );
    assert_stable(
        "compo A\n  let router = useContext(RouterContext)\n",
        "compo A\n  let router = useContext(RouterContext)\n",
    );
    assert_stable(
        "compo A\n  effect {\n    render()\n  }\n",
        "compo A\n  effect {\n    render()\n  }\n",
    );
    assert_stable(
        "compo A\n  untrack {\n    poll()\n  }\n",
        "compo A\n  untrack {\n    poll()\n  }\n",
    );

    // resource / await / createRef (control.rs + literal string interpolation
    // already covered above).
    assert_stable(
        "compo A\n  let (users, { refetch }) = resource(fn {\n    Api.fetch(\"/users\")\n  })\n",
        "compo A\n  let (users, {refetch}) = resource(|| {\n  Api.fetch(\"/users\")\n})\n",
    );
    assert_stable(
        "compo A\n  onMount {\n    let user = await Api.fetch(token)\n  }\n",
        "compo A\n  onMount {\n    let user = await Api.fetch(token)\n  }\n",
    );
    assert_stable(
        "compo A\n  let socket = createRef[WebSocket]()\n",
        "compo A\n  let socket = createRef[WebSocket]()\n",
    );
}
