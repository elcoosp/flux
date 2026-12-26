//! Handler compile errors and shared narrowing helpers: the
//! [`HandlerCompileError`] type (message + [`Span`]), the `u16` count
//! narrowing guard (audit H14 / ADR-0059 class), and the FNV-1a
//! [`variant_tag`] mapping for `MATCH_TAG`.

use flux_syntax::Span;

use crate::lower::error::LoweringError;

/// Compile error for handler bodies, with the offending span.
#[derive(Debug, Clone, PartialEq)]
pub struct HandlerCompileError {
    /// Human-readable cause.
    pub message: String,
    /// Source span of the offending construct.
    pub span: Span,
}

/// Narrows an emitter-side collection count to the `u16` field the MLP
/// bytecode envelope uses for `ALLOC_RECORD` / `ALLOC_LIST` / `SET_FIELD`
/// operands, erroring on overflow instead of silently truncating (audit H14 /
/// ADR-0059 class).
///
/// A record, list, or argument tuple wider than `u16::MAX` entries cannot be
/// represented in the emitted bytecode's `u16` count field; the previous
/// `as u16` cast wrapped the count and the VM decoded the wrong number of
/// slots (or ran off the end of the code stream). The user-visible fix is a
/// compile error naming the offending construct, not a runtime crash on the
/// host.
///
/// `what` names the construct for the diagnostic (`"record field"`,
/// `"list item"`, `"call argument"`).
pub(super) fn narrow_count(
    n: usize,
    what: &'static str,
    span: Span,
) -> Result<u16, HandlerCompileError> {
    u16::try_from(n).map_err(|_| {
        HandlerCompileError::new(
            format!(
                "{what} count {n} exceeds the u16 bytecode operand limit (max {})",
                u16::MAX
            ),
            span,
        )
    })
}

impl HandlerCompileError {
    /// Constructs a handler compile error.
    #[must_use]
    pub fn new(message: impl Into<String>, span: Span) -> Self {
        Self {
            message: message.into(),
            span,
        }
    }
}

impl From<HandlerCompileError> for LoweringError {
    fn from(err: HandlerCompileError) -> Self {
        LoweringError::new(err.message, err.span)
    }
}

/// Maps a variant (or ADT member) name to a stable `u32` tag for `MATCH_TAG`.
///
/// The MLP bytecode envelope has no access to the type environment at handler
/// compile time, so variant tags must be derivable from the name alone. We use
/// FNV-1a over the UTF-8 bytes, kept in `u32` range. This is deterministic and
/// stable across processes; the lowering pass and any test that emits a
/// `MATCH_TAG` use this same mapping, and the scrutinee signal is seeded with
/// the matching tag so `MATCH_TAG`'s equality check fires correctly.
#[must_use]
pub(crate) fn variant_tag(name: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for &byte in name.as_bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}
