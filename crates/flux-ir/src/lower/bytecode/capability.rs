//! Capability and constructor call lowering: `CALL_CAP` id resolution through
//! [`flux_types::CAPABILITY_IDL`] (spec §24), ADT value construction with
//! variant tags (audit C5), and the built-in list-method dispatch hook.

use flux_parser::{Expr, ExprKind};
use flux_syntax::Span;
use flux_syntax::opcode::raw;
use flux_types::CapabilityIdl;

use super::emitter::Emitter;
use super::error::{HandlerCompileError, narrow_count, variant_tag};

/// Derives a stable `cap_id` for a capability/method call from the capability
/// Resolves a capability name to its `CALL_CAP` `cap_id`.
///
/// The numeric id is taken from the canonical [`flux_types::CAPABILITY_IDL`]
/// table (spec §24 / Appendix E), which is the single source of truth shared by
/// the compiler, the dev-server Hello handshake, and the native registries.
/// This keeps the `cap_id` bytes on the wire in exact agreement with the
/// `(cap_id, method_id)` keys the host `CapabilityRegistry` is built from — a
/// name hash would silently diverge from those small sequential ids and make
/// every `CALL_CAP` fault with `TYPE_MISMATCH`.
///
/// Names outside the MLP manifest are USER capabilities (FLUX-046): their id is
/// the shared `derive_capability_id` derivation — FNV-1a masked into the
/// reserved `[USER_CAP_BASE, USER_CAP_BASE + 0x1000)` band — so the server and
/// both native hosts agree on the exact bytes by deriving them from the same
/// name (AGENTS.md §3.4). The former blake3 fallback produced ids no host could
/// precompute, so a user module could never register to receive the call.
#[must_use]
pub(crate) fn cap_id_for(name: &str) -> u32 {
    if let Some(id) = CapabilityIdl::id_for(name) {
        return id;
    }
    flux_types::capabilities::derive_capability_id(name)
}

/// Resolves a capability `(name, method)` pair to its `CALL_CAP` `method_id`.
///
/// Mirrors [`cap_id_for`]: the numeric id comes from
/// [`flux_types::CAPABILITY_IDL`]; a user capability (outside the manifest)
/// derives it with `derive_method_id` into the same reserved band.
#[must_use]
pub(crate) fn cap_method_id_for(cap: &str, method: &str) -> u16 {
    if let Some(id) = CapabilityIdl::method_id_for(cap, method) {
        return id;
    }
    flux_types::capabilities::derive_method_id(method)
}

/// The built-in list methods exposed on a list signal in handler bodies
/// (FLUX-072). Each maps to a list opcode; `append`/`insert`/`remove`/`clear`
/// mutate the signal in place (read → op → write back).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListMethod {
    /// `list.append(item)` — push to the end.
    Append,
    /// `list.insert(at, item)` — insert at the given index.
    Insert,
    /// `list.remove(item)` — remove the first element equal to `item`.
    Remove,
    /// `list.removeAt(idx)` — remove the element at `idx`.
    RemoveAt,
    /// `list.clear()` — drop every element.
    Clear,
    /// `list.isEmpty` — `true` when the list has no elements.
    IsEmpty,
    /// `list.length` — number of elements.
    Length,
}

impl ListMethod {
    /// Resolves a method name to its [`ListMethod`], or `None` for any other
    /// (capability) method.
    #[must_use]
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "append" => Some(Self::Append),
            "insert" => Some(Self::Insert),
            "remove" => Some(Self::Remove),
            "removeAt" => Some(Self::RemoveAt),
            "clear" => Some(Self::Clear),
            "isEmpty" => Some(Self::IsEmpty),
            "length" => Some(Self::Length),
            _ => None,
        }
    }
}

/// Reports whether `expr` is a capability call whose manifest method is
/// declared `async fn` (FLUX-070). Its lowering already ends with the tail
/// `AWAIT result_reg, result_reg` (ADR-0045 §3), so an explicit `await` over
/// it must collapse instead of emitting a second `AWAIT` — the register would
/// then hold the resolved value, not a cell id.
pub(super) fn is_idl_async_capability_call(expr: &Expr) -> bool {
    let ExprKind::Call { callee, .. } = &expr.kind else {
        return false;
    };
    let ExprKind::Field { base, field } = &callee.kind else {
        return false;
    };
    let ExprKind::Ident(base_ident) = &base.kind else {
        return false;
    };
    CapabilityIdl::method_is_async(&base_ident.name, &field.name) == Some(true)
}

impl Emitter<'_> {
    pub(super) fn compile_call(&mut self, expr: &Expr) -> Result<u8, HandlerCompileError> {
        let (callee, args) = match &expr.kind {
            ExprKind::Call { callee, args, .. } => (callee, args),
            _ => {
                return Err(HandlerCompileError::new(
                    "compile_call requires a Call expression".to_owned(),
                    expr.span,
                ));
            }
        };

        // Compile the explicit positional/named arguments into registers.
        let mut arg_regs = Vec::with_capacity(args.len());
        for arg in args {
            match arg {
                flux_parser::Arg::Positional(e) => arg_regs.push(self.compile_value(e)?),
                flux_parser::Arg::Named { value, .. } => arg_regs.push(self.compile_value(value)?),
                _ => {
                    // `#[non_exhaustive] Arg` gained a variant this build does
                    // not yet pattern-match. Lower it to a Null placeholder
                    // register rather than ICE — consistent with the handler
                    // literal path's `Value::Null` fallback (FLUX-014).
                    let r = self.alloc_reg()?;
                    self.code.push(raw::LOAD_NULL);
                    self.code.push(r);
                    arg_regs.push(r)
                }
            }
        }

        match &callee.kind {
            ExprKind::Field { base, field } => {
                // `base.method(args)` where `base` is a list signal and
                // `method` is a built-in list operation: compile directly to
                // the corresponding list opcode, reading the signal, applying
                // the mutation, and writing it back (FLUX-072).
                if let ExprKind::Ident(base_ident) = &base.kind {
                    if let Some(list_op) = ListMethod::from_name(&field.name) {
                        return self.compile_list_method(
                            &base_ident.name,
                            list_op,
                            &arg_regs,
                            expr.span,
                        );
                    }
                }
                let cap = match &base.kind {
                    ExprKind::Ident(ident) => ident.name.clone(),
                    _ => {
                        return Err(HandlerCompileError::new(
                            "capability method calls must have an identifier receiver".to_owned(),
                            base.span,
                        ));
                    }
                };
                self.emit_call_cap(&cap, &field.name, &arg_regs)
            }
            ExprKind::Ident(ident) => {
                if self.constructors.contains(&ident.name) {
                    // Value construction: build the record directly. Fields are
                    // keyed by their canonical `PropIdx` (FNV-1a of the field
                    // name, `prop_index_for_name`) so that a runtime-constructed
                    // record agrees with the static seed path and with the
                    // GET_FIELD read side — otherwise a record built inside a
                    // handler (e.g. `tasks.append(Task(label: x, done: y))`)
                    // would store fields at sequential indices and the reader
                    // would miss them (FLUX-072 #4).
                    //
                    // Field 0 carries the variant tag (audit C5): the VM's
                    // MATCH_TAG reads the tag from record field 0. +1 for the
                    // tag slot; reject a payload field whose PropIdx collides
                    // with 0.
                    let dst = self.alloc_reg()?;
                    // +1 for the leading variant-tag slot (audit C5).
                    let record_len = arg_regs.len().checked_add(1).ok_or_else(|| {
                        HandlerCompileError::new("call argument count overflowed usize", expr.span)
                    })?;
                    let record_count = narrow_count(record_len, "call argument", expr.span)?;
                    self.emit_alloc_record(dst, record_count);
                    let tag_reg = self.alloc_reg()?;
                    self.emit_load_int_const(tag_reg, variant_tag(&ident.name) as i64);
                    self.emit_set_field(dst, 0, tag_reg);
                    let mut positional: u16 = 1;
                    for (arg, reg) in args.iter().zip(arg_regs.iter()) {
                        let idx: u16 = match arg {
                            flux_parser::Arg::Named { name, .. } => {
                                let idx = self.intern_prop_index(&name.name)?;
                                if idx == 0 {
                                    return Err(HandlerCompileError::new(
                                        "record field hashes to the reserved tag slot 0 — \
                                         rename the field (audit C5)"
                                            .to_owned(),
                                        expr.span,
                                    ));
                                }
                                idx
                            }
                            _ => {
                                // Positional payload args start at slot 1:
                                // slot 0 holds the MATCH_TAG discriminator
                                // (audit C5). Starting at 0 let the first
                                // positional arg's SET_FIELD upsert over the
                                // tag, so the variant could never be matched.
                                let p = positional;
                                positional = positional.saturating_add(1);
                                p
                            }
                        };
                        self.emit_set_field(dst, idx, *reg);
                    }
                    Ok(dst)
                } else {
                    self.emit_call_cap(&ident.name, &ident.name, &arg_regs)
                }
            }
            other => Err(HandlerCompileError::new(
                format!("unsupported call callee in handler: {other:?}"),
                callee.span,
            )),
        }
    }

    /// Emits `CALL_CAP result_reg, cap_id, method_id, args_reg`, where
    /// `args_reg` holds an `ALLOC_RECORD` of the supplied argument registers.
    pub(super) fn emit_call_cap(
        &mut self,
        cap: &str,
        method: &str,
        arg_regs: &[u8],
    ) -> Result<u8, HandlerCompileError> {
        let args_reg = self.alloc_reg()?;
        let arg_count = narrow_count(arg_regs.len(), "call argument", Span::new(0, 0, 0))?;
        self.emit_alloc_record(args_reg, arg_count);
        for (idx, reg) in arg_regs.iter().enumerate() {
            // `idx < arg_regs.len() <= u16::MAX`, so narrowing is infallible.
            let field_idx = u16::try_from(idx)
                .expect("idx < arg_count <= u16::MAX, so narrowing is infallible");
            self.emit_set_field(args_reg, field_idx, *reg);
        }
        let result = self.alloc_reg()?;
        // CALL_CAP result_reg(u8), cap_id(u32), method_id(u16), args_reg(u8)
        self.code.push(raw::CALL_CAP);
        self.code.push(result);
        self.code.extend_from_slice(&cap_id_for(cap).to_le_bytes());
        self.code
            .extend_from_slice(&cap_method_id_for(cap, method).to_le_bytes());
        self.code.push(args_reg);
        // FLUX-070 / ADR-0045 §3 ("Lowering decides sync-vs-async from the
        // capability IDL"): an `async fn` method's result cell resolves after
        // the call returns, so the call is followed by
        // `AWAIT result_reg, result_reg` — the cell id in `result_reg` is the
        // future. A `Pending` cell parks the handler; a `Ready` cell continues
        // on the next re-entry (§4); a sync `fn` emits no `AWAIT` at all, so
        // the hot synchronous path stays park-free. User capabilities (outside
        // the manifest) keep the v1 `CALL_CAP`-only shape: their binding is the
        // app's contract, not the IDL's.
        if CapabilityIdl::method_is_async(cap, method) == Some(true) {
            self.code.push(raw::AWAIT);
            self.code.push(result);
            self.code.push(result);
        }
        Ok(result)
    }
}
