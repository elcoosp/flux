---
title: Stack
description: A z-order overlay container; the last child paints on top.
---

Contract (from `stdlib/stack.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `gap` | `Float` | `0.0` | spacing between stacked children |
| `alignment` | `Option[Alignment]` | `None` | cross-axis alignment |

Minimal:

```flux
compo Card
  Stack gap: 0.0
Image source: "https://example.com/hero.png", width: 240.0, height: 120.0
Text text: "badge"
```

Layout container (FLUX-037): children stack above one another, the last child
painted on top — the gallery showcase builds image + badge cards this way.
Native rendering: SwiftUI `ZStack(spacing:)` / Compose `Box`.



The stdlib source is
[`stdlib/stack.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/stack.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-037**.
