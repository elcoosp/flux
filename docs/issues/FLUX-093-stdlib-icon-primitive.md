---
id: FLUX-093
status: done
lane: LANE-N
phase: "Phase 2"
blocked_by: []
labels:
  - stdlib
  - primitive
  - media
source: roadmap §4 Phase 2 ("Media & input — `Icon` (vector, themed)") — the one
  Phase-2 noun no ledger row ever covered (FLUX-039 deferred it as "subset of
  FLUX-043 theming"; FLUX-043 shipped the color/font tokens without an Icon
  primitive)
related_adrs:
  - ADR-0047
---

# FLUX-093: Stdlib `Icon` primitive (vector, themed)

- **Lane:** LANE-N (Phase 2)
- **Depends on:** none (registry template = FLUX-037/040/041)
- **Source:** roadmap §4 "Media & input — `Icon` (vector, themed)"
- **Related ADRs:** ADR-0047 (single-source primitive registry)

## Problem Statement

Roadmap §4 lists `Icon` (vector, themed) under Media & input, but no ledger row
ever shipped it: a source grep of `stdlib/`, the codegen registry
(`flux_codegen_core::primitives`), both adapter kits, and both host runtimes
found **zero** occurrences. A Flux app could not express a themed vector icon.
FLUX-039's Out-of-Scope note routed "Icon vector theming" to FLUX-043, but
FLUX-043 landed only the design-token table (`Color`/`Font` ADTs + theme
extensions) — no `Icon` component.

## Solution

The full primitive template (the FLUX-037/040 class), end-to-end:

- `stdlib/icon.flux` — `compo Icon(name: String, size: Option[Float],
  color: Option[Color], label: Option[String])`; `label` is the a11y contract
  (FLUX-044 from day one). Seeded in the checker prelude and advertised in
  `stdlib/prelude.flux` (the both-kits parity gate is satisfied at landing).
- `flux-codegen-core` — the shared icon-glyph table (`primitives/icons.rs`):
  one declarative source mapping platform-agnostic names to SF Symbols
  (Swift) and material-icons-core vectors (Kotlin), mirroring the FLUX-043
  token-table pattern; unknown names degrade to the table default (Appendix F,
  never a crash). Registry row (`PrimitiveKind::Leaf`, primary prop `name`)
  plus the `HostAdapterSpec` row that keeps both kits in lockstep.
- Backend hook `Backend::icon_expr` — Swift emits `Image(systemName:)`
  (+ `.accessibilityLabel`), Kotlin emits Compose's `Icon(imageVector:)`
  (+ `contentDescription`). Dynamic `name` expressions keep the runtime
  expression on Swift (SF Symbols resolve at runtime) and degrade to the
  static default vector on Kotlin (material icons are compile-time values).
- Dev adapter kits — `IconAdapter` on both platforms, registered in
  `FluxUiKit.adapters` / `AdapterRegistry.byName` in the same relative order
  the generator emits, reading `name`/`size`/`color`/`label` through the
  derived FNV prop indices.
- Parity — the Swift recognizer folds `Image(systemName:)` back to the `Icon`
  surface by its argument label (the file-image spelling `Image(uiImage:)`
  keeps the `Image` surface), so dev/release trees compare equal;
  `flux_093_icon_pins_dev_release_mapping` pins it with a snapshot.
- Consumer: `examples/gallery` renders a themed `Icon` row; the headless
  fixture and `gallery_showcase.rs` assert the family end-to-end.

## Testing Decisions

- RED first: the parity test failed with `unbound name Icon` before any
  implementation (the row's acceptance criterion, quoted from roadmap §4).
- `registry_covers_every_prelude_primitive` / `registry_has_no_unknown_entries`
  extended; `check-stdlib-props.py` audits the declared props against both
  kits; JVM `IconAdapterTest` runs on the plain JVM; the Swift registry +
  degrade test runs under the `ios-check` CI workflow.
- `cargo run -p flux-cli -- test --root examples/gallery` drives the real
  lowered bytecode and asserts the real dev shadow tree carries `Icon`.

## Out of Scope

- Animated/transitioning icons and icon *fonts*; the `color`/`size` release
  emission (they ride the dev adapters, like `Text`'s font/size/color props).
