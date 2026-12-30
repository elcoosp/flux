---
title: Switch
description: A two-state toggle firing onChange with the controlled boolean.
---

Contract (from `stdlib/switch.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `value` | `Bool` | `false` | controlled state |
| `onChange` | `Handler` | `fn() {}` | fired with the new boolean |
| `enabled` | `Bool` | `true` | when `false`, ignores interaction |

Minimal:

```flux
compo Settings
  state dark: Bool = false
  Column
Switch value: dark, onChange: fn() { dark = !dark }, label: "Dark mode"
```

Controlled form primitive (FLUX-040, same contract as `TextInput`). Note for
headless tests: the dev shadow tree reports this node under its canonical name
`Toggle` (the shared view-name table normalizes `Switch` → `Toggle`). Native
rendering: SwiftUI `Toggle` / Compose `Switch`.



The stdlib source is
[`stdlib/switch.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/switch.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-040**.
