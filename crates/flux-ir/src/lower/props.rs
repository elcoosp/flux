//! The stable FNV-1a prop-index helpers for the lowering module (FLUX-088
//! split): the Appendix C name → [`flux_syntax::PropIdx`] mapping, the audit
//! P2.9 collision detector and the checked `u16` bytecode-length narrowing
//! (audit H14 / ADR-0059 class) shared by the prop-thunk construction.

use flux_syntax::{PropIdx, Span};

use super::LoweringError;

/// Maps a prop name to a stable [`PropIdx`](flux_syntax::PropIdx) so the wire layout is identical
/// across edits (deterministic, not a hash of editable text that could shift).
#[must_use]
pub fn prop_index_for_name(name: &str) -> flux_syntax::PropIdx {
    // Stable, content-independent ordering: assign indices by a fixed digest of
    // the ASCII bytes via FNV-1a, kept in `u16` range. Two props with distinct
    // names get distinct indices; the same name always maps to the same index.
    let mut hash: u32 = 0x811c_9dc5;
    for &byte in name.as_bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    PropIdx::from((hash & 0xFFFF) as u16)
}

/// Audit fix (theme #2): fail loud when two distinct prop names collide on the
/// same 16-bit slot. The free function above cannot itself detect this (it sees
/// one name at a time); callers that build a props table call this helper with
/// the full name set. Returns the colliding names as `(a, b)` when two distinct
/// strings map to the same `PropIdx`.
#[must_use]
pub fn detect_prop_index_collision(names: &[&str]) -> Option<(String, String)> {
    use std::collections::HashMap;
    let mut seen: HashMap<PropIdx, &str> = HashMap::with_capacity(names.len());
    for &name in names {
        let idx = prop_index_for_name(name);
        match seen.get(&idx) {
            Some(prev) if *prev != name => {
                return Some(((*prev).to_owned(), name.to_owned()));
            }
            _ => {
                seen.insert(idx, name);
            }
        }
    }
    None
}

/// Narrows a bytecode length to the `u16` wire prefix width, erroring on
/// overflow rather than silently truncating (audit H14 / ADR-0059 class).
///
/// A bytecode body larger than `u16::MAX` bytes cannot be represented in a
/// `ClosureRef::bytecode_len`; the previous `as u16` cast silently corrupted
/// the reference, so the host sliced the wrong bytes out of the shared blob
/// or failed dispatch. Any site that narrows a bytecode length (prop-thunk
/// construction here, handler-patch construction in `flux-differ`) must go
/// through a checked conversion like this one. ADR-0059 widens user-authored
/// *collection* counts, not handler bytecode, so a body this large is a
/// genuine program-shape error the user should see — not a truncation.
pub(super) fn narrow_bytecode_len(n: usize) -> Result<u16, LoweringError> {
    u16::try_from(n).map_err(|_| {
        LoweringError::new(
            format!(
                "bytecode ({n} bytes) exceeds the u16 wire length prefix (max {}); \
                 split the component or move logic into a handler \
                 (ADR-0059 widens user-authored collections, not handler bytecode)",
                u16::MAX,
            ),
            Span::new(0, 0, 0),
        )
    })
}
