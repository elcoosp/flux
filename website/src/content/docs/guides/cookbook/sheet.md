---
title: Sheet
description: A bottom-anchored sheet that slides up over the current scene.
---

Contract (from `stdlib/sheet.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `onDismiss` | `Handler` | `fn() {}` | invoked when the host presentation is dismissed |

Minimal:

```flux
compo Filters
  state sheetOpen: Bool = false
  Column
Button text: "Filters", onPress: fn() { sheetOpen = true }
Sheet onDismiss: fn() { sheetOpen = false }
  Text text: "Filter options"
```

Overlay container (FLUX-038): bottom-anchored presentation mapped by the host
to iOS `.sheet` / Compose `ModalBottomSheet` — never a wire animation frame
(ADR-0047). The gallery showcase drives `Sheet` from a real `sheetOpen`
signal.



The stdlib source is
[`stdlib/sheet.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/sheet.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-038**.
