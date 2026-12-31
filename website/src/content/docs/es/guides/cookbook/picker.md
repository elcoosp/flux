---
title: Picker
description: Un control de selección única sobre una lista de cadenas de opciones.
---

Contrato (desde `stdlib/picker.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `value` | `Int` | `0` | índice seleccionado controlado |
| `onChange` | `Handler` | `fn() {}` | se dispara con el nuevo índice |
| `items` | `List[String]` | `[]` | opciones candidatas |
| `enabled` | `Bool` | `true` | con `false`, ignora la interacción |

Mínimo:

```flux
compo Units
  state units: Int = 0
  Column
Picker value: units, onChange: fn(v) { units = v }, items: ["Metric", "Imperial"]
```

Primitiva de formulario controlada (FLUX-040): `value` es el **índice** seleccionado dentro de `items`, no la cadena. Renderizado nativo: SwiftUI `Picker` / Compose `DropdownMenu`.

El código fuente de la stdlib es
[`stdlib/picker.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/picker.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-040**.
