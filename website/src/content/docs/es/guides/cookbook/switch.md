---
title: Switch
description: Un conmutador de dos estados que dispara onChange con el booleano controlado.
---

Contrato (desde `stdlib/switch.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `value` | `Bool` | `false` | estado controlado |
| `onChange` | `Handler` | `fn() {}` | se dispara con el nuevo booleano |
| `enabled` | `Bool` | `true` | con `false`, ignora la interacción |

Mínimo:

```flux
compo Settings
  state dark: Bool = false
  Column
Switch value: dark, onChange: fn() { dark = !dark }, label: "Dark mode"
```

Primitiva de formulario controlada (FLUX-040, mismo contrato que `TextInput`). Nota para tests headless: el árbol sombra de dev reporta este nodo con su nombre canónico `Toggle` (la tabla compartida de nombres de vista normaliza `Switch` → `Toggle`). Renderizado nativo: SwiftUI `Toggle` / Compose `Switch`.

El código fuente de la stdlib es
[`stdlib/switch.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/switch.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-040**.
