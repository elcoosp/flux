---
title: ScrollView
description: A scrollable viewport for its child subtree.
---

Contract (from `stdlib/scrollview.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `orientation` | `Option[String]` | `None` | `"vertical"` (default) or `"horizontal"` |

Minimal:

```flux
compo Feed
  SafeArea edges: "top"
ScrollView orientation: "vertical"
  Column gap: 12.0
    Text text: "Item 1"
    Text text: "Item 2"
```

Layout container (FLUX-056, PRD-N): a single scrollable child subtree along
the chosen axis; absent `orientation` means vertical. Native rendering:
SwiftUI `ScrollView` / Android `ScrollView`.



The stdlib source is
[`stdlib/scrollview.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/scrollview.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-056**.
