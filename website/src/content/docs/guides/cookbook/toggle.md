---
title: Toggle
description: A two-state toggle firing onValueChange with the controlled boolean.
---

Contract (from `stdlib/toggle.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `value` | `Bool` | `false` | controlled state |
| `onValueChange` | `Handler` | `fn() {}` | fired with the new boolean (FLUX-077 verb) |
| `enabled` | `Bool` | `true` | when `false`, ignores interaction |

Minimal:

```flux
compo TaskRow
  state done: Bool = false
  Row gap: 8.0
Toggle value: done, onValueChange: fn() { done = !done }
Text text: "Walk dog"
```

Two-state toggle (FLUX-077) — the callback verb is `onValueChange`, shared by
both adapter kits and the codegen bridge (unlike `Switch`, whose verb is
`onChange`). Native rendering: SwiftUI `Toggle` / Compose `Switch`; the dev
host maps the node through `ToggleAdapter`.



The stdlib source is
[`stdlib/toggle.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/toggle.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-077**.
