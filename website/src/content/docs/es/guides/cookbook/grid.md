---
title: Grid
description: Una rejilla bidimensional responsiva de hijos.
---

Contrato (desde `stdlib/grid.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `columns` | `Int` | `2` | número de columnas objetivo |
| `gap` | `Float` | `0.0` | espaciado entre celdas |

Mínimo:

```flux
compo Cards
  Column
Grid columns: 2, gap: 8.0
  Text text: "Card A"
  Text text: "Card B"
  Text text: "Card C"
```

Contenedor de layout (FLUX-037): los hijos fluyen en `columns` columnas con el espaciado `gap`. Renderizado nativo: SwiftUI `Grid` / Compose `LazyVerticalGrid` en release; los adapters de dev mapean al contenedor de rejilla equivalente (Apéndice F).

El código fuente de la stdlib es
[`stdlib/grid.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/grid.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-037**.
