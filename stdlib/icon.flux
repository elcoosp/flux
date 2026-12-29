// icon.flux — `Icon` adapter compo (roadmap §4 Phase 2, "Media & input —
// `Icon` (vector, themed)"; ledgered as FLUX-093).
//
// Renders a platform vector symbol (SF Symbol on iOS, material icon on
// Android). Props follow the FLUX-040 form-family shape:
//   name        String          required — platform-agnostic glyph name
//                               ("star", "settings", …). Resolved through the
//                               shared codegen glyph table (`flux_codegen_core
//                               ::primitives::icons`); an unknown name degrades
//                               to the table default (Appendix F
//                               degrade-to-default, never a crash).
//   size        Option[Float]   explicit point size, defaults to None (the
//                               platform's default icon size).
//   color       Option[Color]   tint, defaults to None (platform default tint).
//   label       Option[String]  accessibility description, defaults to None.
//                               Icons carry no visible text, so the label is
//                               the a11y contract (FLUX-044 from day one).
//
// The `= None` defaults encode the optional props. `prop_decl` carries an
// optional `"=" expr` default (Appendix B.2).
//
// Native rendering: SwiftUI `Image(systemName:)` / Compose
// `Icon(imageVector:)` in release (the codegen resolves the glyph per
// platform); the dev host maps the same node kind through `IconAdapter`
// (`UIImageView(systemName:)` / the host's icon view), mirroring the
// `Image`/`Text` adapters (Appendix F, ADR-0047).

compo Icon(
  name: String,
  size: Option[Float] = None,
  color: Option[Color] = None,
  label: Option[String] = None,
)
  // Adapter leaf — native rendering defined by the shared glyph table.
