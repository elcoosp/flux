//! FLUX-070 / ADR-0045 §3: the capability IDL's sync/async declaration decides
//! the shape emitted after `CALL_CAP`.
//!
//! > **sync method:** `CALL_CAP` → read `result_reg` directly (cell already
//! > `Ready`). No `AWAIT`. Zero extra cost; preserves the hot synchronous path.
//! > **async method:** `CALL_CAP` → `AWAIT result_reg` (future_reg ==
//! > result_reg). The cell id is the future. (ADR-0045 §3, "Lowering decides
//! > sync-vs-async from the capability IDL")
//!
//! These tests pin exactly that contract on the real lowering seam:
//! `Camera.takePicture` (declared `async fn` in [`CAPABILITY_IDL`]) lowers
//! `CALL_CAP` followed by `AWAIT result, result`; `RouterNav.navigate` and
//! `Storage.setItem` (declared `fn`) emit `CALL_CAP` alone.

use flux_parser::{Block, BlockItem, Expr, ExprKind, Ident};
use flux_syntax::opcode::raw;
use flux_syntax::{SignalId, StringTable};

use super::helpers::{count_scope, ident, span};
use crate::lower::bytecode::{IrMetadata, compile_handler};

/// Builds `<cap>.<method>(<args>)` as the `Field`-receiver call form the
/// parser produces for capability method calls.
fn capability_call(cap: &str, method: &str, args: Vec<Expr>) -> Expr {
    Expr {
        kind: ExprKind::Call {
            callee: Box::new(Expr {
                kind: ExprKind::Field {
                    base: Box::new(ident(cap)),
                    field: Ident {
                        name: method.to_owned(),
                        span: span(),
                    },
                },
                span: span(),
            }),
            args: args.into_iter().map(flux_parser::Arg::Positional).collect(),
            trailing: None,
        },
        span: span(),
    }
}

/// Builds a string-literal argument (`"text"`).
fn str_arg(text: &str) -> Expr {
    Expr {
        kind: ExprKind::Str(vec![flux_parser::StrPart::Text(text.to_owned())]),
        span: span(),
    }
}

/// Compiles a handler whose body is the single `call` expression.
fn compile_call(call: Expr) -> Vec<u8> {
    let body = Block {
        params: vec![],
        items: vec![BlockItem::Expr(call)],
        span: span(),
    };
    let (bytecode, _) = compile_handler(
        &body,
        &count_scope(),
        &std::collections::HashSet::new(),
        &IrMetadata {
            field_indices: &std::collections::HashMap::new(),
            expr_types: &std::collections::HashMap::new(),
        },
        &mut std::collections::HashMap::new(),
        span(),
        &mut |_s| StringTable::new().intern(_s),
    )
    .unwrap_or_else(|e| unreachable!("capability call lowers: {}", e.message));
    bytecode
}

/// Locates the `CALL_CAP` payload and returns `(cap_id, method_id,
/// result_reg)`.
fn call_cap_payload(bytecode: &[u8]) -> (u32, u16, u8) {
    let pos = bytecode
        .iter()
        .position(|b| *b == raw::CALL_CAP)
        .unwrap_or_else(|| panic!("CALL_CAP opcode present: {bytecode:?}"));
    let cap_id = u32::from_le_bytes(
        bytecode[pos + 2..pos + 6]
            .try_into()
            .unwrap_or_else(|_| unreachable!("4-byte slice")),
    );
    let method_id = u16::from_le_bytes(
        bytecode[pos + 6..pos + 8]
            .try_into()
            .unwrap_or_else(|_| unreachable!("2-byte slice")),
    );
    (cap_id, method_id, bytecode[pos + 1])
}

/// The `(cap_id, method_id)` the host `CapabilityRegistry` is built from —
/// read through the real manifest, so the test cannot drift from the IDL.
fn manifest_ids(cap: &str, method: &str) -> (u32, u16) {
    let cap_id = flux_types::CapabilityIdl::id_for(cap)
        .unwrap_or_else(|| panic!("{cap} is in CAPABILITY_IDL"));
    let method_id = flux_types::CapabilityIdl::method_id_for(cap, method)
        .unwrap_or_else(|| panic!("{cap}.{method} is in CAPABILITY_IDL"));
    (cap_id, method_id)
}

/// Asserts `CALL_CAP` is immediately followed by `AWAIT result, result` —
/// the ADR-0045 §3 async shape (the cell id in `result_reg` is the future).
fn assert_await_follows_call_cap(bytecode: &[u8]) {
    let result_reg = call_cap_payload(bytecode).2;
    // CALL_CAP: opcode, result_reg, cap u32, method u16, args_reg → 9 bytes.
    let await_pos = pos_of_call_cap(bytecode) + 9;
    assert_eq!(
        bytecode.get(await_pos),
        Some(&raw::AWAIT),
        "an async capability call must be followed by AWAIT: {bytecode:?}"
    );
    assert_eq!(
        bytecode.get(await_pos + 1),
        Some(&result_reg),
        "AWAIT future_reg reads the CALL_CAP result cell id: {bytecode:?}"
    );
    assert_eq!(
        bytecode.get(await_pos + 2),
        Some(&result_reg),
        "AWAIT future_reg == result_reg (ADR-0045 §3): {bytecode:?}"
    );
}

fn pos_of_call_cap(bytecode: &[u8]) -> usize {
    bytecode
        .iter()
        .position(|b| *b == raw::CALL_CAP)
        .unwrap_or_else(|| panic!("CALL_CAP opcode present: {bytecode:?}"))
}

/// The row's acceptance criterion (FLUX-070 Lowering): a handler calling an
/// `async fn` capability (`Camera.takePicture`) lowers to `CALL_CAP` **plus**
/// `AWAIT result_reg, result_reg` with the manifest's `(cap_id, method_id)`.
#[test]
fn async_capability_method_lowers_call_cap_then_await() {
    let bytecode = compile_call(capability_call("Camera", "takePicture", vec![]));
    let (cap_id, method_id) = manifest_ids("Camera", "takePicture");
    let (lowered_cap, lowered_method, _) = call_cap_payload(&bytecode);
    assert_eq!(lowered_cap, cap_id, "Camera cap_id comes from the manifest");
    assert_eq!(
        lowered_method, method_id,
        "takePicture method_id comes from the manifest"
    );
    assert_await_follows_call_cap(&bytecode);
}

/// The sync hot path stays park-free (FLUX-070): `RouterNav.navigate` is
/// declared `fn`, so its `CALL_CAP` is **not** followed by `AWAIT`.
#[test]
fn sync_capability_method_lowers_call_cap_without_await() {
    let bytecode = compile_call(capability_call(
        "RouterNav",
        "navigate",
        vec![str_arg("settings")],
    ));
    let (cap_id, method_id) = manifest_ids("RouterNav", "navigate");
    let (lowered_cap, lowered_method, _) = call_cap_payload(&bytecode);
    assert_eq!(lowered_cap, cap_id);
    assert_eq!(lowered_method, method_id);
    assert!(
        !bytecode.contains(&raw::AWAIT),
        "a sync capability call must not emit AWAIT: {bytecode:?}"
    );
}

/// The other half of the FLUX-070 split: `Storage.setItem` (the in-memory dev
/// echo) stays sync while `Storage.getItem` resolves through the store —
/// both against the same capability id.
#[test]
fn storage_set_item_stays_sync_while_get_item_is_async() {
    let set_item = compile_call(capability_call(
        "Storage",
        "setItem",
        vec![str_arg("key"), str_arg("value")],
    ));
    assert!(
        !set_item.contains(&raw::AWAIT),
        "Storage.setItem is declared `fn` — no AWAIT: {set_item:?}"
    );
    let get_item = compile_call(capability_call("Storage", "getItem", vec![str_arg("key")]));
    assert_await_follows_call_cap(&get_item);
}

/// A user capability (FLUX-046, outside the manifest) keeps the v1
/// `CALL_CAP`-only shape: its sync/async binding is the app's contract, not
/// the IDL's, so the lowerer does not guess.
#[test]
fn user_capability_keeps_the_v1_call_cap_only_shape() {
    let bytecode = compile_call(capability_call("Auth", "login", vec![str_arg("u")]));
    assert!(
        bytecode.contains(&raw::CALL_CAP),
        "a user capability still lowers to CALL_CAP (derived ids): {bytecode:?}"
    );
    assert!(
        !bytecode.contains(&raw::AWAIT),
        "no manifest entry → no async guess (v1 shape preserved): {bytecode:?}"
    );
}

/// The compiled async call carries no captured signals beyond the scope —
/// pinned so a future lowering cannot silently start reading state signals.
#[test]
fn async_capability_call_captures_no_scope_signals() {
    let body = Block {
        params: vec![],
        items: vec![BlockItem::Expr(capability_call(
            "Camera",
            "takePicture",
            vec![],
        ))],
        span: span(),
    };
    let (_, captured) = compile_handler(
        &body,
        &count_scope(),
        &std::collections::HashSet::new(),
        &IrMetadata {
            field_indices: &std::collections::HashMap::new(),
            expr_types: &std::collections::HashMap::new(),
        },
        &mut std::collections::HashMap::new(),
        span(),
        &mut |_s| StringTable::new().intern(_s),
    )
    .unwrap_or_else(|e| unreachable!("capability call lowers: {}", e.message));
    assert!(
        captured.iter().all(|s| *s != SignalId::from(1u32)),
        "the capability call must not read the `count` scope signal: {captured:?}"
    );
}
