---
title: Toggle
description: Un conmutador de dos estados que dispara onValueChange con el booleano controlado.
---

Contrato (desde `stdlib/toggle.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `value` | `Bool` | `false` | estado controlado |
| `onValueChange` | `Handler` | `fn() {}` | se dispara con el nuevo booleano (verbo de FLUX-077) |
| `enabled` | `Bool` | `true` | con `false`, ignora la interacción |

Mínimo:

```flux
compo TaskRow
  state done: Bool = false
  Row gap: 8.0
Toggle value: done, onValueChange: fn() { done = !done }
Text text: "Walk dog"
```

Conmutador de dos estados (FLUX-077) — el verbo del callback es `onValueChange`, compartido por ambos kits de adapters y el puente de codegen (a diferencia de `Switch`, cuyo verbo es `onChange`). Renderizado nativo: SwiftUI `Toggle` / Compose `Switch`; el host de dev mapea el nodo mediante `ToggleAdapter`.

El código fuente de la stdlib es
[`stdlib/toggle.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/toggle.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-077**.
