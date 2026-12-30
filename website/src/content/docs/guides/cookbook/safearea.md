---
title: SafeArea
description: Insets children within the platform safe area (notch, home indicator).
---

Contract (from `stdlib/safearea.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `edges` | `Option[String]` | `None` | which edges to inset (e.g. `"top"`, `"bottom"`); all edges when absent |

Minimal:

```flux
compo Root
  SafeArea edges: "top"
Column gap: 16.0
  Text text: "Under the status bar? Not anymore."
```

Layout container (FLUX-037): children lay out inside the platform safe area.
`edges: "top"` (as in the gallery showcase) insets only the top edge. Native
rendering: SwiftUI `SafeArea` / Compose `Scaffold` content padding.



The stdlib source is
[`stdlib/safearea.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/safearea.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-037**.
