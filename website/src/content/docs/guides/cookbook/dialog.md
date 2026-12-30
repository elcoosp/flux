---
title: Dialog
description: A modal dialog over a dimmed scrim, dismissed through onDismiss.
---

Contract (from `stdlib/dialog.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `onDismiss` | `Handler` | `fn() {}` | invoked when the host presentation is dismissed |

Minimal:

```flux
compo Confirm
  state open: Bool = false
  Column
Button text: "Confirm", onPress: fn() { open = true }
Dialog onDismiss: fn() { open = false }
  Text text: "Are you sure?"
```

Overlay container (FLUX-038): children render inside the dialog, above a
dimmed scrim. The presentation is data the host consumes — iOS `Alert` /
Compose `AlertDialog` — never a wire animation frame (ADR-0047). Write the
`onDismiss` handler to reset your `open` state (the gallery showcase does).



The stdlib source is
[`stdlib/dialog.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/dialog.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-038**.
