---
title: Checkbox
description: A boolean selection box with an optional label, firing onChange on toggle.
---

Contract (from `stdlib/checkbox.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `value` | `Bool` | `false` | controlled state |
| `onChange` | `Handler` | `fn() {}` | fired on toggle |
| `label` | `Option[String]` | `None` | rendered beside the box |
| `enabled` | `Bool` | `true` | when `false`, ignores interaction |

Minimal:

```flux
compo Settings
  state subscribed: Bool = false
  Column
Checkbox value: subscribed, onChange: fn() { subscribed = !subscribed }, label: "Subscribe"
```

Controlled form primitive (FLUX-040): the `value` signal is the source of
truth, `onChange` fires when the user toggles. `label` doubles as the
accessibility label (FLUX-044). Native rendering: SwiftUI `Toggle` / Compose
`Checkbox` in release; `CheckboxAdapter` in dev.



The stdlib source is
[`stdlib/checkbox.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/checkbox.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-040**.
