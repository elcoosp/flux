//! Design tokens for native theme extension emission (FLUX-043, ADR-0047).

/// A single design token, declared once and emitted into a native theme
/// extension on both backends (FLUX-043). `kotlin`/`swift` carry the
/// already-spelled native literal so codegen stays a pure table read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesignToken {
    /// The token's surface name (referenced by components, not hardcoded).
    pub name: &'static str,
    /// The token group, driving the native value type.
    pub group: TokenGroup,
    /// The native Kotlin/Compose literal (e.g. `Color(0xFF6750A4)`, `8.dp`).
    pub kotlin: &'static str,
    /// The native Swift/SwiftUI literal (e.g. `Color(...)`, `8`).
    pub swift: &'static str,
}

/// A design-token group, used to pick the native value spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenGroup {
    /// A color token (`Color(0xRRGGBB)` / `Color(...)`).
    Color,
    /// A spacing token (`N.dp` / `N`).
    Spacing,
    /// A typography token (point size: `N.sp` / `N`).
    Typography,
}

/// The single source of truth for design tokens (FLUX-043, ADR-0047).
///
/// Codegen emits every token here into a native theme extension on both
/// backends so components reference tokens by name rather than per-component
/// literals. Mirrors the primitive registry: one declarative table, two
/// backends reading it. A test asserts both backends emit every token's name.
#[must_use]
pub fn theme_tokens() -> &'static [DesignToken] {
    TOKENS
}

/// The design-token table — color / spacing / typography scales.
const TOKENS: &[DesignToken] = &[
    DesignToken {
        name: "colorPrimary",
        group: TokenGroup::Color,
        kotlin: "Color(0xFF6750A4)",
        swift: "Color(red: 0.404, green: 0.314, blue: 0.643)",
    },
    DesignToken {
        name: "colorSecondary",
        group: TokenGroup::Color,
        kotlin: "Color(0xFF625B71)",
        swift: "Color(red: 0.384, green: 0.357, blue: 0.443)",
    },
    DesignToken {
        name: "colorSurface",
        group: TokenGroup::Color,
        kotlin: "Color(0xFFFEF7FF)",
        swift: "Color(red: 0.996, green: 0.969, blue: 1.0)",
    },
    DesignToken {
        name: "spaceSm",
        group: TokenGroup::Spacing,
        kotlin: "4.dp",
        swift: "4",
    },
    DesignToken {
        name: "spaceMd",
        group: TokenGroup::Spacing,
        kotlin: "8.dp",
        swift: "8",
    },
    DesignToken {
        name: "spaceLg",
        group: TokenGroup::Spacing,
        kotlin: "16.dp",
        swift: "16",
    },
    DesignToken {
        name: "textBody",
        group: TokenGroup::Typography,
        kotlin: "17.sp",
        swift: "17",
    },
    DesignToken {
        name: "textTitle",
        group: TokenGroup::Typography,
        kotlin: "28.sp",
        swift: "28",
    },
];
