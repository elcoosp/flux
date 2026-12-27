//! Argument-value lowering for the lowering module (FLUX-088 split):
//! [`Lowerer::lower_value`] (literals, handler lambdas compiled to
//! [`ClosureIR`] bytecode, list/record literals incl. the record-constructor
//! call form, FLUX-072) and [`Lowerer::lower_str`] (interpolation-shaped
//! string interning).

use flux_syntax::{ComponentId, Value};

use super::LoweringError;
use crate::closure::ClosureIR;
use crate::lower::Lowerer;
use crate::lower::bytecode::{HandlerCtx, IrMetadata, compile_handler_with_params, variant_tag};

impl Lowerer<'_> {
    /// Lowers an argument value; handler lambdas become [`Value::HandlerRef`]
    /// with a compiled [`ClosureIR`] registered in the arena. Literal values
    /// are stored directly; dynamic expressions (identifiers, calls, records)
    /// are stored as `Null` placeholders because their runtime evaluation is
    /// driven by the codegen layer from the AST (spec FR-011 renders props from
    /// source, not from the lowered literal).
    pub(super) fn lower_value(
        &mut self,
        expr: &flux_parser::Expr,
        owner: ComponentId,
        handlers: &mut Vec<flux_syntax::HandlerId>,
    ) -> Result<Value, LoweringError> {
        match &expr.kind {
            flux_parser::ExprKind::Int(i) => Ok(Value::Int(*i)),
            flux_parser::ExprKind::Float(f) => Ok(Value::Float(*f)),
            flux_parser::ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            flux_parser::ExprKind::Str(parts) => self.lower_str(parts, owner, handlers),
            flux_parser::ExprKind::Null => Ok(Value::Null),
            flux_parser::ExprKind::Lambda { params, body } => {
                let handler = self.next_handler();
                let mut intern = |s: &str| self.builder.intern_string(s);
                // A `Lambda`'s params are `Param`s; the handler compiler binds
                // `Pattern`s, so project to identifiers (MLP handlers take at
                // most one payload param).
                let pattern_params: Vec<flux_parser::Pattern> = params
                    .iter()
                    .map(|p| flux_parser::Pattern::Ident(p.name.clone()))
                    .collect();
                let (bytecode, captured) = compile_handler_with_params(
                    body,
                    &pattern_params,
                    &self.signal_scope,
                    &self.record_ctors,
                    HandlerCtx {
                        metadata: &IrMetadata {
                            field_indices: &self.typed.field_indices,
                            expr_types: &self.typed.types,
                        },
                        prop_indices: &mut self.prop_indices,
                        span: expr.span,
                        str_interner: &mut intern,
                    },
                )?;
                let closure = ClosureIR::new(handler, bytecode, captured, expr.span);
                self.closures.insert(handler, closure);
                handlers.push(handler);
                Ok(Value::HandlerRef(handler))
            }
            flux_parser::ExprKind::List(items) => {
                // A list literal seeds a real `Value::List` so `state`/`derived`
                // signals holding collections (e.g. `state tasks: List[Task] = […]`)
                // materialise as a list, not `null`. Lowering each element
                // recursively handles nested records/strings (FLUX-072 #1).
                let mut lowered: Vec<Value> = Vec::with_capacity(items.len());
                for item in items {
                    lowered.push(self.lower_value(item, owner, handlers)?);
                }
                Ok(Value::List(lowered))
            }
            flux_parser::ExprKind::Record { name, fields } => {
                // A record literal (`Task(label: "x", done: false)`) lowers to a
                // `Value::Record` keyed by stable field `PropIdx`s (Appendix C).
                // Field 0 carries the variant tag so `match` over a seeded
                // record agrees with handler construction (audit C5).
                let mut lowered: Vec<(flux_syntax::PropIdx, Value)> =
                    Vec::with_capacity(fields.len() + 1);
                lowered.push((
                    flux_syntax::PropIdx::from(0u16),
                    Value::Int(i64::from(variant_tag(name.name.as_str()))),
                ));
                for (fname, fexpr) in fields {
                    let idx = self.intern_prop_index(&fname.name)?;
                    lowered.push((idx, self.lower_value(fexpr, owner, handlers)?));
                }
                Ok(Value::Record(lowered))
            }
            flux_parser::ExprKind::Call {
                callee,
                args,
                trailing: _,
            } => {
                // A record-constructor call (`Task(label: "x", done: false)`) is a
                // value literal, not a component call: when its callee names a
                // record type it lowers to a `Value::Record` so `state`/`derived`
                // signals holding records (and lists of records) materialise as
                // real values instead of `null` (FLUX-072 #1). Component calls are
                // UI nodes and are never lowered as `state_seed` literals, so the
                // `record_ctors` guard keeps them out of this path.
                if let flux_parser::ExprKind::Ident(ident) = &callee.kind {
                    if self.record_ctors.contains(&ident.name) {
                        let mut lowered: Vec<(flux_syntax::PropIdx, Value)> =
                            Vec::with_capacity(args.len());
                        let mut next_positional: u16 = 0;
                        for arg in args {
                            let (idx, value) = match arg {
                                flux_parser::Arg::Named { name, value } => (
                                    self.intern_prop_index(&name.name)?,
                                    self.lower_value(value, owner, handlers)?,
                                ),
                                flux_parser::Arg::Positional(e) => {
                                    let idx = flux_syntax::PropIdx::from(next_positional);
                                    next_positional = next_positional.saturating_add(1);
                                    (idx, self.lower_value(e, owner, handlers)?)
                                }
                                _ => continue,
                            };
                            lowered.push((idx, value));
                        }
                        return Ok(Value::Record(lowered));
                    }
                }
                // Non-record calls (component calls, capability invokes, …) cannot
                // be serialised as a static literal for the MLP wire path.
                Ok(Value::Null)
            }
            // Any other `ExprKind` (incl. future non-exhaustive variants) cannot be
            // serialised as a static literal for the MLP wire path. The codegen
            // layer recovers the real expression from the AST, so a `Null`
            // placeholder here keeps lowering total without inventing a value.
            _ => Ok(Value::Null),
        }
    }

    /// Lowers a string literal, interning its text (after simple interpolation
    /// concatenation — interpolations are resolved at runtime, so we structure
    /// the literal text only).
    fn lower_str(
        &mut self,
        parts: &[flux_parser::StrPart],
        _owner: ComponentId,
        _handlers: &mut Vec<flux_syntax::HandlerId>,
    ) -> Result<Value, LoweringError> {
        let mut text = String::new();
        for part in parts {
            match part {
                flux_parser::StrPart::Text(t) => text.push_str(t),
                // Interpolations are rendered as their source span placeholder
                // for the MLP; the runtime re-evaluates them. We keep the text
                // shape faithful by leaving the expression untouched.
                flux_parser::StrPart::Interp(_) => text.push_str("{…}"),
                _ => text.push_str("{…}"),
            }
        }
        Ok(self.intern_str(&text))
    }
}
