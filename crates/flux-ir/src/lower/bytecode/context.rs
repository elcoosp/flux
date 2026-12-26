//! Compilation-context types: the string-interner / signal-scope aliases,
//! the [`HandlerCtx`] parameter bundle, the checker-metadata bundle
//! ([`IrMetadata`], T-103), and the content-addressed closure hash.

use flux_syntax::{SignalId, Span, StringId, TypeKind};

/// A string interner callback: maps a literal's concatenated text to its
/// content-addressed [`StringId`]. The emitter stays decoupled from the arena
/// owner by taking this rather than a concrete `StringTable` borrow.
pub(super) type StringInterner<'a> = &'a mut dyn FnMut(&str) -> StringId;

/// A signal name paired with its assigned [`SignalId`].
pub(super) type SignalScope = Vec<(String, SignalId)>;

/// Environment parameters for [`compile_handler_with_params`].
///
/// Groups the metadata, registry, span, and string-interner that every handler
/// compilation needs into a single struct so the function stays within the
/// four-parameter limit required by the project style guide.
pub struct HandlerCtx<'a> {
    /// Type-checker and field-index metadata.
    pub metadata: &'a IrMetadata<'a>,
    /// Shared prop-name → index registry for collision detection (audit P2.9).
    pub prop_indices: &'a mut std::collections::HashMap<u16, String>,
    /// Source span of the handler (for error reporting).
    pub span: Span,
    /// String interner callback.
    pub str_interner: StringInterner<'a>,
}

// Manual `Debug`: `str_interner` is a `dyn FnMut` trait object and cannot be
// derived; it is omitted (it carries no inspectable state worth printing).
impl std::fmt::Debug for HandlerCtx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HandlerCtx")
            .field("metadata", self.metadata)
            .field("prop_indices", &*self.prop_indices)
            .field("span", &self.span)
            .finish_non_exhaustive()
    }
}

/// Bundles the two node-keyed lookup tables the emitter needs from the typed AST
/// (T-103): resolved field positions (FLUX-072) and inferred expression types.
/// Grouping them avoids exceeding CLI's parameter-count ceiling and keeps the
/// lowering→emitter hand-off in one opaque bundle.
#[derive(Clone, Copy, Debug)]
pub struct IrMetadata<'a> {
    /// Resolved field positions for `base.field` expressions, keyed by the
    /// expression's [`NodeId`].
    pub field_indices: &'a std::collections::HashMap<flux_syntax::NodeId, u16>,
    /// Inferred types from the type checker (T-103), keyed by `NodeId` as
    /// derived by [`expr_node_id`]. Drives typed opcode selection in
    /// [`Emitter::compile_binary`].
    pub expr_types: &'a std::collections::HashMap<flux_syntax::NodeId, TypeKind>,
}

/// Content-addressed hash of a thunk/handler closure body, used for
/// `ClosureRef` interning. This must stay byte-identical to
/// `flux_ir_serde::hash_closure` (same blake3 input framing, including the two
/// length prefixes) so a thunk hashed here matches the `HandlerDef` the frame
/// writer emits for the same bytecode — that hash is how the host pairs a
/// node's `prop_thunk` with the bytecode in the frame's shared blob. It is
/// duplicated rather than imported to avoid a `flux-ir` → `flux-ir-serde`
/// dependency cycle; `crates/flux-ir/tests/lower.rs` pins the two together.
#[must_use]
pub(crate) fn hash_closure_placeholder(bytecode: &[u8], captured: &[flux_syntax::SignalId]) -> u64 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&(bytecode.len() as u32).to_le_bytes());
    hasher.update(bytecode);
    hasher.update(&(captured.len() as u32).to_le_bytes());
    for id in captured {
        hasher.update(&id.to_le_bytes());
    }
    let mut digest = [0_u8; 8];
    digest.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
    u64::from_le_bytes(digest)
}
