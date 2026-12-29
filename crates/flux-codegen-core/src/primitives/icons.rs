//! The shared icon-glyph table (roadmap §4 Phase 2, FLUX-093).
//!
//! `Icon`'s `name` prop is a platform-agnostic glyph name; the release
//! backends resolve it to the platform's vector vocabulary at codegen time —
//! SF Symbols on Swift, `androidx.compose.material.icons.filled` (the
//! material-icons-core set the provisioned classpath ships) on Kotlin. The
//! table mirrors the design-token table ([`crate::primitives::tokens`]): one
//! declarative source of truth, two backends reading it, so a glyph mapping
//! can never drift between the emitted SwiftUI and Compose calls.
//!
//! Degrade-to-default (Appendix F): a name the table does not know maps to
//! [`DEFAULT_ICON`] on both platforms — never a crash, never a failed build.

/// How the codegen resolved an `Icon` call's `name` prop.
///
/// The shared emitter parses the source text once ([`resolve_icon_glyph`]) so
/// both backends see the same resolution; each backend renders its native
/// spelling for the case it supports (see [`crate::Backend::icon_expr`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconSource<'a> {
    /// A string literal the table (or the degrade default) resolved.
    Literal(&'static IconGlyph),
    /// A runtime expression (e.g. a signal read); `expr` is the rendered
    /// backend expression of the `name` prop.
    Dynamic(&'a str),
}

/// One resolved icon glyph: the Flux surface name plus the native spelling
/// each backend emits (already fully qualified so generated files compile
/// standalone — Kotlin navigates the `Icons` object by its full path, Swift
/// carries the SF Symbol string literal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconGlyph {
    /// The platform-agnostic glyph name an app writes (`Icon(name: "star")`).
    pub name: &'static str,
    /// The material-icons-core spelling (`Icons.Filled.Star`), fully qualified
    /// so no extra import is needed.
    pub kotlin: &'static str,
    /// The SF Symbol name (rendered as `Image(systemName: "<swift>")`).
    pub swift: &'static str,
}

/// The degrade-to-default glyph for unknown names and for dynamic `name`
/// expressions on the material side (Appendix F). SF Symbols resolve at
/// runtime, so the Swift backend keeps a dynamic expression; material icons
/// are compile-time vectors, so the Kotlin backend degrades to this glyph.
const DEFAULT_GLYPH: IconGlyph = IconGlyph {
    name: "star",
    kotlin: "androidx.compose.material.icons.Icons.Filled.Star",
    swift: "star",
};

/// The icon-glyph table — the platform-agnostic names the stdlib documents.
/// Every Kotlin spelling is from the material-icons-core `Icons.Filled` set
/// (the artifact the provisioned Compose classpath and `build.gradle.kts`
/// ship), and every Swift spelling is an iOS 16+ SF Symbol.
const GLYPHS: &[IconGlyph] = &[
    IconGlyph {
        name: "star",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Star",
        swift: "star",
    },
    IconGlyph {
        name: "heart",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Favorite",
        swift: "heart",
    },
    IconGlyph {
        name: "settings",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Settings",
        swift: "gearshape",
    },
    IconGlyph {
        name: "search",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Search",
        swift: "magnifyingglass",
    },
    IconGlyph {
        name: "plus",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Add",
        swift: "plus",
    },
    IconGlyph {
        name: "check",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Check",
        swift: "checkmark",
    },
    IconGlyph {
        name: "close",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Close",
        swift: "xmark",
    },
    IconGlyph {
        name: "trash",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Delete",
        swift: "trash",
    },
    IconGlyph {
        name: "share",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Share",
        swift: "square.and.arrow.up",
    },
    IconGlyph {
        name: "back",
        kotlin: "androidx.compose.material.icons.Icons.Filled.ArrowBack",
        swift: "chevron.left",
    },
    IconGlyph {
        name: "forward",
        kotlin: "androidx.compose.material.icons.Icons.Filled.ArrowForward",
        swift: "chevron.right",
    },
    IconGlyph {
        name: "home",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Home",
        swift: "house",
    },
    IconGlyph {
        name: "person",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Person",
        swift: "person",
    },
    IconGlyph {
        name: "bell",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Notifications",
        swift: "bell",
    },
    IconGlyph {
        name: "info",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Info",
        swift: "info.circle",
    },
    IconGlyph {
        name: "warning",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Warning",
        swift: "exclamationmark.triangle",
    },
    IconGlyph {
        name: "menu",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Menu",
        swift: "line.3.horizontal",
    },
    IconGlyph {
        name: "play",
        kotlin: "androidx.compose.material.icons.Icons.Filled.PlayArrow",
        swift: "play.fill",
    },
    IconGlyph {
        name: "edit",
        kotlin: "androidx.compose.material.icons.Icons.Filled.Edit",
        swift: "pencil",
    },
];

/// Looks up a glyph by its platform-agnostic name; `None` when the table does
/// not know the name (callers degrade to [`DEFAULT_GLYPH`]).
#[must_use]
pub fn icon_glyph(name: &str) -> Option<&'static IconGlyph> {
    GLYPHS.iter().find(|g| g.name == name)
}

/// The glyph unknown names degrade to (Appendix F degrade-to-default).
#[must_use]
pub fn default_glyph() -> &'static IconGlyph {
    &DEFAULT_GLYPH
}

/// Resolves the codegen-time glyph for an `Icon` call.
///
/// `raw_name` is the *source text* of the `name` prop: a quoted string
/// literal resolves through the table (unknown literals degrade to
/// [`default_glyph`]); anything else is dynamic and resolves to
/// [`DYNAMIC_FALLBACK`] — the Swift backend re-emits the expression for
/// runtime resolution, the Kotlin backend degrades to the static default.
#[must_use]
pub fn resolve_icon_glyph(raw_name: &str) -> (Option<&'static IconGlyph>, bool) {
    let trimmed = raw_name.trim();
    // The quote bytes are ASCII, so both slice boundaries are char boundaries
    // by construction (starts_with/ends_with pinned them).
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let literal = &trimmed[1..trimmed.len() - 1];
        return match icon_glyph(literal) {
            Some(glyph) => (Some(glyph), true),
            None => (Some(default_glyph()), true),
        };
    }
    (None, false)
}

#[cfg(test)]
mod tests {
    use super::{default_glyph, icon_glyph, resolve_icon_glyph};

    #[test]
    fn known_names_resolve_to_both_native_spellings() {
        let (glyph, literal) = resolve_icon_glyph("\"settings\"");
        assert!(literal);
        let glyph = glyph.expect("a known literal resolves");
        assert_eq!(
            glyph.kotlin,
            "androidx.compose.material.icons.Icons.Filled.Settings"
        );
        assert_eq!(glyph.swift, "gearshape");
    }

    #[test]
    fn unknown_names_degrade_to_the_default_glyph() {
        let (glyph, literal) = resolve_icon_glyph("\"definitely-not-a-glyph\"");
        assert!(literal);
        assert_eq!(glyph, Some(default_glyph()));
    }

    #[test]
    fn dynamic_name_expressions_are_not_resolved_as_literals() {
        let (glyph, literal) = resolve_icon_glyph("selectedIcon");
        assert!(!literal);
        assert_eq!(glyph, None);
    }

    #[test]
    fn table_lookups_are_exact_and_total() {
        assert!(icon_glyph("star").is_some());
        assert!(icon_glyph("Star").is_none());
        assert!(icon_glyph("").is_none());
    }
}
