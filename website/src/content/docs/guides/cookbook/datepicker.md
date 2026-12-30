---
title: DatePicker
description: A date selector over epoch-millis values with optional min/max bounds.
---

Contract (from `stdlib/date_picker.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `value` | `Int` | `0` | controlled epoch-millis integer |
| `onChange` | `Handler` | `fn() {}` | fired when a date is confirmed |
| `min` | `Option[Int]` | `None` | unbounded when absent |
| `max` | `Option[Int]` | `None` | unbounded when absent |
| `enabled` | `Bool` | `true` | when `false`, ignores interaction |

Minimal:

```flux
compo Booking
  state born: Int = 0
  Column
DatePicker value: born, onChange: fn(v) { born = v }, label: "Birthday"
```

`value` is a controlled epoch-millis `Int`. `min`/`max` are `Option[Int]` so
"unbounded" is the explicit `None` default (the old `0` sentinel with a
host-side special case was removed by an audit fix). Native rendering: SwiftUI
`DatePicker` / Compose `DatePickerDialog`.



The stdlib source is
[`stdlib/date_picker.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/date_picker.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-040**.
