---
title: Modal
description: A centered modal over a dimmed scrim, dismissed through onDismiss.
---

Contract (from `stdlib/modal.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `onDismiss` | `Handler` | `fn() {}` | invoked when the host presentation is dismissed |

Minimal:

```flux
compo Editor
  state modalOpen: Bool = false
  Column
Button text: "Edit", onPress: fn() { modalOpen = true }
Modal onDismiss: fn() { modalOpen = false }
  Text text: "Editing…"
```

Overlay container (FLUX-038): centered presentation, dismisses on tap-outside.
The host maps the named transition to the native equivalent — iOS
`.fullScreenCover` / Compose `Dialog` — never a wire animation frame
(ADR-0047). The gallery showcase wires `Modal` to real state this way.



The stdlib source is
[`stdlib/modal.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/modal.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-038**.
