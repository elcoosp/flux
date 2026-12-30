---
title: Icon
description: A themed vector symbol resolved through the shared platform glyph table.
---

Contract (from `stdlib/icon.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `name` | `String` | — | required; platform-agnostic glyph name (`"star"`, `"settings"`, …) |
| `size` | `Option[Float]` | `None` | explicit point size |
| `color` | `Option[Color]` | `None` | tint |
| `label` | `Option[String]` | `None` | accessibility description — the a11y contract |

Minimal:

```flux
compo Badges
  Column
Icon name: "star", size: 20.0, color: RGB(1.0, 0.8, 0.0), label: "Favorite"
```

`name` resolves through the shared codegen glyph table
(`flux_codegen_core::primitives::icons`) to SF Symbols on iOS and material
icons on Android; an unknown name degrades to the table default (never a
crash). Icons carry no visible text, so `label` is the accessibility contract
(FLUX-044 from day one). Native rendering: SwiftUI `Image(systemName:)` /
Compose `Icon(imageVector:)` (FLUX-093).



The stdlib source is
[`stdlib/icon.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/icon.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-093**.
