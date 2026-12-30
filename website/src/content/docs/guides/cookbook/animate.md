---
title: Animate
description: Wrap a subtree and drive it from a signal through a spring or timing curve.
---

Contract (from `stdlib/animate.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `signal` | `Signal` | — | required; the signal the curve drives (primary prop) |
| `curve` | `String` | "easeInOut" | "spring" / "easeIn" / "easeOut" / "easeInOut" / "linear" |
| `duration` | `Float` | `0.3` | seconds, for timing curves |

Minimal:

```flux
compo Card
  state open: Bool = false
  Column
Animate signal: open, curve: "spring", duration: 0.3
  Text text: "spring-driven card"
```

The animation is **data, not frames**: the host maps `curve` onto its native
animation API (SwiftUI `withAnimation(spec)` / Compose `withAnimation`) and
wraps the child subtree — nothing animation-shaped is shipped on the wire
(FLUX-042, ADR-0047). The child rides inside the wrapper (a container).

The stdlib source is
[`stdlib/animate.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/animate.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-042**.
