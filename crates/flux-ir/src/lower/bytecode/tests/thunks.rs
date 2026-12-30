//! Prop-thunk and capability lowering tests: interpolated string thunks,
//! static string thunks, `CALL_CAP` manifest-id resolution and optional-chain
//! lowering.

use flux_parser::{Block, BlockItem, Expr, ExprKind, Ident};
use flux_syntax::opcode::raw;
use flux_syntax::{SignalId, StringTable, Value};
use flux_vm_ref::{InMemorySignals, VmError, run};

use super::helpers::{count_scope, ident, span};
use crate::lower::bytecode::{IrMetadata, compile_handler, compile_prop_thunk};

#[test]
fn interpolated_prop_thunk_evaluates_signal_into_the_string() -> Result<(), VmError> {
    // `Text("tapped {count} times")` where `count` is signal 1.
    let literal = Expr {
        kind: ExprKind::Str(vec![
            flux_parser::StrPart::Text("tapped ".to_owned()),
            flux_parser::StrPart::Interp(ident("count")),
            flux_parser::StrPart::Text(" times".to_owned()),
        ]),
        span: span(),
    };
    let prop_idx = flux_syntax::PropIdx::from(0u16);
    let mut table = StringTable::new();
    let (bytecode, deps, layout) = compile_prop_thunk(
        &[(prop_idx, &literal)],
        &IrMetadata {
            field_indices: &std::collections::HashMap::new(),
            expr_types: &std::collections::HashMap::new(),
        },
        &count_scope(),
        &mut |s| table.intern(s),
    )
    .expect("interpolated prop compiles to a thunk");

    assert_eq!(
        deps,
        vec![SignalId::from(1u32)],
        "the interpolation's signal read is the node's only dependency"
    );
    assert_eq!(layout, vec![prop_idx]);
    assert_eq!(
        bytecode.iter().filter(|&&b| b == raw::TO_STRING).count(),
        1,
        "one TO_STRING per interpolation in {bytecode:?}"
    );
    assert_eq!(
        bytecode.iter().filter(|&&b| b == raw::STR_CONCAT).count(),
        2,
        "two STR_CONCATs fold three parts in {bytecode:?}"
    );
    assert_eq!(
        bytecode.iter().filter(|&&b| b == raw::READ_SIGNAL).count(),
        1,
        "the interpolation reads `count` in {bytecode:?}"
    );

    // The thunk must actually run and leave a record in r1.
    let mut signals = InMemorySignals::from_signals([(SignalId::from(1u32), Value::Int(3))]);
    let out = run(&bytecode, &mut signals, &table, Value::Null)?;
    match &out.registers[1] {
        Value::Record(fields) => {
            assert_eq!(fields.len(), 1, "one prop field");
            assert!(
                matches!(fields[0].1, Value::Str(_)),
                "the interpolated prop materialises as a string, got {:?}",
                fields[0].1
            );
        }
        other => panic!("thunk must leave an ALLOC_RECORD in r1, got {other:?}"),
    }
    Ok(())
}

#[test]
fn static_string_prop_thunk_emits_no_to_string() {
    // A literal with no interpolation must keep its single LOAD_STR_CONST
    // shape: no TO_STRING, no STR_CONCAT, no signal dependency.
    let literal = Expr {
        kind: ExprKind::Str(vec![flux_parser::StrPart::Text("hello".to_owned())]),
        span: span(),
    };
    let mut table = StringTable::new();
    let (bytecode, deps, _) = compile_prop_thunk(
        &[(flux_syntax::PropIdx::from(0u16), &literal)],
        &IrMetadata {
            field_indices: &std::collections::HashMap::new(),
            expr_types: &std::collections::HashMap::new(),
        },
        &count_scope(),
        &mut |s| table.intern(s),
    )
    .expect("static prop compiles");
    assert!(deps.is_empty(), "a static literal reads no signal");
    assert!(
        !bytecode.contains(&raw::TO_STRING) && !bytecode.contains(&raw::STR_CONCAT),
        "static literal must stay a single LOAD_STR_CONST: {bytecode:?}"
    );
}

#[test]
fn capability_call_lowers_to_manifest_ids() {
    // Regression for the CALL_CAP id-contract split (compiler hashed names
    // to ids while the native registries key on the small sequential ids in
    // `CAPABILITY_IDL`). A handler calling `RouterNav.navigate("settings")` must
    // emit `CALL_CAP` with `cap_id = 3` and `method_id = 1` — the exact
    // `(cap_id, method_id)` the host `CapabilityRegistry` is built from — and
    // NOT a blake3-derived hash (which would be ~809260280 / ~3000 and fault
    // with `TYPE_MISMATCH` on device).
    let call = Expr {
        kind: ExprKind::Call {
            callee: Box::new(Expr {
                kind: ExprKind::Field {
                    base: Box::new(ident("RouterNav")),
                    field: Ident {
                        name: "navigate".to_owned(),
                        span: span(),
                    },
                },
                span: span(),
            }),
            args: vec![flux_parser::Arg::Positional(Expr {
                kind: ExprKind::Str(vec![flux_parser::StrPart::Text("settings".to_owned())]),
                span: span(),
            })],
            trailing: None,
        },
        span: span(),
    };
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
    .unwrap_or_else(|_| unreachable!("RouterNav.navigate lowers to CALL_CAP"));
    assert!(
        bytecode.contains(&raw::CALL_CAP),
        "RouterNav.navigate must lower to CALL_CAP: {bytecode:?}"
    );
    // CALL_CAP layout: opcode, result_reg(u8), cap_id(u32 LE), method_id(u16 LE), args_reg(u8).
    let pos = bytecode
        .iter()
        .position(|b| *b == raw::CALL_CAP)
        .expect("CALL_CAP opcode present");
    let cap_id = u32::from_le_bytes(bytecode[pos + 2..pos + 6].try_into().unwrap());
    let method_id = u16::from_le_bytes(bytecode[pos + 6..pos + 8].try_into().unwrap());
    assert_eq!(cap_id, 3, "Router cap_id must be 3 (CAPABILITY_IDL)");
    assert_eq!(
        method_id, 1,
        "RouterNav.navigate method_id must be 1 (CAPABILITY_IDL)"
    );
}

#[test]
fn opt_field_lowers_to_is_null_and_get_field() {
    // FLUX-053 / ADR-0051: `user?.name` inside a handler must lower to a
    // null-check (`IS_NULL`) guarding a `GET_FIELD` — the value-form
    // bytecode that was previously rejected as "unsupported handler
    // operand". We assert both opcodes are present in the emitted program.
    let scope = vec![
        ("user".to_owned(), SignalId::from(1u32)),
        ("count".to_owned(), SignalId::from(2u32)),
    ];
    let user = ident("user");
    let opt_field = Expr {
        kind: ExprKind::OptField {
            base: Box::new(user),
            field: Ident {
                name: "name".to_owned(),
                span: span(),
            },
        },
        span: span(),
    };
    // `let x = user?.name` — the binding forces `compile_value` down the
    // OptField arm.
    let body = Block {
        params: vec![],
        items: vec![BlockItem::Expr(Expr {
            kind: ExprKind::Let {
                pattern: flux_parser::LetPattern::Ident(Ident {
                    name: "x".to_owned(),
                    span: span(),
                }),
                value: Some(Box::new(opt_field)),
            },
            span: span(),
        })],
        span: span(),
    };
    let (bytecode, _) = compile_handler(
        &body,
        &scope,
        &std::collections::HashSet::new(),
        &IrMetadata {
            field_indices: &std::collections::HashMap::new(),
            expr_types: &std::collections::HashMap::new(),
        },
        &mut std::collections::HashMap::new(),
        span(),
        &mut |_s| StringTable::new().intern(_s),
    )
    .expect("OptField lowers to value-form bytecode");
    assert!(
        bytecode.contains(&raw::IS_NULL),
        "OptField must emit IS_NULL for the null short-circuit: {bytecode:?}"
    );
    assert!(
        bytecode.contains(&raw::GET_FIELD),
        "OptField must emit GET_FIELD for the present-base path: {bytecode:?}"
    );
}

#[test]
fn user_capability_call_lowers_to_user_band_ids() {
    // FLUX-046 (AGENTS.md §3.4): a user-declared capability (a name OUTSIDE the
    // frozen CAPABILITY_IDL manifest) must lower to the reserved user band via
    // `derive_capability_id` — FNV-1a masked into `[0x1000, 0x2000)` — so the
    // server and both native hosts agree on the exact `(cap_id, method_id)`
    // bytes by deriving them from the same names. The former blake3 fallback
    // produced ids no host could precompute, so a user module could never be
    // registered to receive the call.
    let call = Expr {
        kind: ExprKind::Call {
            callee: Box::new(Expr {
                kind: ExprKind::Field {
                    base: Box::new(ident("Notes")),
                    field: Ident {
                        name: "add".to_owned(),
                        span: span(),
                    },
                },
                span: span(),
            }),
            args: vec![flux_parser::Arg::Positional(Expr {
                kind: ExprKind::Str(vec![flux_parser::StrPart::Text("hi".to_owned())]),
                span: span(),
            })],
            trailing: None,
        },
        span: span(),
    };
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
    .unwrap_or_else(|e| panic!("Notes.add lowers to CALL_CAP: {e:?}"));
    assert!(
        bytecode.contains(&raw::CALL_CAP),
        "Notes.add must lower to CALL_CAP: {bytecode:?}"
    );
    let pos = bytecode
        .iter()
        .position(|b| *b == raw::CALL_CAP)
        .expect("CALL_CAP opcode present");
    let cap_id = u32::from_le_bytes(bytecode[pos + 2..pos + 6].try_into().unwrap());
    let method_id = u16::from_le_bytes(bytecode[pos + 6..pos + 8].try_into().unwrap());
    assert_eq!(
        cap_id,
        flux_types::capabilities::derive_capability_id("Notes"),
        "user capability cap_id must be the shared FNV derivation (user band)"
    );
    assert_eq!(
        method_id,
        flux_types::capabilities::derive_method_id("add"),
        "user capability method_id must be the shared FNV derivation (user band)"
    );
    assert!(
        cap_id >= flux_types::capabilities::USER_CAP_BASE,
        "user capability ids must never collide with the framework band (1..=15)"
    );
}
