//! Handler bytecode compiler (FLUX-018 §4, Appendix E).
//!
//! Compiles a handler body — a [`flux_parser::Block`] of `state` mutations and
//! arithmetic — into register-based bytecode consumed by the host
//! [`flux_syntax::opcode`] VM. Signals are captured by reference (ADR-0014), so
//! the output is `(bytecode, captured_signal_ids)`.
//!
//! Supported MLP forms:
//! - `state = state + 1` — read a signal, add a constant, write it back.
//! - `state = expr` — assign an arithmetic/boolean expression of signals and
//!   literals.
//! - Bare integer / signal expressions (evaluated, result discarded unless it
//!   is a write, matching SolidJS-style fire-and-forget handlers).
//!
//! Registers follow Appendix E: r0 is the entry payload (unused by handlers
//! here), r15 is the gas register (managed by the VM). We allocate working
//! registers r1… in emission order.
//!
//! Module map (FLUX-088 split; behaviour byte-identical to the pre-split
//! monolith):
//! - [`context`] — `HandlerCtx` / `IrMetadata` bundles, interner + scope
//!   aliases, the closure hash.
//! - [`signals`] — the `signal_deps` fallback walk.
//! - [`error`] — `HandlerCompileError`, `narrow_count`, `variant_tag`.
//! - [`emitter`] — emitter state: registers, watermarks, construction.
//! - [`list`] / [`assign`] / [`stmt`] / [`literal`] / [`match_arms`] /
//!   [`control`] / [`value`] / [`capability`] — per-opcode-family `impl`
//!   blocks on [`emitter::Emitter`].
//! - [`tests`] — unit tests (run through the real `flux-vm-ref` VM).

use std::collections::HashSet;

use flux_parser::{Block, BlockItem, Expr};
use flux_syntax::{PropIdx, SignalId, Span};

use self::context::{SignalScope, StringInterner};
use self::emitter::Emitter;
use self::error::narrow_count;

mod assign;
mod capability;
mod context;
mod control;
mod emitter;
mod error;
mod list;
mod literal;
mod match_arms;
mod signals;
mod stmt;
#[cfg(test)]
mod tests;
mod value;

pub use context::HandlerCtx;
pub(crate) use context::IrMetadata;
pub(crate) use context::hash_closure_placeholder;
pub use error::HandlerCompileError;
pub(crate) use error::variant_tag;
pub(crate) use signals::collect_read_signals;

/// Compiles `body` to `(bytecode, captured_signals)`.
///
/// # Errors
///
/// Returns [`HandlerCompileError`] when the body uses a form the MLP compiler
/// does not yet support (e.g. a non-signal target, a call expression, or a
/// string interpolation), carrying the offending [`Span`].
///
/// # Examples
///
/// ```rust,no_run
/// use flux_ir::lower::compile_handler;
///
/// // Handler bodies compile to `(bytecode, captured_signal_ids)` pairs; the
/// // full body-shape fixtures run on the real VM in `crates/flux-ir/tests/`.
/// let _ = compile_handler;
/// ```
pub fn compile_handler(
    body: &Block,
    scope: &SignalScope,
    constructors: &HashSet<String>,
    metadata: &IrMetadata<'_>,
    prop_indices: &mut std::collections::HashMap<u16, String>,
    span: Span,
    str_interner: StringInterner<'_>,
) -> Result<(Vec<u8>, Vec<SignalId>), HandlerCompileError> {
    compile_handler_with_params(
        body,
        &body.params,
        scope,
        constructors,
        HandlerCtx {
            metadata,
            prop_indices,
            span,
            str_interner,
        },
    )
}

/// Like [`compile_handler`] but takes the handler's parameter list explicitly so
/// callers that already have it (e.g. `lower_value` for a `Lambda` AST node)
/// need not re-read `body.params`. The first parameter is bound to `r0` (the
/// host-supplied event payload) so bodies can read typed/event values.
pub fn compile_handler_with_params(
    body: &Block,
    params: &[flux_parser::Pattern],
    scope: &SignalScope,
    constructors: &HashSet<String>,
    ctx: HandlerCtx<'_>,
) -> Result<(Vec<u8>, Vec<SignalId>), HandlerCompileError> {
    let HandlerCtx {
        metadata,
        prop_indices,
        span,
        str_interner,
    } = ctx;
    let mut emitter = Emitter::new(prop_indices, scope, constructors, metadata, str_interner);
    // A handler's first declared parameter is the event payload, delivered by
    // the host as `r0` (Appendix E: r0 is the entry payload; both native
    // `TextInput`/`Button` adapters dispatch `FluxEvent(payload)` into r0). Bind
    // it so a body like `onChangeText: |text| { name = text }` reads the typed
    // value. Extra params beyond the first are not part of the MLP envelope.
    if let Some(flux_parser::Pattern::Ident(ident)) = params.first() {
        emitter.bind_payload(ident.name.clone());
    }
    for item in &body.items {
        emitter.push_watermark();
        match item {
            BlockItem::State(decl) => {
                // `state x = e` is an initialiser, not a mutation; treat as a
                // no-op assignment to a fresh slot is not meaningful in a
                // handler, so we lower it like an assignment to the name.
                emitter.compile_assignment(&decl.name.name, &decl.init)?;
            }
            BlockItem::Expr(expr) => {
                // Propagate compilation failures loudly instead of silently
                // emitting a no-op. The MLP bytecode envelope supports signal
                // reads/writes, arithmetic over literals and signals, and the
                // control-flow forms (if/when/match) compiled below; any other
                // form (capability calls, constructor calls, string assignment)
                // is genuinely unsupported and must surface as an error so the
                // dev server and the runtime can report it (FLUX-014 P3 addendum).
                emitter.compile_expr_stmt(expr)?;
            }
            _ => {
                return Err(HandlerCompileError::new(
                    "unsupported statement in handler body".to_owned(),
                    span,
                ));
            }
        }
        emitter.pop_watermark();
    }
    emitter.finish()
}

/// Result of compiling a node's prop expressions into a thunk (ADR-0027 T14):
/// `(bytecode, captured_signal_ids, prop_layout)`. See [`compile_prop_thunk`].
pub(crate) type PropThunk = Result<(Vec<u8>, Vec<SignalId>, Vec<u16>), HandlerCompileError>;

/// Compiles a node's prop expressions into a prop thunk (ADR-0027 T14).
///
/// The thunk allocates an `ALLOC_RECORD` of `props.len()` fields into `r1`,
/// fills each field `i` (in `props` order) with the value of prop `i`, and
/// `HALT`s — so `r1` holds the record of prop values at exit (the thunk
/// contract). `prop_layout` maps record-field position → prop index in the
/// same order.
///
/// The returned `captured` signal ids are exactly the `READ_SIGNAL` operands
/// the thunk emits — the single source of truth for the node's `signal_deps`
/// (T13). The caller must attach the same `captured` set as `signal_deps`.
///
/// # Errors
///
/// Returns [`HandlerCompileError`] when a prop value uses a form the MLP
/// bytecode envelope cannot express (e.g. a capability call, a string
/// assignment). Callers fall back to emitting `signal_deps` from a plain walk
/// and shipping no thunk in that case.
///
/// # Examples
///
/// ```rust,no_run
/// // The thunk shape is exercised in the crate's integration tests
/// // (`crates/flux-ir/tests/lower.rs`): a node with props `text`, `width`
/// // compiles to a closure whose bytecode leaves an `ALLOC_RECORD` of prop
/// // values in register `r1` at `HALT`.
/// let _ = 0u32;
/// ```
pub(crate) fn compile_prop_thunk(
    props: &[(PropIdx, &Expr)],
    metadata: &IrMetadata<'_>,
    scope: &SignalScope,
    str_interner: StringInterner<'_>,
) -> PropThunk {
    // Scaffold: the thunk path did not previously carry a `prop_indices`
    // registry; a fresh local preserves the old behavior (no collision check
    // for thunks). `Lowerer`-driven handler compilation goes through
    // `compile_handler_with_params`, which shares the registry, so
    // collisions in handler reads/writes/records are caught. A follow-up can
    // thread the real map here too.
    let mut local_prop_indices = std::collections::HashMap::new();
    let mut emitter = Emitter::for_thunk(&mut local_prop_indices, scope, metadata, str_interner);
    let count = narrow_count(props.len(), "prop thunk field", Span::new(0, 0, 0))?;
    emitter.emit_alloc_record(1, count);
    let mut layout = Vec::with_capacity(props.len());
    for (position, (prop_idx, expr)) in props.iter().enumerate() {
        let value_reg = emitter.compile_value(expr)?;
        // `position < props.len() <= u16::MAX`, so this cast is provably safe.
        let field_idx = u16::try_from(position).map_err(|_| {
            HandlerCompileError::new(
                format!("prop thunk field position {position} exceeds the u16 operand limit"),
                Span::new(0, 0, 0),
            )
        })?;
        emitter.emit_set_field(1, field_idx, value_reg);
        layout.push(*prop_idx);
    }
    let (code, captured) = emitter.finish()?;
    Ok((code, captured, layout))
}
