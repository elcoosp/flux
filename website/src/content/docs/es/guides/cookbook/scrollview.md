---
title: ScrollView
description: Un viewport desplazable para su subárbol hijo.
---

Contrato (desde `stdlib/scrollview.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `orientation` | `Option[String]` | `None` | `"vertical"` (por defecto) o `"horizontal"` |

Mínimo:

```flux
compo Feed
  SafeArea edges: "top"
ScrollView orientation: "vertical"
  Column gap: 12.0
    Text text: "Item 1"
    Text text: "Item 2"
```

Contenedor de layout (FLUX-056, PRD-N): un único subárbol hijo desplazable a lo largo del eje elegido; la ausencia de `orientation` significa vertical. Renderizado nativo: SwiftUI `ScrollView` / Android `ScrollView`.

El código fuente de la stdlib es
[`stdlib/scrollview.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/scrollview.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-056**.
