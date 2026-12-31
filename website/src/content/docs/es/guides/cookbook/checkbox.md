---
title: Checkbox
description: Una casilla booleana con etiqueta opcional que dispara onChange al alternar.
---

Contrato (desde `stdlib/checkbox.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `value` | `Bool` | `false` | estado controlado |
| `onChange` | `Handler` | `fn() {}` | se dispara al alternar |
| `label` | `Option[String]` | `None` | se muestra junto a la casilla |
| `enabled` | `Bool` | `true` | con `false`, ignora la interacción |

Mínimo:

```flux
compo Settings
  state subscribed: Bool = false
  Column
Checkbox value: subscribed, onChange: fn() { subscribed = !subscribed }, label: "Subscribe"
```

Primitiva de formulario controlada (FLUX-040): la señal `value` es la fuente de verdad y `onChange` se dispara al alternar. `label` sirve además como etiqueta de accesibilidad (FLUX-044). Renderizado nativo: SwiftUI `Toggle` / Compose `Checkbox` en release; `CheckboxAdapter` en dev.

El código fuente de la stdlib es
[`stdlib/checkbox.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/checkbox.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-040**.
