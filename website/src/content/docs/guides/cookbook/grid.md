---
title: Grid
description: A responsive two-dimensional grid of children.
---

Contract (from `stdlib/grid.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `columns` | `Int` | `2` | target column count |
| `gap` | `Float` | `0.0` | spacing between cells |

Minimal:

```flux
compo Cards
  Column
Grid columns: 2, gap: 8.0
  Text text: "Card A"
  Text text: "Card B"
  Text text: "Card C"
```

Layout container (FLUX-037): children flow into `columns` columns with `gap`
spacing. Native rendering: SwiftUI `Grid` / Compose `LazyVerticalGrid` in
release; the dev adapters map to the equivalent grid container (Appendix F).



The stdlib source is
[`stdlib/grid.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/grid.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-037**.
