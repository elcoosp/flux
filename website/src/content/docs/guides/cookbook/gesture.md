---
title: Gesture
description: Attach a long-press, swipe, drag, or pinch recognizer to a child subtree.
---

Contract (from `stdlib/gesture.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `kind` | `String` | "longPress" | "longPress" | "swipe" | "drag" | "pinch" |
| `onGesture` | `Handler` | `fn() {}` | fired when the gesture is recognized |
| `threshold` | `Float` | `0.0` | activation delta for continuous gestures |

Minimal:

```flux
compo Holdable
  state count: Int = 0
  Column
Gesture kind: "longPress", onGesture: fn() { count = count + 1 }, threshold: 0.5
  Text text: "long-press me"
```

Wrapper primitive (FLUX-041): `kind` selects the recognizer, `onGesture` reuses
the `onClick` handler contract, and the child subtree reconciles by stable node
id. Native rendering: the `UIGestureRecognizer` family /
Compose `Modifier.pointerInput`.



The stdlib source is
[`stdlib/gesture.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/gesture.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-041**.
