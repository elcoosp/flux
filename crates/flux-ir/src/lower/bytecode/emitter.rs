//! Bytecode emitter state: the register allocator, watermarks, and the
//! construction paths shared by every compile stage.
//!
//! This is the core of the [`super::Emitter`] split (FLUX-088): sibling modules
//! hold the `impl` blocks for their own opcode families (`list`, `assign`,
//! `stmt`, `literal`, `match_arms`, `control`, `value`, `capability`) while the
//! allocation and lifecycle primitives live here.

use std::collections::HashSet;

use flux_syntax::opcode::raw;
use flux_syntax::{SignalId, Span};

use crate::lower::prop_index_for_name;

use super::context::{IrMetadata, SignalScope, StringInterner};
use super::error::HandlerCompileError;
use super::signals::empty_constructors;

/// Bytecode emitter: walks expressions, appends raw opcode bytes, and records
/// captured signal IDs.
pub(super) struct Emitter<'a> {
    pub(super) scope: &'a SignalScope,
    /// Names of every in-scope ADT value constructor. Used to decide whether a
    /// `Name(args)` call lowers to a value record or a capability invocation.
    pub(super) constructors: &'a HashSet<String>,
    /// IrMetadata: bundles field_indices (FLUX-072) and expr_types (T-103).
    pub(super) metadata: &'a IrMetadata<'a>,
    /// Shared prop-name → PropIdx registry owned by the enclosing `Lowerer`.
    ///
    /// Audit fix (theme #2 / audit P2.9): every `prop_index_for_name` call
    /// inside handler bytecode (`GET_FIELD`, `SET_FIELD`, record construction,
    /// optional-field reads) now goes through a shared registry so two
    /// distinct field names that collide on the same 16-bit FNV slot surface
    /// as a `HandlerCompileError` instead of silently aliasing each other —
    /// the same protection `Lowerer::intern_prop_index` already provides for
    /// node props.
    pub(super) prop_indices: &'a mut std::collections::HashMap<u16, String>,
    /// Locally-bound `let` names → register. Checked before the signal scope so
    /// `let x = …; … x …` reads the binding rather than a (non-existent) signal.
    pub(super) locals: std::collections::HashMap<String, u8>,
    pub(super) code: Vec<u8>,
    pub(super) captured: Vec<SignalId>,
    pub(super) reg: u8,
    /// Statement-scope watermark: registers at or above the watermark are
    /// scratch for the current statement and are reclaimed when it ends.
    /// Signal cells / records / props persist outside registers, so nothing
    /// live crosses a statement boundary (audit C1 step 2).
    pub(super) watermark: u8,
    /// Span of the expression currently being compiled, for register-exhaustion
    /// diagnostics. Updated at the top of `compile_value`/`compile_call`.
    pub(super) current_span: Span,
    /// Interns a string literal, returning its content-addressed [`StringId`].
    /// The type is a `dyn FnMut` so the emitter stays decoupled from the arena
    /// owner; callers supply `|s| self.intern_str(s).as_str_id()` (the
    /// [`Value::Str`] carries the same `StringId` the host resolves).
    pub(super) str_interner: StringInterner<'a>,
}

impl<'a> Emitter<'a> {
    /// Interns a prop/field name → u16 PropIdx, erroring on FNV-1a slot
    /// collisions. Mirrors `Lowerer::intern_prop_index` but lives on the
    /// handler compiler: the map is shared (`&mut HashMap<u16, String>`) so
    /// names interned here collide-check against names interned by the
    /// enclosing `Lowerer` and vice versa (audit P2.9 / theme #2).
    pub(super) fn intern_prop_index(&mut self, name: &str) -> Result<u16, HandlerCompileError> {
        let idx = prop_index_for_name(name);
        let key = idx;
        if let Some(existing) = self.prop_indices.get(&key) {
            if existing != name {
                return Err(HandlerCompileError::new(
                    format!(
                        "prop name collision on FNV slot {key:#06x}: '{existing}' vs '{name}' \
                         — extend PropIdx or rename (audit P2.9)"
                    ),
                    self.current_span,
                ));
            }
        } else {
            self.prop_indices.insert(key, name.to_owned());
        }
        Ok(key)
    }
    pub(super) fn new(
        prop_indices: &'a mut std::collections::HashMap<u16, String>,
        scope: &'a SignalScope,
        constructors: &'a HashSet<String>,
        metadata: &'a IrMetadata<'a>,
        str_interner: StringInterner<'a>,
    ) -> Self {
        Self {
            scope,
            constructors,
            metadata,
            locals: std::collections::HashMap::new(),
            code: Vec::new(),
            captured: Vec::new(),
            // r0 = payload, r15 = gas; start allocating at r1.
            reg: 1,
            watermark: 0,
            current_span: Span::new(0, 0, 0),
            str_interner,
            prop_indices,
        }
    }

    /// Binds the handler's first parameter name to `r0`, the register the host
    /// loads the event payload into before dispatching (Appendix E §E.3). After
    /// this, an `Ident` reference to that name reads the payload directly.
    pub(super) fn bind_payload(&mut self, name: String) {
        self.locals.insert(name, 0);
    }

    /// Creates an emitter for a prop thunk (ADR-0027 T14).
    ///
    /// A thunk's `r1` holds the `ALLOC_RECORD` of prop values at `HALT`, so
    /// value registers must not clobber `r1`. We therefore allocate working
    /// registers from `r2` upward and emit the record into `r1` explicitly via
    /// [`emit_alloc_record`]. Prop thunks never emit capability calls, so they
    /// receive an empty constructor set and no locals.
    pub(super) fn for_thunk(
        prop_indices: &'a mut std::collections::HashMap<u16, String>,
        scope: &'a SignalScope,
        metadata: &'a IrMetadata<'a>,
        str_interner: StringInterner<'a>,
    ) -> Self {
        Self {
            scope,
            constructors: empty_constructors(),
            metadata,
            locals: std::collections::HashMap::new(),
            code: Vec::new(),
            captured: Vec::new(),
            reg: 2,
            watermark: 0,
            current_span: Span::new(0, 0, 0),
            str_interner,
            prop_indices,
        }
    }

    pub(super) fn finish(self) -> Result<(Vec<u8>, Vec<SignalId>), HandlerCompileError> {
        let mut code = self.code;
        code.push(raw::HALT);
        Ok((code, self.captured))
    }

    /// Allocates the next scratch register. Handlers have 15 registers (r0..r14);
    /// exhausting them is a compile error, never a silent alias of a live
    /// register (audit C1 — a saturating allocator made `count = count + 1`
    /// miscompile whenever a handler needed too many temporaries).
    pub(super) fn alloc_reg(&mut self) -> Result<u8, HandlerCompileError> {
        if self.reg > 14 {
            return Err(HandlerCompileError::new(
                "handler uses more than 15 registers — simplify the expression \
                 (register pressure limit, audit C1)"
                    .to_owned(),
                self.current_span,
            ));
        }
        let r = self.reg;
        self.reg += 1;
        Ok(r)
    }

    /// Statement-scope watermark: registers at or above the watermark are
    /// scratch for the current statement and are reclaimed when it ends.
    /// Signal cells / records / props persist outside registers, so nothing
    /// live crosses a statement boundary (audit C1 step 2).
    pub(super) fn push_watermark(&mut self) {
        self.watermark = self.reg;
    }
    pub(super) fn pop_watermark(&mut self) {
        self.reg = self.watermark;
    }
}
