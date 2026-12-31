---
title: Spacer
description: Un hueco elástico que se expande a lo largo del eje principal del padre.
---

Contrato (desde `stdlib/spacer.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `flex` | `Float` | `1.0` | peso relativo de crecimiento |

Mínimo:

```flux
compo Toolbar
  Row gap: 8.0
Text text: "Title"
Spacer flex: 1.0
Button text: "Done", onPress: fn() {}
```

Primitiva hoja (FLUX-037): no lleva hijos; se expande para llenar el espacio disponible a lo largo del eje principal del padre, separando a los hermanos. Renderizado nativo: SwiftUI `Spacer()` / Compose `Spacer`.

El código fuente de la stdlib es
[`stdlib/spacer.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/spacer.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-037**.
