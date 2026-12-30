---
title: Picker
description: A single-selection control over a list of option strings.
---

Contract (from `stdlib/picker.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `value` | `Int` | `0` | controlled selected index |
| `onChange` | `Handler` | `fn() {}` | fired with the new index |
| `items` | `List[String]` | `[]` | candidate options |
| `enabled` | `Bool` | `true` | when `false`, ignores interaction |

Minimal:

```flux
compo Units
  state units: Int = 0
  Column
Picker value: units, onChange: fn(v) { units = v }, items: ["Metric", "Imperial"]
```

Controlled form primitive (FLUX-040): `value` is the selected **index** into
`items`, not the string. Native rendering: SwiftUI `Picker` / Compose
`DropdownMenu`.



The stdlib source is
[`stdlib/picker.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/picker.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-040**.
