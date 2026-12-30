---
title: Spacer
description: An elastic gap that expands along the parent's main axis.
---

Contract (from `stdlib/spacer.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `flex` | `Float` | `1.0` | relative grow weight |

Minimal:

```flux
compo Toolbar
  Row gap: 8.0
Text text: "Title"
Spacer flex: 1.0
Button text: "Done", onPress: fn() {}
```

Leaf primitive (FLUX-037): carries no children; it expands to fill available
space along the parent's main axis, pushing siblings apart. Native rendering:
SwiftUI `Spacer()` / Compose `Spacer`.



The stdlib source is
[`stdlib/spacer.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/spacer.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-037**.
