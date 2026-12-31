---
title: DatePicker
description: Un selector de fechas sobre valores epoch-millis con límites min/max opcionales.
---

Contrato (desde `stdlib/date_picker.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `value` | `Int` | `0` | entero epoch-millis controlado |
| `onChange` | `Handler` | `fn() {}` | se dispara al confirmar una fecha |
| `min` | `Option[Int]` | `None` | sin límite si está ausente |
| `max` | `Option[Int]` | `None` | sin límite si está ausente |
| `enabled` | `Bool` | `true` | con `false`, ignora la interacción |

Mínimo:

```flux
compo Booking
  state born: Int = 0
  Column
DatePicker value: born, onChange: fn(v) { born = v }, label: "Birthday"
```

`value` es un `Int` epoch-millis controlado. `min`/`max` son `Option[Int]`, de modo que «sin límite» es el valor por defecto explícito `None` (el antiguo centinela `0` con un caso especial en el host se eliminó en una corrección de auditoría). Renderizado nativo: SwiftUI `DatePicker` / Compose `DatePickerDialog`.

El código fuente de la stdlib es
[`stdlib/date_picker.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/date_picker.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-040**.
